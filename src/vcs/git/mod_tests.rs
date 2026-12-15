use std::io::Write;
use std::path::Path;

use super::*;

#[test]
fn walk_err_wraps_into_walk_variant() {
    let err = walk_err("object missing");
    assert!(matches!(err, Error::Walk(msg) if msg == "object missing"));
}

#[test]
fn diff_err_wraps_into_diff_variant() {
    let err = diff_err("blob decode failed");
    assert!(matches!(err, Error::Diff(msg) if msg == "blob decode failed"));
}

#[test]
fn at_prefixed_epoch_is_parsed_by_the_fast_path() {
    // gix's date parser does not accept the bare `@<unix>` spelling, so a
    // correct parse here proves our fast-path ran — not the gix fallback.
    // This is what makes the negative test below load-bearing: if the
    // fast-path were deleted, this assertion would fail.
    assert_eq!(
        parse_timestamp("@1577836800").expect("epoch"),
        1_577_836_800
    );
}

#[test]
fn at_prefixed_non_numeric_timestamp_is_rejected() {
    // Pin the fast-path's *own* error message. A bare wildcard match
    // would also pass via the gix fallback (which rejects `@notanumber`
    // as InvalidTimestamp too), so it would not guard the fast-path.
    assert!(matches!(
        parse_timestamp("@notanumber"),
        Err(Error::InvalidTimestamp(msg)) if msg.contains("not a Unix timestamp")
    ));
}

/// An absolute date with no clock resolves to UTC midnight whenever it is
/// parsed. gix-date 0.19 fills a missing clock from the reference time it
/// is given, so passing it the wall clock made the result change from run
/// to run.
#[test]
fn a_date_without_a_clock_is_utc_midnight() {
    // expected: 2020-01-01T00:00:00Z = 18262 days * 86400 s.
    assert_eq!(parse_timestamp("2020-01-01").expect("date"), 1_577_836_800);
}

/// An absolute timestamp without an offset is read as UTC, not in the
/// host's timezone. On a UTC host this passes whichever reference the
/// parse is given; elsewhere it fails if the host zone leaks in.
#[test]
fn a_timestamp_without_an_offset_is_utc() {
    // expected: 2020-01-01T00:00:00Z, as above.
    assert_eq!(
        parse_timestamp("2020-01-01 00:00:00").expect("timestamp"),
        1_577_836_800
    );
    assert_eq!(
        parse_timestamp("2020-01-01T00:00:00").expect("timestamp"),
        1_577_836_800
    );
}

/// Relative spellings still resolve against the wall clock.
#[test]
fn a_relative_date_is_measured_from_now() {
    const WEEK: i64 = 7 * 86_400;
    let before = current_unix_seconds();
    let parsed = parse_timestamp("1 week ago").expect("relative date");
    let after = current_unix_seconds();
    assert!(
        (before - WEEK..=after - WEEK).contains(&parsed),
        "{parsed} is not one week before [{before}, {after}]"
    );
}

#[test]
fn current_unix_seconds_is_a_recent_wall_clock() {
    // 2020-01-01T00:00:00Z. Any sane build host's clock is well past
    // this, exercising the happy `duration_since(UNIX_EPOCH)` path.
    const JAN_1_2020: i64 = 1_577_836_800;
    assert!(current_unix_seconds() > JAN_1_2020);
}

/// A tree of `files` as `(name, contents)`, every one a regular blob.
pub(super) fn tree_of(repo: &gix::Repository, files: &[(&str, &[u8])]) -> gix::ObjectId {
    let mut entries: Vec<gix::objs::tree::Entry> = files
        .iter()
        .map(|(name, contents)| gix::objs::tree::Entry {
            mode: gix::objs::tree::EntryKind::Blob.into(),
            filename: (*name).into(),
            oid: repo.write_blob(contents).expect("write blob").detach(),
        })
        .collect();
    entries.sort();
    repo.write_object(&gix::objs::Tree { entries })
        .expect("write tree")
        .detach()
}

/// Write `tree` as the repository's `.git/index`, the way `git add`
/// stages it, so the next context reads its `.gitattributes` blobs from
/// the staged index rather than from one built off `HEAD`. The file gets
/// the process umask's permissions: the default sharing policy, and the
/// only one `gix` names without its `unstable` feature.
#[allow(clippy::default_trait_access)]
pub(super) fn stage_tree(repo: &gix::Repository, tree: gix::ObjectId) {
    repo.index_from_tree(&tree)
        .expect("index from tree")
        .write(gix::index::write::Options::default(), Default::default())
        .expect("write index");
}

/// Append `section` to the repository's own config file.
pub(super) fn append_config(dir: &Path, section: &str) {
    std::fs::OpenOptions::new()
        .append(true)
        .open(dir.join(".git").join("config"))
        .expect("open config")
        .write_all(section.as_bytes())
        .expect("append config");
}

/// `path` as a git config value: forward slashes only, since a
/// backslash in a value is an escape and gix's parser rejects an
/// unknown one — the Windows leg failed to open every repository whose
/// `core.attributesFile` was written as a native temp path (#1771 has
/// the CLI fixtures' copy of this).
pub(super) fn config_path(path: &Path) -> String {
    path.to_str()
        .expect("temp path is valid UTF-8")
        .replace('\\', "/")
}

/// A one-file tree naming `blob`, which the ODB need not contain. The
/// file is `.rs` so the default `metrics` file-type scope keeps it: an
/// out-of-scope file is skipped before its blob is read, and a `.txt`
/// here let the enumeration test pass on the walk's failure instead.
pub(super) fn tree_with(repo: &gix::Repository, blob: gix::ObjectId) -> gix::ObjectId {
    let tree = gix::objs::Tree {
        entries: vec![gix::objs::tree::Entry {
            mode: gix::objs::tree::EntryKind::Blob.into(),
            filename: "f.rs".into(),
            oid: blob,
        }],
    };
    repo.write_object(&tree).expect("write tree").detach()
}

/// Commit `tree` onto `HEAD` as `name <email>` at `time` (Unix seconds),
/// returning the commit id. The one place a test module builds a gix
/// signature and commit; `history::tests` and `blame::tests` reach it
/// too.
pub(super) fn commit_tree_as(
    repo: &gix::Repository,
    (name, email): (&str, &str),
    time: i64,
    tree: gix::ObjectId,
    parents: &[gix::ObjectId],
) -> gix::ObjectId {
    let time = format!("{time} +0000");
    let who = gix::actor::SignatureRef {
        name: name.into(),
        email: email.into(),
        time: time.as_str(),
    };
    repo.commit_as(who, who, "HEAD", "c", tree, parents.iter().copied())
        .expect("write commit")
        .detach()
}

/// Commit `tree` onto `HEAD` a day before now, inside every default window.
fn commit_tree(repo: &gix::Repository, tree: gix::ObjectId, parents: &[gix::ObjectId]) {
    commit_tree_as(
        repo,
        ("Ada", "ada@example.com"),
        current_unix_seconds() - 86_400,
        tree,
        parents,
    );
}

/// An id no fixture writes, so a tree naming it dangles.
fn dangling_blob() -> gix::ObjectId {
    gix::ObjectId::from_hex(b"3333333333333333333333333333333333333333").expect("valid hex")
}

// The three tree-diff visitors each read a blob through `change.diff`.
// A tree naming an unwritten blob is the one input that makes that read
// fail on demand, and each visitor must surface it as `Error::Diff`
// rather than skip the file.

#[test]
fn a_missing_blob_at_the_target_fails_enumeration_with_a_diff_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let repo = gix::init(dir.path()).expect("init repository");
    commit_tree(&repo, tree_with(&repo, dangling_blob()), &[]);

    let err = build(dir.path(), &Options::default()).expect_err("the target blob is missing");
    assert!(matches!(err, Error::Diff(_)), "got {err:?}");
}

/// The cached build takes the same seed enumeration through its own
/// `?` (`build_cached`, after the context opens): with the cache on,
/// a missing target blob must fail the build as `Error::Diff` before
/// anything is persisted — a seed error that was swallowed, or turned
/// into an empty index, would be stamped into the cache and served as
/// a hit on every later run. The one commit is dated two years back,
/// outside the default long window, so the walk never diffs it and the
/// seed is the only reader of the blob: a `?` the walk also takes would
/// otherwise mask the seed's (seen by perturbation — with the commit
/// inside the window, `unwrap_or_default()` on the seed still failed
/// the build, from the walk). The cache root is a scratch directory,
/// so no entry can pre-exist, and after the failure it holds none.
#[test]
fn a_missing_blob_at_the_target_fails_the_cached_build_with_a_diff_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let repo = gix::init(dir.path()).expect("init repository");
    commit_tree_as(
        &repo,
        ("Ada", "ada@example.com"),
        current_unix_seconds() - 2 * 365 * 86_400,
        tree_with(&repo, dangling_blob()),
        &[],
    );
    let cache_root = tempfile::tempdir().expect("cache dir");
    let config = crate::vcs::CacheConfig {
        dir: Some(cache_root.path().to_path_buf()),
        ..Default::default()
    };

    let err = build_cached(dir.path(), &Options::default(), &config)
        .expect_err("the target blob is missing");
    assert!(matches!(err, Error::Diff(_)), "got {err:?}");
    assert!(
        std::fs::read_dir(cache_root.path())
            .expect("list cache root")
            .next()
            .is_none(),
        "a failed seed persists nothing"
    );
}

#[test]
fn a_missing_blob_in_history_fails_the_walk_with_a_diff_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let repo = gix::init(dir.path()).expect("init repository");
    let tree = tree_with(&repo, dangling_blob());
    commit_tree(&repo, tree, &[]);
    let first = repo.head_id().expect("HEAD").detach();
    // The target tree is whole, so enumeration succeeds and the failure
    // can only come from the walk diffing it against the broken parent.
    let real = repo.write_blob(b"x\n").expect("write blob").detach();
    commit_tree(&repo, tree_with(&repo, real), &[first]);

    let err = build(dir.path(), &Options::default()).expect_err("the parent blob is missing");
    assert!(matches!(err, Error::Diff(_)), "got {err:?}");
}

#[test]
fn a_missing_blob_in_the_scored_commit_is_a_diff_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let repo = gix::init(dir.path()).expect("init repository");
    commit_tree(&repo, tree_with(&repo, dangling_blob()), &[]);

    let err = score_commit(dir.path(), "HEAD", &Options::default())
        .expect_err("the scored commit's blob is missing");
    assert!(matches!(err, Error::Diff(_)), "got {err:?}");
}
