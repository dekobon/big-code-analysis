//! File access for the public reader and writer functions. Byte classification
//! and newline normalization also serve callers with in-memory sources.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use super::{SkipReason, UTF8_PROBE_BYTES, normalize_line_endings, probe_decodable_prefix};

/// Reads a file, normalising all CR-only and CRLF line endings to LF.
///
/// **Note for downstream consumers**: the returned buffer never contains `\r`
/// bytes. Callers that previously observed raw `\r\n` sequences will see plain
/// `\n` after this call. This is intentional — the metric engine requires LF-
/// only input — but it is a behavioural difference from a plain `fs::read`.
///
/// # Errors
///
/// Returns any [`std::io::Error`] surfaced by [`File::open`] (the
/// path is missing, lacks read permission, is a directory, …) or by
/// [`File::read_to_end`] while reading the file contents.
///
/// # Examples
///
/// ```
/// use std::path::Path;
///
/// use big_code_analysis_ast::read_file;
///
/// let path = Path::new("Cargo.toml");
/// read_file(&path).unwrap();
/// ```
pub fn read_file(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut data = Vec::new();
    file.read_to_end(&mut data)?;

    normalize_line_endings(&mut data);

    Ok(data)
}

/// Reads a file, normalising all CR-only and CRLF line endings to LF, and ensures
/// the buffer ends with exactly one `\n`. Returns `None` for readable files
/// ≤ 3 bytes or files that appear to be non-UTF-8.
///
/// `None` names no reason. Use [`read_file_with_eol_classified`] — of which
/// this function is a thin projection — when the caller reports the skip to a
/// user, so an empty file, a one-byte source, a binary blob and a UTF-16 file
/// are not all announced as "empty" (#1287).
///
/// # Errors
///
/// Returns any [`std::io::Error`] surfaced by [`File::open`] (the
/// path is missing, lacks read permission, …) or by the subsequent
/// reads from the open file handle. A directory is always an error, on
/// every filesystem: Windows refuses the open, Unix the first read
/// (`IsADirectory`). A clean short read during the probe
/// (`UnexpectedEof`) yields `Ok(None)`; any other `read_exact` error
/// kind propagates as `Err`. A non-UTF-8 head, a too-small file, or a
/// UTF-16 BE/LE BOM is reported via `Ok(None)`, not an error — but
/// a tiny regular file is probed for readability first, so an
/// unreadable one errors instead (#1060), and a small-`st_size`
/// directory is probed the same way so it errors too (#1762). A tiny
/// FIFO, socket or device is still skipped unopened.
///
/// # Examples
///
/// ```
/// use std::path::Path;
///
/// use big_code_analysis_ast::read_file_with_eol;
///
/// let path = Path::new("Cargo.toml");
/// read_file_with_eol(&path).unwrap();
/// ```
pub fn read_file_with_eol(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    read_file_with_eol_classified(path).map(Result::ok)
}

/// Reads a file exactly as [`read_file_with_eol`] does, but names the reason
/// when the file is skipped instead of collapsing every skip into `None`.
///
/// The outer `Result` is the I/O outcome; the inner one is the analysis
/// outcome — `Ok(bytes)` for a file the metric engine can parse, or
/// `Err(`[`SkipReason`]`)` for one it declines. [`read_file_with_eol`] is
/// `read_file_with_eol_classified(path).map(Result::ok)`, so the two agree
/// branch for branch.
///
/// # Errors
///
/// Identical to [`read_file_with_eol`]: any [`std::io::Error`] from
/// [`File::open`] or the subsequent reads propagates, and a directory is
/// always one of those (the open fails on Windows, the first read on Unix).
/// Skips are *not* errors — they arrive as `Ok(Err(reason))`; a tiny regular
/// file is probed for readability before it is skipped.
///
/// # Examples
///
/// ```
/// use std::path::Path;
///
/// use big_code_analysis_ast::{SkipReason, read_file_with_eol_classified};
///
/// let dir = tempfile::tempdir().unwrap();
/// let path = dir.path().join("tiny.rs");
/// std::fs::write(&path, b"x").unwrap();
///
/// assert_eq!(
///     read_file_with_eol_classified(&path).unwrap(),
///     Err(SkipReason::TooSmall)
/// );
/// ```
pub fn read_file_with_eol_classified(path: &Path) -> std::io::Result<Result<Vec<u8>, SkipReason>> {
    match read_gated(path) {
        Ok(data) => Ok(Ok(data)),
        Err(ReadStop::Skip(reason)) => Ok(Err(reason)),
        Err(ReadStop::Io(err)) => Err(err),
    }
}

/// The two ways [`read_gated`] stops short of returning bytes. Collapsing
/// them into one `Err` is what lets that function spell every gate as `?`
/// instead of hand-wrapping each early return in the public
/// `Ok(Err(reason))` / `Err(err)` shape; the split back out happens once, in
/// [`read_file_with_eol_classified`].
enum ReadStop {
    /// A genuine I/O failure, propagated to the caller as `Err`.
    Io(std::io::Error),
    /// The file was read far enough to decide the metric engine should not
    /// see it. Not an error (issue #804).
    Skip(SkipReason),
}

impl From<std::io::Error> for ReadStop {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<SkipReason> for ReadStop {
    fn from(reason: SkipReason) -> Self {
        Self::Skip(reason)
    }
}

/// Applies the pre-parse gates in order — size, readability, UTF-8 probe —
/// and returns the EOL-normalised contents of a file that clears them all.
fn read_gated(path: &Path) -> Result<Vec<u8>, ReadStop> {
    let meta = fs::metadata(path);
    let file_size = meta.as_ref().map_or(1024 * 1024, |m| m.len() as usize);
    if file_size <= 3 {
        // Nothing worth parsing this small — but `stat` alone must not
        // decide it: `stat` succeeds on a file the process cannot open,
        // so an unreadable tiny file read as empty and `bca check`
        // exited 0 on a tree it never read (#1060). `meta` is
        // necessarily `Ok` here; the open-and-read is a discarded
        // readability probe, skipped for a FIFO, socket or device, where
        // the open or the read can block or fail spuriously. A
        // directory takes the probe too: its `st_size` is under the
        // gate on btrfs, ZFS and NTFS, and only the probe turns that
        // into the platform's directory error — Windows refuses the
        // open, Unix the first read (#1762).
        if meta.is_ok_and(|m| m.is_file() || m.is_dir()) {
            File::open(path).and_then(|mut file| file.read(&mut [0]))?;
        }
        return Err(SkipReason::for_size(file_size).into());
    }

    let mut file = File::open(path)?;

    let probe_len = UTF8_PROBE_BYTES.min(file_size);
    let mut start = vec![0; probe_len];
    // A clean short read (the file shrank below the probe between the
    // `metadata` call and here) is reported as a skip, matching the
    // too-small-file case. Any other `read_exact` failure — a real I/O
    // fault such as a permission or hardware error — must propagate as
    // `Err` per the documented contract (issue #804); collapsing every
    // error to a skip would silently swallow genuine read failures.
    match file.read_exact(&mut start) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(SkipReason::TooSmall.into());
        }
        Err(e) => return Err(e.into()),
    }

    // Sniff the probe: reject UTF-16 / corrupt files, strip a UTF-8 BOM,
    // and anchor the buffer at the post-BOM content. An `Err` names why
    // the file is skipped (see `probe_decodable_prefix`).
    let start = probe_decodable_prefix(&start, file_size, probe_len)?;

    let mut data = Vec::with_capacity(file_size + 2);
    data.extend_from_slice(start);

    file.read_to_end(&mut data)?;

    normalize_line_endings(&mut data);

    Ok(data)
}

/// Writes data to a file.
///
/// # Errors
///
/// Returns any [`std::io::Error`] surfaced by [`File::create`]
/// (parent directory missing, lacks write permission, target is a
/// directory, …) or by [`File::write_all`] while writing the buffer.
///
/// # Examples
///
/// ```no_run
/// use std::path::Path;
///
/// use big_code_analysis_ast::write_file;
///
/// let path = Path::new("foo.txt");
/// let data: [u8; 4] = [0; 4];
/// write_file(&path, &data).unwrap();
/// ```
pub fn write_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(data)?;

    Ok(())
}
