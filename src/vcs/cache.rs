//! Persistent change-history cache, keyed by `HEAD` SHA and repo identity
//! (issue #334).
//!
//! Re-walking the in-window history on every `bca vcs` invocation is the
//! dominant cost on large repositories, and CI re-runs differ only by the
//! commits pushed since the last run. This module persists the **raw,
//! pre-finalize event log** of a walk so a later run can *replay* it (the
//! `replay` module) instead of re-walking, and *extend* it by walking only
//! the new commits.
//!
//! # Why an event log rather than the finished [`HistoryIndex`](super::HistoryIndex)
//!
//! [`Stats`](super::stats::Stats) is the collapsed, *now-relative* output
//! of [`Accumulator::finalize`](super::stats::Accumulator::finalize):
//! the time windows are already applied and the per-commit detail is
//! gone. It therefore cannot be merged with newer commits, nor
//! re-windowed when wall-clock `now` advances. The cache instead stores
//! one `CommitEvent` per in-window commit — the same data the walk
//! folds — so replay reconstructs the index at the *current* `now`
//! (correct windowing, no staleness) and incremental update is a plain
//! splice of newer events onto cached ones.
//!
//! # Author privacy
//!
//! Authors are stored only as their **unkeyed** SHA-256
//! [`hashed`](super::identity::AuthorId::hashed) digests, never plaintext:
//! the cache must not write raw author emails to disk. Replay reconstructs
//! identities with
//! [`AuthorId::from_digest`](super::identity::AuthorId::from_digest),
//! which preserves author counts, ownership, and the emitted hashes
//! bit-for-bit (distinct emails yield distinct digests). The digest is a
//! stable pseudonym, **not** anonymization — it is recoverable against a
//! candidate email set; see [`hashed`](super::identity::AuthorId::hashed)
//! for the threat model.
//!
//! The opt-in `--author-hash-key` hardening (issue #956) keys the *emitted*
//! digest only, applied at finalization (like `--emit-author-details`), so
//! it never changes what the cache stores: the cache holds the unkeyed
//! inner digest and replaying it under any key reproduces a fresh walk's
//! keyed output. The on-disk digest is therefore deliberately unkeyed; it
//! is local-only and never published. See
//! [`AuthorId::emit_hashed`](super::identity::AuthorId::emit_hashed).
//!
//! # Invalidation
//!
//! A cached entry is honoured only when its [`CACHE_SCHEMA_VERSION`],
//! [`VCS_SCHEMA_VERSION`], [`RISK_SCORE_VERSION`], the `fingerprint` of
//! the walk-affecting options *and the repository's mailmap and diff
//! configuration*, and the shallow state under which it was walked all
//! match the current run; otherwise it is ignored and the history
//! recomputed. Window changes alter the fingerprint, so they force a
//! fresh walk, as the issue specifies. A `.mailmap` edit does too: it
//! changes the author identities resolved into the event log while
//! leaving `HEAD` — and every option — untouched (issue #1262). So does
//! a change to the diff settings that decide how gix diffs —
//! `diff.algorithm`, `core.bigFileThreshold`, or a `diff.<driver>`
//! section's `algorithm`, `binary` or `textconv` presence — which rewrite
//! the recorded churn the same way (issue #1425); a driver's `command`
//! never runs on this path and does not count. A shallow clone that is
//! later deepened leaves `HEAD` unmoved, so the entry key is unchanged;
//! the shallow-state match in `HistoryCache::is_compatible` forces a
//! re-walk once the boundary is gone (`git fetch --unshallow`, issue
//! #810), and the shallow-boundary term of the fingerprint does the same
//! while the clone is still shallow but deeper than the entry was walked
//! at (`--deepen`, a larger `--depth`). A corrupt or unreadable entry is
//! silently ignored, never fatal.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use super::classify::Classification;
use super::error::Error;
use super::identity::AuthorId;
use super::options::Options;
use super::score::RISK_SCORE_VERSION;
use super::stats::VCS_SCHEMA_VERSION;

/// On-disk format version for the cache. Bump on any change to the
/// `HistoryCache` / `CommitEvent` shape — and on any change to what a
/// recorded event *means*, since an older entry is otherwise replayed
/// under semantics it was not walked with.
///
/// Version 2 (#1265): [`BotFilter`](super::identity::BotFilter) became
/// case-insensitive. The fingerprint hashes only the pattern *string*,
/// so an event log walked under the case-sensitive matcher would
/// otherwise replay with its excluded set intact — the same input
/// answering differently depending on whether the cache was warm. The
/// bump forces one benign cold walk.
///
/// Version 3: `gix` 0.89 → 0.90 changed what the walk records for an
/// unchanged configuration. `gix-diff` 0.70 applies the rename limit
/// as git's `diff.renameLimit` does — similarity matching runs while
/// the deletions × additions left after exact-content matching stay
/// within limit² — where 0.69 compared that product against the
/// unsquared limit, so a commit that moved *and edited* more than ~32
/// files each way, which 0.69 left un-tracked, now has its renames
/// followed, and the rename edges a recorded event carries differ.
/// `gix-traverse` 0.64 also keeps a
/// commit whose commit-graph parents are corrupt where 0.63 dropped it
/// and its ancestry, and `gix` 0.90 honours `refs/replace/*` by default
/// where 0.89 read `core.useReplaceRefs` with its polarity inverted, so
/// a walk over a repository carrying replacements now sees the
/// replacement objects. The fingerprint hashes `follow_renames`, not
/// the limit's meaning, and nothing about the refs, so an entry walked
/// under 0.89 would otherwise replay as if it had been walked under
/// 0.90.
///
/// Version 4: `gix` 0.90 → 0.91 changed which files a rename pairs.
/// `gix-diff` 0.70 visited the added files in blob-id order and gave
/// each the most similar deleted file still unclaimed, the lower blob id
/// winning most ties, so the first addition visited could take a source a
/// later one matched better. 0.71 pairs as git does, ranking every
/// candidate in the commit before it assigns any. Where several deleted
/// or added files compete, the rename edges a recorded event carries can
/// name other pairs, and the churn recorded for each destination differs
/// with them. Nothing the fingerprint hashes changed, so an entry walked
/// under 0.90 would otherwise replay its pairings under 0.91.
pub const CACHE_SCHEMA_VERSION: u32 = 4;

/// Front-end control over the persistent cache for one build.
///
/// The default both enables caching and uses the platform default
/// directory, so a front end opts *out* (rather than in) — matching the
/// issue's `--no-cache` / `--clear-cache` flags.
#[derive(Clone, Debug)]
// Sealed like `Options`: external front ends construct via
// `CacheConfig::default()` + field assignment so additive knobs stay
// non-breaking (see STABILITY.md).
#[non_exhaustive]
pub struct CacheConfig {
    /// Read from and write to the cache. `false` forces a fresh walk and
    /// skips persistence (`--no-cache`).
    pub enabled: bool,
    /// Remove this repository's cache directory before building
    /// (`--clear-cache`). Honoured even when `enabled` is `false`.
    pub clear: bool,
    /// Cache root directory. `None` selects the platform default (`default_cache_dir`)
    /// (`--cache-dir` overrides it).
    pub dir: Option<PathBuf>,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            clear: false,
            dir: None,
        }
    }
}

/// One commit's raw, pre-finalize contribution to the history, as the
/// walk observed it. Stored newest-first so a replay folds commits in the
/// same order a fresh walk would — keeping the floating-point entropy
/// sums bit-identical.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CommitEvent {
    /// Commit object id (hex), used to splice an incremental walk onto the
    /// cached tail and to de-duplicate across the splice boundary.
    pub oid: String,
    /// Raw committer time in Unix seconds (unclamped). Replay clamps it to
    /// the *current* `now` so a future-dated commit reads as "today" under
    /// the new reference time, exactly as the live walk does.
    pub time: i64,
    /// Participating author identities as SHA-256 digests — never
    /// plaintext (see the module docs).
    pub authors: Vec<String>,
    /// The commit message matched a bug-fix keyword.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bug_fix: bool,
    /// The commit message matched a security-fix keyword.
    #[serde(default, skip_serializing_if = "is_false")]
    pub security_fix: bool,
    /// The commit is a revert / rollback.
    #[serde(default, skip_serializing_if = "is_false")]
    pub revert: bool,
    /// Rename edges this commit introduced, as `(source, destination)`
    /// repository-relative paths. Replayed newest-first to rebuild the
    /// alias chain that attributes pre-rename edits to the current path —
    /// the one signal that must survive across an incremental boundary
    /// (a rename in a *new* commit re-homes edits in *cached* ones).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renames: Vec<(PathBuf, PathBuf)>,
    /// Each touched text file's **location path at this commit** (before
    /// alias resolution) and its added+deleted line churn.
    pub touched: Vec<(PathBuf, u64)>,
}

/// Serde skip predicate: a `false` flag is omitted to keep the cache
/// compact (most commits match no keyword class).
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(value: &bool) -> bool {
    !*value
}

impl CommitEvent {
    /// Reconstruct the participating identities from their stored digests.
    #[must_use]
    pub(crate) fn author_ids(&self) -> Vec<AuthorId> {
        self.authors
            .iter()
            .map(|digest| AuthorId::from_digest(digest.clone()))
            .collect()
    }

    /// The commit's keyword classification, rebuilt from the stored flags.
    #[must_use]
    pub(crate) fn classification(&self) -> Classification {
        Classification {
            bug_fix: self.bug_fix,
            security_fix: self.security_fix,
            revert: self.revert,
        }
    }
}

/// A persisted history walk: the event log plus the version stamps and
/// fingerprint that decide whether it may be reused.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct HistoryCache {
    /// On-disk format version ([`CACHE_SCHEMA_VERSION`]).
    pub cache_schema_version: u32,
    /// Output-shape version the events were produced under.
    pub vcs_schema_version: u32,
    /// Composite-formula version the events were produced under.
    pub risk_score_version: u32,
    /// [`fingerprint`] of the walk-affecting options and the repository's
    /// [`WalkInputDigests`]. The field name predates the mailmap term
    /// (#1262) and is kept because renaming it would change the
    /// serialized shape.
    pub options_fingerprint: u64,
    /// The `HEAD` (or `--ref`) object id the walk reached, hex-encoded.
    pub head_sha: String,
    /// The long-window cutoff (`now − long_window`) the events were walked
    /// to. A later run whose own cutoff is *older* than this (wall-clock
    /// time ran backwards) cannot reuse the entry — its window reaches
    /// past the cached tail — and falls back to a fresh walk.
    pub walk_long_boundary: i64,
    /// Whether the walk was truncated by a shallow clone.
    #[serde(default)]
    pub truncated_shallow_clone: bool,
    /// The per-commit event log, newest-first.
    pub events: Vec<CommitEvent>,
}

impl HistoryCache {
    /// Whether this entry may be reused by a run with the given option
    /// fingerprint and current shallow state: the format, schema, score,
    /// and option versions must all match the current build, and the
    /// shallow state under which the entry was walked must match the
    /// repository's current shallow state.
    ///
    /// The shallow guard prevents replaying a truncated event log after a
    /// shallow clone is deepened (`git fetch --unshallow` leaves `HEAD`
    /// unmoved, so the head SHA — and thus the entry key — is unchanged),
    /// and prevents reporting a complete walk's counts under a now-shallow
    /// clone as un-truncated (issue #810). A shallow-state mismatch forces
    /// a fresh walk that produces the correct counts and truncation flag.
    /// A deepen that leaves the clone shallow does not flip the flag; the
    /// fingerprint's shallow-boundary term retires that entry instead.
    #[must_use]
    pub(crate) fn is_compatible(&self, options_fingerprint: u64, current_shallow: bool) -> bool {
        EntryHeader {
            cache_schema_version: self.cache_schema_version,
            vcs_schema_version: self.vcs_schema_version,
            risk_score_version: self.risk_score_version,
            options_fingerprint: self.options_fingerprint,
            truncated_shallow_clone: self.truncated_shallow_clone,
        }
        .is_compatible(options_fingerprint, current_shallow)
    }
}

/// The fields of a [`HistoryCache`] that [`HistoryCache::is_compatible`]
/// reads, deserialized from an entry without its event log. serde skips
/// the unknown `events` and `head_sha` keys without allocating, so
/// [`load_compatible`] can reject an entry for the price of a scan rather
/// than of building every event in it.
#[derive(Deserialize)]
struct EntryHeader {
    cache_schema_version: u32,
    vcs_schema_version: u32,
    risk_score_version: u32,
    options_fingerprint: u64,
    #[serde(default)]
    truncated_shallow_clone: bool,
}

impl EntryHeader {
    fn is_compatible(&self, options_fingerprint: u64, current_shallow: bool) -> bool {
        self.cache_schema_version == CACHE_SCHEMA_VERSION
            && self.vcs_schema_version == VCS_SCHEMA_VERSION
            && self.risk_score_version == RISK_SCORE_VERSION
            && self.options_fingerprint == options_fingerprint
            && self.truncated_shallow_clone == current_shallow
    }
}

// Entries deserialized in full, event log included, on this thread.
//
// `load_compatible` returns the same entries whether it parses every file
// in full or reads each header first, so no assertion on its result can
// tell the two apart and a revert would be silent. This is the observable
// `load_compatible_parses_only_compatible_entries` reads.
crate::observation::counter!(entries_parsed);

/// Deserialize a whole entry, `None` when it is not a valid one.
fn parse_entry(bytes: &[u8]) -> Option<HistoryCache> {
    entries_parsed::record();
    serde_json::from_slice(bytes).ok()
}

/// Digests of the walk inputs the repository supplies outside [`Options`].
///
/// Each is input the way an option is — it decides what the walk records
/// — while a change to it moves neither `HEAD` (the entry key) nor any
/// option field, so each has to enter [`fingerprint`] on its own. The
/// backend's `WalkContext` produces all five from the one mailmap
/// snapshot, the one diff platform (with the one index and the one read
/// of each attribute file its attribute stack is built from), the one
/// shallow-file read and the one config read of the rename limit its
/// walk was opened with.
/// The walk consumes the first three, so for them an entry's stamp and
/// its events cannot come from two reads (issue #1409); gix's walk
/// re-reads the shallow file, and `WalkContext` says why that pair heals
/// on the next run. Named fields rather than `u64` parameters, so a call
/// site cannot transpose them.
#[derive(Clone, Copy, Debug, Hash)]
pub(crate) struct WalkInputDigests {
    /// The effective mailmap, as gix merged it (issue #1262).
    pub mailmap: u64,
    /// The effective diff configuration — `diff.algorithm`,
    /// `core.bigFileThreshold`, and each `diff.<driver>` section's
    /// `algorithm`, `binary` and `textconv` presence — as gix configured
    /// the walk's diff platform from it (issue #1425).
    pub diff_config: u64,
    /// The `diff` attribute bindings — the index's `.gitattributes`
    /// blobs, the bytes of the attribute files gix reads outside the
    /// index, and `core.ignoreCase` — as the walk's platform resolves
    /// them (issue #1760).
    pub diff_attributes: u64,
    /// The shallow boundary, the set of commits `.git/shallow` lists, or
    /// the digest of no boundary for a clone with full history.
    pub shallow_boundary: u64,
    /// The rename limit the walk's similarity pass ran under —
    /// `diff.renameLimit` read through the trusted-section filter, else
    /// gix's default — or `None` when `follow_renames` is off and no
    /// pass runs, so toggling the limit with renames off retires nothing
    /// (#1814). The effective state, not the raw key: a limit edit under
    /// an unchanged `follow_renames` changes which rename edges a walk
    /// records, which the option fingerprint alone cannot see.
    pub rename_limit: Option<u64>,
}

/// A stable 64-bit fingerprint of everything that changes *which commits
/// the walk visits or how they are recorded* — the window lengths,
/// traversal mode, merge/rename/bot toggles, the bot pattern, and the
/// `--as-of` reference time from [`Options`], plus the repository-side
/// [`WalkInputDigests`].
///
/// # Walk input that lives outside `Options`
///
/// `inputs.mailmap` (issue #1262) covers the repository `.mailmap`: author
/// identities are canonicalised through it *at walk time* and stored in
/// the event log as digests, so a mailmap edit changes what a replay would
/// produce. Left out, an edited mailmap served stale author counts
/// indefinitely — the incremental splice re-persisted the pre-edit digests
/// under each new head, so the divergence outlived `HEAD` moving. The
/// backend's `WalkContext::mailmap_digest` documents what the value covers
/// and why it digests gix's merged snapshot rather than the raw source
/// bytes.
///
/// `inputs.diff_config` (issue #1425) covers the git diff configuration
/// the walk's blob-diff platform is built from, which decides the line
/// counts recorded per commit — Myers and histogram disagree on the same
/// edit, and a blob over `core.bigFileThreshold` is not diffed at all —
/// so a change served the old churn, and the splice carried it forward,
/// exactly as the mailmap did. `WalkContext::diff_config_digest` owns the
/// list of what it projects; the `git::cached` module docs record why
/// the configuration is fingerprinted rather than the algorithm pinned
/// in the walk.
///
/// `inputs.diff_attributes` (issue #1760) covers the `diff` attribute
/// bindings that route a path to a `diff.<driver>` section or mark it
/// `-diff`, which gix resolves for every walked commit from the *current*
/// index and attribute files. A binding change — a staged or committed
/// `.gitattributes`, `info/attributes`, the global file — rewrote the
/// churn a fresh walk records while this fingerprint stayed put, and the
/// splice carried the stale tail forward under each new head.
/// `WalkContext::diff_attributes_digest` says what the value hashes —
/// the content of every source, so a rule reorder or a case flip count
/// as much as a rule edit — and names the one residual risk: an
/// attribute source a future gix release adds that its list does not
/// name.
///
/// `inputs.shallow_boundary` covers the commits `.git/shallow` lists,
/// behind which the walk records nothing. The entry's shallow flag
/// (`truncated_shallow_clone`) sees only the boundary appearing or
/// vanishing (issue #810); a clone deepened in place by `git fetch
/// --deepen`, a larger `--depth` or an earlier `--shallow-since` is still
/// shallow and still at the same `HEAD`, so the entry walked at the old
/// depth was a pure hit and its truncated tail was spliced forward under
/// each new head. `WalkContext::shallow_boundary_digest` says what the
/// value hashes.
///
/// Adding a term retires every entry stamped before it on its own — the
/// value moves for an unchanged configuration — so neither #1262, #1425,
/// #1760 nor the shallow-boundary term bumped [`CACHE_SCHEMA_VERSION`];
/// that version is for a change in what a recorded event *means*.
///
/// Note what this term does *not* generalise to. An input is fingerprinted
/// only when it is hashed here, and what is hashed is the option's
/// *value*, never the behaviour it selects: `bot_pattern` is the pattern
/// string, so a change to how [`BotFilter`](super::identity::BotFilter)
/// *matches* that string leaves every fingerprint untouched. Such a change
/// belongs to [`CACHE_SCHEMA_VERSION`], which versions the meaning of a
/// recorded event — see its docs for the case-sensitivity bump (#1265)
/// that set the precedent.
///
/// Finalization-only knobs (`--risk-formula`, `--emit-author-details`,
/// `--author-hash-key` (#956), `--include-deleted`, the bus-factor options)
/// are deliberately excluded: they are applied at replay, so changing one
/// reuses the same event log — including re-finalizing a cached walk under
/// a different author-hash key without a re-walk.
/// The file-type scope (`--file-types`, #576) is excluded for the same
/// reason — the cached event log spans every touched file regardless of
/// scope, and the scope is re-applied to the freshly-enumerated seed and
/// at replay, so an entry stays reusable across scopes. The revision
/// spelling is excluded too — the resolved [`head_sha`] keys the entry,
/// so two refs naming the same commit share it.
///
/// [`head_sha`]: HistoryCache::head_sha
///
/// `DefaultHasher` is created with fixed keys, so the digest is stable
/// across processes built with the same toolchain (its `SipHasher13`
/// algorithm is not guaranteed stable across Rust releases — a bump
/// shifts every fingerprint, which costs a benign cold walk, never a
/// wrong hit). [`CACHE_SCHEMA_VERSION`] guards the *meaning* of the
/// inputs, so the fingerprint need only be self-consistent within one
/// format version.
#[must_use]
pub(crate) fn fingerprint(options: &Options, inputs: WalkInputDigests) -> u64 {
    let mut hasher = DefaultHasher::new();
    inputs.hash(&mut hasher);
    options.long_window_secs.hash(&mut hasher);
    options.recent_window_secs.hash(&mut hasher);
    options.full_history.hash(&mut hasher);
    options.include_merges.hash(&mut hasher);
    options.follow_renames.hash(&mut hasher);
    options.exclude_bots.hash(&mut hasher);
    options.bot_pattern.hash(&mut hasher);
    options.as_of.hash(&mut hasher);
    hasher.finish()
}

/// The default cache root: `$XDG_CACHE_HOME/big-code-analysis/vcs`, or the
/// platform equivalent (`%LOCALAPPDATA%` on Windows, `~/.cache` as the
/// POSIX fallback). `None` when no home/cache location can be resolved, in
/// which case caching is simply disabled rather than erroring.
#[must_use]
pub(crate) fn default_cache_dir() -> Option<PathBuf> {
    let suffix = Path::new("big-code-analysis").join("vcs");
    if let Some(xdg) = non_empty_env("XDG_CACHE_HOME") {
        return Some(PathBuf::from(xdg).join(&suffix));
    }
    #[cfg(windows)]
    if let Some(local) = non_empty_env("LOCALAPPDATA") {
        return Some(PathBuf::from(local).join(&suffix));
    }
    let home = non_empty_env("HOME")?;
    Some(PathBuf::from(home).join(".cache").join(&suffix))
}

/// Read an environment variable, treating an unset *or empty* value as
/// absent (an empty `HOME` is as useless as a missing one).
fn non_empty_env(key: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(key).filter(|value| !value.is_empty())
}

/// The per-repository sub-directory under `cache_root`, named by a hash of
/// the repository's canonical path so distinct working trees never share a
/// directory (and the same tree is stable across runs).
#[must_use]
pub(crate) fn repo_dir(cache_root: &Path, repo_canonical: &Path) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    repo_canonical.hash(&mut hasher);
    cache_root.join(format!("{:016x}", hasher.finish()))
}

/// The cache file for one `HEAD` SHA within a repository directory.
#[must_use]
pub(crate) fn entry_path(repo_dir: &Path, head_sha: &str) -> PathBuf {
    repo_dir.join(format!("{head_sha}.json"))
}

/// Load a single cache entry, returning `None` for a missing, unreadable,
/// or corrupt file (all non-fatal — the history is simply recomputed).
#[must_use]
pub(crate) fn load(path: &Path) -> Option<HistoryCache> {
    parse_entry(&std::fs::read(path).ok()?)
}

/// Load every entry in `repo_dir` whose versions, option fingerprint, and
/// shallow state match the current run, paired with its file path. Used to
/// find a prior entry whose `HEAD` is an ancestor of the current one for an
/// incremental walk. A non-existent directory yields an empty list.
///
/// Each file's [`EntryHeader`] is read before its events. Nothing deletes
/// an incompatible entry (another run with other options may still use
/// it), so they accumulate with every option, mailmap, diff-config or
/// shallow-boundary change, and a full parse of each would grow the cost
/// of every cache miss with that history rather than with the entries
/// that can serve it.
///
/// The price is a second scan of each compatible entry: the header pass
/// skips its events and the full parse reads them again. On a 1.3 MB
/// entry of 2,311 events, in an optimized build, a full parse took 2.1 ms,
/// the header alone 0.5 ms and both 2.6 ms, so a compatible entry costs a
/// quarter more than a full parse did and a stale one a quarter of it.
/// Compatible entries are few, about one per cached branch head, since a
/// splice deletes the ancestor entry it extended. One pass would need a
/// hand-written visitor that checks each header field as it arrives and
/// then reads or abandons the events (`Box<RawValue>` would not do it, as
/// capturing the events scans them too); that saves the 0.5 ms per
/// compatible entry, and most of a stale one's, for a second
/// `HistoryCache` deserializer to keep in step with the derive.
#[must_use]
pub(crate) fn load_compatible(
    repo_dir: &Path,
    options_fingerprint: u64,
    current_shallow: bool,
) -> Vec<(PathBuf, HistoryCache)> {
    let Ok(entries) = std::fs::read_dir(repo_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "json")
            && let Ok(bytes) = std::fs::read(&path)
            && serde_json::from_slice::<EntryHeader>(&bytes)
                .is_ok_and(|header| header.is_compatible(options_fingerprint, current_shallow))
            && let Some(cache) = parse_entry(&bytes)
        {
            out.push((path, cache));
        }
    }
    out
}

/// Monotonic counter making concurrent temp-file names unique within a
/// process; combined with the PID it avoids two writers colliding on the
/// same temporary path before the atomic rename.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Persist a cache entry atomically: write to a uniquely-named temporary
/// file in the destination directory, then rename it over the target so a
/// concurrent reader never observes a half-written file.
///
/// # Errors
///
/// Returns [`Error::Cache`] if the directory cannot be created or the
/// file cannot be written or renamed.
pub(crate) fn write_atomic(path: &Path, cache: &HistoryCache) -> Result<(), Error> {
    let dir = path
        .parent()
        .ok_or_else(|| Error::Cache(format!("cache path {} has no parent", path.display())))?;
    std::fs::create_dir_all(dir).map_err(|e| cache_io_err("create cache directory", dir, &e))?;

    let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{}.{unique}.tmp", std::process::id()));
    let json =
        serde_json::to_vec(cache).map_err(|e| Error::Cache(format!("serializing cache: {e}")))?;
    std::fs::write(&tmp, &json).map_err(|e| cache_io_err("write cache temp file", &tmp, &e))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        // Best-effort cleanup of the orphaned temp file on a failed rename.
        let _ = std::fs::remove_file(&tmp);
        cache_io_err("rename cache file", path, &e)
    })
}

/// Remove a repository's entire cache directory (`--clear-cache`). A
/// missing directory is success, not an error.
///
/// # Errors
///
/// Returns [`Error::Cache`] if the directory exists but cannot be removed.
pub(crate) fn clear_repo(repo_dir: &Path) -> Result<(), Error> {
    match std::fs::remove_dir_all(repo_dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(cache_io_err("clear cache directory", repo_dir, &e)),
    }
}

/// Build an [`Error::Cache`] naming the failed operation and path.
fn cache_io_err(action: &str, path: &Path, error: &std::io::Error) -> Error {
    Error::Cache(format!("{action} {}: {error}", path.display()))
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
