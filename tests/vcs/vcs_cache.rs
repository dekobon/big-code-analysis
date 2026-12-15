//! Persistent change-history cache tests (issue #334).
//!
//! The cache is a pure optimization: every path through
//! [`build_history_index_cached`] — a fresh miss, a pure hit, an
//! incremental splice, or a force-push fallback — must produce the same
//! index an uncached [`build_history_index`] would at the same reference
//! time. These tests pin that invariant against real, deterministic git
//! repositories, plus the cache-file side effects (entry creation,
//! supersession, clearing) the issue's acceptance criteria call for.
// Exact-equality on the per-file `Stats` (which embed f64 signals) is the
// point: a cache hit must be *bit-identical* to a fresh walk.
#![allow(clippy::float_cmp)]

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};

use big_code_analysis::vcs::{
    self, CacheConfig, Options, build_history_index, build_history_index_cached, cache,
};

use crate::common;
use common::vcs_fixture::{DAY, FIXED_NOW, Repo, stats_for};

/// Options pinned to the fixture's reference time so windowing is stable
/// across the back-to-back runs a cache hit requires.
fn opts() -> Options {
    let mut options = Options::default();
    options.as_of = Some(FIXED_NOW);
    options.compute_bus_factor = true;
    options
}

/// A cache config rooted at an explicit temp directory.
fn config(dir: &Path, enabled: bool, clear: bool) -> CacheConfig {
    let mut config = CacheConfig::default();
    config.enabled = enabled;
    config.clear = clear;
    config.dir = Some(dir.to_path_buf());
    config
}

/// Comparable view of an index: every file's stats keyed by path. `Stats`
/// derives `PartialEq`, so this compares the full per-file signal set
/// (including the f64 entropy / risk fields) exactly.
fn snapshot(index: &vcs::HistoryIndex) -> BTreeMap<String, vcs::Stats> {
    index
        .iter()
        .map(|(path, stats)| (path.to_string_lossy().into_owned(), stats.clone()))
        .collect()
}

/// Count `*.json` cache entries anywhere under `root` (the cache nests one
/// directory per repository).
fn count_entries(root: &Path) -> usize {
    fn walk(dir: &Path, count: &mut usize) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, count);
            } else if path.extension().is_some_and(|ext| ext == "json") {
                *count += 1;
            }
        }
    }
    let mut count = 0;
    walk(root, &mut count);
    count
}

/// Overwrite every persisted `*.json` cache entry under `root` with
/// garbage, so the next run must recover by recomputing.
fn corrupt_entries(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            corrupt_entries(&path);
        } else if path.extension().is_some_and(|ext| ext == "json") {
            std::fs::write(&path, b"{ not valid").expect("corrupt");
        }
    }
}

/// Rewrite every persisted `*.json` cache entry under `root`, emptying its
/// `events` array while leaving the file valid JSON (so `cache::load`
/// succeeds rather than treating it as corrupt). A *served* hit on such an
/// entry replays zero events and yields an empty index — observably wrong —
/// so a test that asserts the correct non-empty answer fails if a stale
/// entry is wrongly reused, but passes if the fingerprint bypasses it.
fn empty_entry_events(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            empty_entry_events(&path);
        } else if path.extension().is_some_and(|ext| ext == "json") {
            let bytes = std::fs::read(&path).expect("read entry");
            let mut value: serde_json::Value =
                serde_json::from_slice(&bytes).expect("entry is valid JSON");
            value["events"] = serde_json::Value::Array(Vec::new());
            std::fs::write(&path, serde_json::to_vec(&value).expect("reserialize"))
                .expect("rewrite entry");
        }
    }
}

/// A small repo with three in-window commits touching two files.
fn build_repo() -> Repo {
    let repo = Repo::init();
    repo.write("a.rs", "fn a() {}\n");
    repo.commit(
        "Ada",
        "ada@example.com",
        FIXED_NOW - 30 * DAY,
        "feat: add a",
    );
    repo.write("b.rs", "fn b() {}\n");
    repo.commit(
        "Grace",
        "grace@example.com",
        FIXED_NOW - 10 * DAY,
        "fix: b crash",
    );
    repo.write("a.rs", "fn a() { work(); }\n");
    repo.commit("Ada", "ada@example.com", FIXED_NOW - 2 * DAY, "fix: a bug");
    repo
}

/// A repo whose single file is edited by two distinct identities, so a
/// `.mailmap` that folds one into the other is observable as
/// `authors_long` 2 → 1 (and in `ownership_top_share`, the bus factor, and
/// the distinct-author term of `risk_score`).
fn build_two_author_repo() -> Repo {
    let repo = Repo::init();
    repo.write("a.rs", "fn a() {}\n");
    repo.commit(
        "Ada",
        "ada@example.com",
        FIXED_NOW - 30 * DAY,
        "feat: add a",
    );
    repo.write("a.rs", "fn a() { work(); }\n");
    repo.commit(
        "Grace",
        "grace@example.com",
        FIXED_NOW - 10 * DAY,
        "fix: a crash",
    );
    repo
}

/// The `.mailmap` line that folds Grace's identity into Ada's.
const FOLD_GRACE_INTO_ADA: &str = "Ada <ada@example.com> Grace <grace@example.com>\n";

/// One file's distinct-author count over the long window.
fn authors_long(index: &vcs::HistoryIndex, path: &str) -> u32 {
    stats_for(index, path).authors_long
}

/// One file's added+deleted line churn over the long window.
fn churn_long(index: &vcs::HistoryIndex, path: &str) -> u64 {
    stats_for(index, path).churn_long
}

/// One file's commit count over the long window.
fn commits_long(index: &vcs::HistoryIndex, path: &str) -> u32 {
    stats_for(index, path).commits_long
}

/// A repo with five commits to one file, a day or more apart, so a
/// `--depth 1` clone of it holds one commit and a `--deepen 2` on that
/// clone reaches three while the clone stays shallow: two commits remain
/// behind the new boundary, so `is_shallow()` is as true after the deepen
/// as before it and only the boundary itself has moved.
fn build_five_commit_repo() -> Repo {
    let repo = Repo::init();
    for (revision, days_ago) in [40, 30, 20, 10, 2].into_iter().enumerate() {
        let mut body = String::new();
        for n in 0..=revision {
            writeln!(body, "fn f{n}() {{}}").expect("write to a String");
        }
        repo.write("a.rs", &body);
        repo.commit(
            "Ada",
            "ada@example.com",
            FIXED_NOW - days_ago * DAY,
            &format!("rev {revision}"),
        );
    }
    repo
}

/// Prime the cache on a depth-1 clone of the five-commit repo, checking
/// the fixture discriminates: the primed entry must see exactly one
/// commit, or deepening the clone changes nothing a stale hit could get
/// wrong. Returns the source as well, since a later `--deepen` fetches
/// from it and a dropped `Repo` is a deleted directory.
fn prime_depth_one_clone(cfg: &CacheConfig) -> (Repo, Repo) {
    let source = build_five_commit_repo();
    let clone = source.shallow_clone(1);
    let primed = build_history_index_cached(clone.path(), &opts(), cfg).expect("prime");
    assert!(primed.truncated_shallow_clone(), "the clone is shallow");
    assert_eq!(
        commits_long(&primed, "a.rs"),
        1,
        "a depth-1 clone must record one commit, or a deepen is not observable"
    );
    (source, clone)
}

/// The cached and uncached builds of a deepened, still-shallow clone
/// must agree, and the fresh build must show the deepen reached
/// `expected_commits` without unshallowing the clone — otherwise the
/// #810 flag guard would retire the entry on its own and the boundary
/// term would be untested.
fn assert_deepened_clone_agrees(clone: &Repo, cfg: &CacheConfig, expected_commits: u32) {
    let cached = build_history_index_cached(clone.path(), &opts(), cfg).expect("cached");
    let fresh = build_history_index(clone.path(), &opts()).expect("fresh");
    assert!(
        fresh.truncated_shallow_clone(),
        "the clone must still be shallow after the deepen"
    );
    assert_eq!(
        commits_long(&fresh, "a.rs"),
        expected_commits,
        "the deepen must reach the commits behind the old boundary"
    );
    assert_eq!(
        snapshot(&fresh),
        snapshot(&cached),
        "a deepen must invalidate the entry walked at the old depth"
    );
}

#[test]
fn a_deepened_shallow_clone_is_not_served_from_a_stale_entry() {
    // A `git fetch --deepen` on a clone that stays shallow moves neither
    // `HEAD` (the entry key) nor the `truncated_shallow_clone` flag that
    // #810 compares, so without the shallow-boundary fingerprint term the
    // entry walked at depth 1 was a pure hit and replayed one commit
    // where a fresh walk sees three.
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);
    let (_source, clone) = prime_depth_one_clone(&cfg);

    clone.git(&["fetch", "--quiet", "--deepen", "2"]);

    assert_deepened_clone_agrees(&clone, &cfg, 3);
}

#[test]
fn a_deepen_is_not_baked_into_the_incremental_splice() {
    // The worse half, as for the mailmap: a commit made after the deepen
    // moves `HEAD`, so the exact entry misses, but the depth-1 entry is
    // an ancestor candidate and the splice adopted its one-commit tail
    // and re-persisted it under the new head. The second cached build
    // reads that re-persisted entry back, so it checks what was written.
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);
    let (_source, clone) = prime_depth_one_clone(&cfg);

    clone.git(&["fetch", "--quiet", "--deepen", "2"]);
    clone.write(
        "a.rs",
        "fn f0() {}\nfn f1() {}\nfn f2() {}\nfn f3() {}\nfn f4() {}\nfn f5() {}\n",
    );
    clone.commit("Ada", "ada@example.com", FIXED_NOW - DAY, "rev 5");

    assert_deepened_clone_agrees(&clone, &cfg, 4);
    assert_deepened_clone_agrees(&clone, &cfg, 4);
}

#[test]
fn an_unreadable_shallow_boundary_fails_the_pure_hit_like_the_walk() {
    // The digest needs `.git/shallow` parsed before the exact entry is
    // looked up, so a corrupt file now refuses a pure hit it used to
    // serve. That matches the uncached build, whose walk gix fails on the
    // same file, rather than replaying an entry against a boundary
    // nothing can read (`WalkContext::open` documents the choice). The
    // uncached assertion carries the premise: should gix start tolerating
    // the file, it fails, and the cached half needs rethinking. Reading the
    // file as "no boundary" in `open` keeps this green (that digest misses
    // and the walk fails); dropping the read, so the old hit is served,
    // fails it.
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);
    let (_source, clone) = prime_depth_one_clone(&cfg);

    std::fs::write(clone.path().join(".git").join("shallow"), "not an id\n")
        .expect("corrupt .git/shallow");

    let cached = build_history_index_cached(clone.path(), &opts(), &cfg);
    assert!(
        cached.is_err(),
        "a pure hit over an unparseable boundary must fail"
    );
    let fresh = build_history_index(clone.path(), &opts());
    assert!(fresh.is_err(), "the uncached walk fails on the same file");
}

/// The two revisions of the issue's fixture (#1425): a unique line moves
/// across repeated content. Myers records the move as one line removed
/// and one added; histogram anchors on the low-occurrence line and
/// records six of each. `git diff --numstat` agrees (`1 1` under
/// `-c diff.algorithm=myers`, `6 6` under `histogram`), so the churn the
/// walk records for commit two is decided by `diff.algorithm`.
const UNIQUE_LINE_LAST: &str =
    "fn a() {}\nfn b() {}\nfn c() {}\nfn a() {}\nfn b() {}\nfn c() {}\nfn only_once() {}\n";
const UNIQUE_LINE_FIRST: &str =
    "fn only_once() {}\nfn a() {}\nfn b() {}\nfn c() {}\nfn a() {}\nfn b() {}\nfn c() {}\n";

/// `a.rs` churn over the fixture's two commits under each algorithm: the
/// seven lines commit one adds, plus commit two's `1 + 1` (Myers, git's
/// and gix's default) or `6 + 6` (histogram).
const CHURN_UNDER_MYERS: u64 = 7 + 1 + 1;
const CHURN_UNDER_HISTOGRAM: u64 = 7 + 6 + 6;

/// A repo whose single file's recorded churn depends on `diff.algorithm`.
///
/// The algorithm is pinned to git's default in the repository config, so
/// a contributor's global `diff.algorithm = histogram` cannot move the
/// primed value the tests compare the later edit against.
fn build_algorithm_sensitive_repo() -> Repo {
    build_algorithm_sensitive_repo_with(|_| {})
}

/// [`build_algorithm_sensitive_repo`] with `setup` run after the
/// algorithm pin and before the first commit, so a file it writes is
/// committed alongside `a.rs` and a key it sets is in place before any
/// priming.
fn build_algorithm_sensitive_repo_with(setup: impl FnOnce(&Repo)) -> Repo {
    let repo = Repo::init();
    repo.git(&["config", "diff.algorithm", "myers"]);
    setup(&repo);
    repo.write("a.rs", UNIQUE_LINE_LAST);
    repo.commit(
        "Ada",
        "ada@example.com",
        FIXED_NOW - 30 * DAY,
        "feat: add a",
    );
    repo.write("a.rs", UNIQUE_LINE_FIRST);
    repo.commit(
        "Ada",
        "ada@example.com",
        FIXED_NOW - 10 * DAY,
        "refactor: hoist only_once",
    );
    repo
}

#[test]
fn a_working_tree_mailmap_edit_is_not_served_from_a_stale_entry() {
    // Issue #1262, first repro: identities are canonicalised through the
    // mailmap at *walk* time and stored as digests, so an edit changes what
    // a replay should produce while moving neither `HEAD` (the entry key)
    // nor any field of `Options`. gix reads the working-tree `.mailmap`
    // uncommitted, so nothing about the commit graph changes at all.
    let repo = build_two_author_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    let primed = build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    assert_eq!(
        authors_long(&primed, "a.rs"),
        2,
        "the fixture must have two distinct identities before the mailmap, \
         or folding them is not observable"
    );

    repo.mailmap(FOLD_GRACE_INTO_ADA);

    let cached = build_history_index_cached(repo.path(), &opts(), &cfg).expect("cached");
    let fresh = build_history_index(repo.path(), &opts()).expect("fresh");
    assert_eq!(
        authors_long(&fresh, "a.rs"),
        1,
        "the mailmap must fold the two identities, or a stale hit and a \
         fresh walk agree for the wrong reason"
    );
    assert_eq!(
        snapshot(&fresh),
        snapshot(&cached),
        "a mailmap edit must invalidate the entry rather than replay it"
    );
}

#[test]
fn a_mailmap_edit_is_not_baked_into_the_incremental_splice() {
    // Issue #1262, second repro — the worse one. The splice adopts a cached
    // tail's events wholesale and re-persists them under the new head, so a
    // stale entry's pre-mailmap digests would survive `HEAD` moving and be
    // reproduced by every later pure hit, indefinitely.
    let repo = build_two_author_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    let primed = build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    assert_eq!(
        authors_long(&primed, "a.rs"),
        2,
        "the primed entry records two distinct identities"
    );

    // Commit the mailmap and advance `HEAD`, so the run below takes the
    // incremental path rather than the exact-entry hit. Committing is how
    // `HEAD` moves, not a second mailmap *source* under test: the file
    // stays in the work tree, and `open_mailmap` reads the work-tree copy
    // for any non-bare repo. The variable here is the cache path. (The
    // bare-repo `HEAD:.mailmap` source has no coverage; it is reachable
    // only from a repo with no work tree, which no fixture here builds.)
    repo.mailmap(FOLD_GRACE_INTO_ADA);
    repo.commit(
        "Ada",
        "ada@example.com",
        FIXED_NOW - 5 * DAY,
        "chore: add mailmap",
    );
    repo.write("a.rs", "fn a() { work(); more(); }\n");
    repo.commit(
        "Grace",
        "grace@example.com",
        FIXED_NOW - DAY,
        "fix: a crash again",
    );

    let spliced = build_history_index_cached(repo.path(), &opts(), &cfg).expect("incremental");
    let fresh = build_history_index(repo.path(), &opts()).expect("fresh");
    assert_eq!(
        authors_long(&fresh, "a.rs"),
        1,
        "the mailmap must fold the two identities across all four commits"
    );
    assert_eq!(
        snapshot(&fresh),
        snapshot(&spliced),
        "the splice must not adopt the cached tail's pre-mailmap digests"
    );

    // The entry the splice persisted must replay correctly too: staleness
    // baked in here is what outlives `HEAD` moving.
    let hit = build_history_index_cached(repo.path(), &opts(), &cfg).expect("pure hit");
    assert_eq!(
        snapshot(&fresh),
        snapshot(&hit),
        "the persisted entry replays the post-mailmap identities"
    );

    // …but that equality holds just as well if the run above *missed* and
    // cold-walked, so on its own it is "a fresh walk equals a fresh walk".
    // Emptying the entries and re-running separates the two: a served hit
    // now replays zero commits, a miss reproduces `fresh`.
    empty_entry_events(cache_dir.path());
    let served = snapshot(
        &build_history_index_cached(repo.path(), &opts(), &cfg).expect("emptied pure hit"),
    );
    assert!(!served.is_empty(), "the index seeds a.rs regardless of hit");
    assert!(
        served.values().all(|stats| stats.commits_long == 0),
        "the persisted entry was not served, so the assertion above was \
         comparing two cold walks"
    );

    // Cache-file hygiene rather than a #1262 claim: the pre-mailmap entry
    // fingerprints differently, so it is neither a splice base nor
    // superseded (a splice removes the ancestor it consumed) and lingers
    // until `--clear-cache`. Update this if fingerprint-orphaned entries
    // ever start being pruned — it pins current behaviour, not a contract.
    assert_eq!(
        count_entries(cache_dir.path()),
        2,
        "the pre-mailmap entry is bypassed, not spliced onto"
    );
}

#[test]
fn a_mailmap_file_config_edit_is_not_served_from_a_stale_entry() {
    // The digest hashes gix's *merged* mailmap snapshot rather than
    // re-deriving the source list, precisely so a source cannot be missed
    // (issue #1262). `mailmap.file` exercises that delegation on a source
    // the working-tree tests never reach: it is a path outside the
    // repository, so nothing about the tree or the commit graph changes.
    let repo = build_two_author_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    // The mailmap lives outside the work tree, so writing it cannot be
    // mistaken for the working-tree `.mailmap` source.
    let mailmap_home = tempfile::tempdir().expect("tempdir");
    let mailmap_path = mailmap_home.path().join("identities.mailmap");
    let mailmap_arg = mailmap_path.to_str().expect("temp path is valid UTF-8");
    repo.git(&["config", "mailmap.file", mailmap_arg]);

    let primed = build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    assert_eq!(
        authors_long(&primed, "a.rs"),
        2,
        "`mailmap.file` points at a file that does not exist yet, so the \
         two identities are still distinct"
    );

    std::fs::write(&mailmap_path, FOLD_GRACE_INTO_ADA).expect("write mailmap.file");

    let cached = build_history_index_cached(repo.path(), &opts(), &cfg).expect("cached");
    let fresh = build_history_index(repo.path(), &opts()).expect("fresh");
    assert_eq!(
        authors_long(&fresh, "a.rs"),
        1,
        "gix reads `mailmap.file`, or this test proves nothing about it"
    );
    assert_eq!(
        snapshot(&fresh),
        snapshot(&cached),
        "a `mailmap.file` edit must invalidate the entry too"
    );
}

#[test]
fn a_semantically_empty_mailmap_edit_still_hits_the_cache() {
    // The digest covers gix's *parsed* snapshot, not the source bytes, so
    // an edit that changes no mapping must not cost a cold walk — the one
    // behavioural difference between this and a byte digest, and the
    // claim `WalkContext::mailmap_digest` documents.
    let repo = build_two_author_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    repo.mailmap(FOLD_GRACE_INTO_ADA);
    build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    assert_eq!(count_entries(cache_dir.path()), 1, "one entry primed");

    // Emptying the primed entry's events makes a *served* hit observably
    // wrong (an empty index) while an invalidation recomputes the right
    // answer — so this distinguishes "hit" from "miss", which comparing
    // against a fresh walk alone cannot (#951's technique).
    empty_entry_events(cache_dir.path());

    // A comment and blank line: different bytes, identical mappings.
    repo.mailmap(&format!("# canonical identities\n\n{FOLD_GRACE_INTO_ADA}"));

    let cached = build_history_index_cached(repo.path(), &opts(), &cfg).expect("cached");
    let served = snapshot(&cached);
    // `all` over an empty map is vacuously true, and the seeded index is
    // the only reason it is not empty — assert the row exists first.
    assert!(!served.is_empty(), "the index seeds a.rs regardless of hit");
    assert!(
        served.values().all(|stats| stats.commits_long == 0),
        "the emptied entry was still served, so the comment-only edit did \
         not invalidate it"
    );
}

#[test]
fn a_diff_algorithm_change_is_not_served_from_a_stale_entry() {
    // Issue #1425, first repro: the blob-diff platform the walk records
    // churn through is configured from `diff.algorithm`, so a config edit
    // changes what a replay should produce while moving neither `HEAD`
    // (the entry key) nor any field of `Options` — the mailmap's class
    // (#1262), reached through the diff configuration instead.
    let repo = build_algorithm_sensitive_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    let primed = build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    assert_eq!(
        churn_long(&primed, "a.rs"),
        CHURN_UNDER_MYERS,
        "the fixture must prime under git's default Myers, or the edit \
         below changes nothing observable"
    );

    repo.git(&["config", "diff.algorithm", "histogram"]);

    let cached = build_history_index_cached(repo.path(), &opts(), &cfg).expect("cached");
    let fresh = build_history_index(repo.path(), &opts()).expect("fresh");
    assert_eq!(
        churn_long(&fresh, "a.rs"),
        CHURN_UNDER_HISTOGRAM,
        "histogram must record the moved line as six lines each way, or a \
         stale hit and a fresh walk agree for the wrong reason"
    );
    assert_eq!(
        snapshot(&fresh),
        snapshot(&cached),
        "a `diff.algorithm` edit must invalidate the entry rather than replay it"
    );
}

#[test]
fn a_diff_algorithm_change_is_not_baked_into_the_incremental_splice() {
    // Issue #1425, second repro — the worse one. The splice adopts a cached
    // tail's events wholesale and re-persists them under the new head, so
    // a stale entry's Myers-era churn would survive `HEAD` moving and be
    // reproduced by every later pure hit, indefinitely.
    let repo = build_algorithm_sensitive_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    let primed = build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    assert_eq!(
        churn_long(&primed, "a.rs"),
        CHURN_UNDER_MYERS,
        "the primed entry records the Myers churn"
    );

    // Change the algorithm, then advance `HEAD` by a one-line edit so the
    // run below takes the incremental path rather than the exact-entry hit.
    repo.git(&["config", "diff.algorithm", "histogram"]);
    repo.write("a.rs", &format!("{UNIQUE_LINE_FIRST}fn d() {{}}\n"));
    repo.commit("Ada", "ada@example.com", FIXED_NOW - DAY, "feat: add d");

    let spliced = build_history_index_cached(repo.path(), &opts(), &cfg).expect("incremental");
    let fresh = build_history_index(repo.path(), &opts()).expect("fresh");
    assert_eq!(
        churn_long(&fresh, "a.rs"),
        CHURN_UNDER_HISTOGRAM + 1,
        "histogram churn over the three commits: the two-commit value plus \
         the one line commit three adds"
    );
    assert_eq!(
        snapshot(&fresh),
        snapshot(&spliced),
        "the splice must not adopt the cached tail's Myers-era churn"
    );

    // The entry the splice persisted must replay correctly too: staleness
    // baked in here is what outlives `HEAD` moving.
    let hit = build_history_index_cached(repo.path(), &opts(), &cfg).expect("pure hit");
    assert_eq!(
        snapshot(&fresh),
        snapshot(&hit),
        "the persisted entry replays the histogram churn"
    );

    // …but that equality holds just as well if the run above *missed* and
    // cold-walked, so on its own it is "a fresh walk equals a fresh walk".
    // Emptying the entries and re-running separates the two: a served hit
    // now replays zero commits, a miss reproduces `fresh`.
    empty_entry_events(cache_dir.path());
    let served = snapshot(
        &build_history_index_cached(repo.path(), &opts(), &cfg).expect("emptied pure hit"),
    );
    assert!(!served.is_empty(), "the index seeds a.rs regardless of hit");
    assert!(
        served.values().all(|stats| stats.commits_long == 0),
        "the persisted entry was not served, so the assertion above was \
         comparing two cold walks"
    );

    // Cache-file hygiene rather than a #1425 claim: the Myers-era entry
    // fingerprints differently, so it is neither a splice base nor
    // superseded and lingers until `--clear-cache` — the same current
    // behaviour the mailmap splice test pins, not a contract.
    assert_eq!(
        count_entries(cache_dir.path()),
        2,
        "the Myers-era entry is bypassed, not spliced onto"
    );
}

#[test]
fn a_committed_diff_attribute_binding_is_not_baked_into_the_incremental_splice() {
    // Issue #1760, the issue's own table. The `diff.rs` driver exists and
    // selects histogram from the start, but binds nothing until a
    // `.gitattributes` routes `*.rs` to it; gix resolves that binding for
    // every walked commit from the current index, so committing it
    // rewrites the churn of the two commits already cached. Committing
    // moves `HEAD`, so the next run takes the incremental splice — and
    // under the pre-fix fingerprint adopted the Myers-era tail, then
    // re-persisted it under the new head for every later pure hit (9
    // against a fresh walk's 19, measured on the #1425 review branch).
    //
    // `core.attributesFile` is pinned to an empty file in the repository
    // config because production opens the repository under the host's
    // own configuration: a contributor's XDG attributes file binding
    // `*.rs` would otherwise decide what the fixture primes.
    let empty_attributes = tempfile::tempdir().expect("tempdir");
    let empty_attributes = empty_attributes.path().join("attributes");
    std::fs::write(&empty_attributes, b"").expect("write empty attributes file");
    let repo = build_algorithm_sensitive_repo_with(|repo| {
        repo.git(&[
            "config",
            "core.attributesFile",
            empty_attributes.to_str().expect("temp path is valid UTF-8"),
        ]);
        repo.git(&["config", "diff.rs.binary", "false"]);
        repo.git(&["config", "diff.rs.algorithm", "histogram"]);
    });
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    let primed = build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    assert_eq!(
        churn_long(&primed, "a.rs"),
        CHURN_UNDER_MYERS,
        "unbound, the driver applies to nothing and the fixture primes under \
         `diff.algorithm`'s Myers"
    );

    repo.write(".gitattributes", "*.rs diff=rs\n");
    repo.commit(
        "Ada",
        "ada@example.com",
        FIXED_NOW - DAY,
        "chore: route rust through its driver",
    );

    let spliced = build_history_index_cached(repo.path(), &opts(), &cfg).expect("incremental");
    let fresh = build_history_index(repo.path(), &opts()).expect("fresh");
    assert_eq!(
        churn_long(&fresh, "a.rs"),
        CHURN_UNDER_HISTOGRAM,
        "bound, the driver's histogram rewrites the churn of both cached \
         commits; the binding commit itself touches no `.rs` file"
    );
    assert_eq!(
        snapshot(&fresh),
        snapshot(&spliced),
        "the splice must not adopt the cached tail's unbound Myers churn"
    );

    let hit = build_history_index_cached(repo.path(), &opts(), &cfg).expect("pure hit");
    assert_eq!(
        snapshot(&fresh),
        snapshot(&hit),
        "the persisted entry replays the bound churn"
    );

    // As in the mailmap and algorithm splice tests: a cold walk equals a
    // fresh walk too, so empty the entries to show the run above was a
    // served hit on the entry the splice persisted.
    empty_entry_events(cache_dir.path());
    let served = snapshot(
        &build_history_index_cached(repo.path(), &opts(), &cfg).expect("emptied pure hit"),
    );
    assert!(!served.is_empty(), "the index seeds a.rs regardless of hit");
    assert!(
        served.values().all(|stats| stats.commits_long == 0),
        "the persisted entry was not served, so the assertion above was \
         comparing two cold walks"
    );

    // Cache-file hygiene, as the sibling splice tests pin it: the unbound
    // entry fingerprints differently, so it is neither a splice base nor
    // superseded and lingers until `--clear-cache`.
    assert_eq!(
        count_entries(cache_dir.path()),
        2,
        "the unbound entry is bypassed, not spliced onto"
    );
}

#[test]
fn a_reordered_info_attributes_is_not_served_from_a_stale_entry() {
    // The case that sank the first shape of the #1760 term, which
    // hashed the set of rules that *win* the attribute for the index's
    // files. `*.rs diff=rs` and `a.* diff` both match `a.rs`; the last
    // match wins, so swapping the two lines rebinds `a.rs` from the
    // histogram driver to the plain `diff`, and the churn moves — while
    // each rule still wins *somewhere* (`b.rs` for the first, `a.txt` for
    // the second), so the winning-rule set was unchanged and the stale
    // entry was a pure hit (12 against a fresh walk's 22, measured on the
    // review branch). The digest now hashes the file's bytes, which the
    // reorder moves. `info/attributes` is outside the work tree, so the
    // commit graph and the index are untouched.
    //
    // `core.attributesFile` is pinned to an empty file as in the sibling
    // test, since production opens under the host's configuration.
    let empty_attributes = tempfile::tempdir().expect("tempdir");
    let empty_attributes = empty_attributes.path().join("attributes");
    std::fs::write(&empty_attributes, b"").expect("write empty attributes file");
    let repo = build_algorithm_sensitive_repo_with(|repo| {
        repo.git(&[
            "config",
            "core.attributesFile",
            empty_attributes.to_str().expect("temp path is valid UTF-8"),
        ]);
        repo.git(&["config", "diff.rs.binary", "false"]);
        repo.git(&["config", "diff.rs.algorithm", "histogram"]);
        repo.write("b.rs", "fn b() {}\n");
        repo.write("a.txt", "plain\n");
    });
    let info_dir = repo.path().join(".git").join("info");
    std::fs::create_dir_all(&info_dir).expect("mkdir info");
    let info_file = info_dir.join("attributes");
    std::fs::write(&info_file, "*.rs diff=rs\na.* diff\n").expect("write info/attributes");
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    let primed = build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    assert_eq!(
        churn_long(&primed, "a.rs"),
        CHURN_UNDER_MYERS,
        "`a.* diff` is the last match for `a.rs`, so it diffs under the \
         platform's Myers rather than the driver's histogram"
    );
    empty_entry_events(cache_dir.path());

    std::fs::write(&info_file, "a.* diff\n*.rs diff=rs\n").expect("reorder info/attributes");

    let cached = build_history_index_cached(repo.path(), &opts(), &cfg).expect("cached");
    let fresh = build_history_index(repo.path(), &opts()).expect("fresh");
    assert_eq!(
        churn_long(&fresh, "a.rs"),
        CHURN_UNDER_HISTOGRAM,
        "reordered, `*.rs diff=rs` is the last match and the driver's \
         histogram applies, or the reorder changes nothing observable"
    );
    assert_eq!(
        snapshot(&fresh),
        snapshot(&cached),
        "a rule reorder in `info/attributes` must invalidate the entry rather \
         than replay its emptied events"
    );
}

/// A repository whose tip moves *and edits* two files in one commit, so
/// pairing them is the similarity pass's to do and `diff.renameLimit`
/// decides whether it runs: four permutations, which `1` (one squared)
/// refuses and the default of a thousand accepts (#1814). A followed
/// rename re-homes `a.rs`'s commit onto `x.rs` through the alias chain,
/// so the new path reads two commits; an unfollowed one is an addition
/// at the tip and reads one.
fn build_edited_move_repo() -> Repo {
    let repo = Repo::init();
    repo.write("a.rs", "fn a() {}\nfn a2() {}\nfn a3() {}\nfn a4() {}\n");
    repo.write("b.rs", "fn b() {}\nfn b2() {}\nfn b3() {}\nfn b4() {}\n");
    repo.commit(
        "Ada",
        "ada@example.com",
        FIXED_NOW - 2 * DAY,
        "feat: add a and b",
    );
    repo.git(&["rm", "-q", "a.rs", "b.rs"]);
    repo.write(
        "x.rs",
        "fn a() {}\nfn a2() {}\nfn a3() {}\nfn a4() {}\nfn a5() {}\n",
    );
    repo.write(
        "y.rs",
        "fn b() {}\nfn b2() {}\nfn b3() {}\nfn b4() {}\nfn b5() {}\n",
    );
    repo.commit(
        "Ada",
        "ada@example.com",
        FIXED_NOW - DAY,
        "refactor: move a and b",
    );
    // Pinned locally: the walk opens through `gix::discover`, which reads
    // the host's global config, and a `renameLimit` there would decide
    // the positive control.
    repo.git(&["config", "diff.renameLimit", DEFAULT_RENAME_LIMIT]);
    repo
}

/// gix's default `diff.renameLimit`, as a config value.
const DEFAULT_RENAME_LIMIT: &str = "1000";

#[test]
fn a_rename_limit_edit_is_not_served_from_a_stale_entry() {
    // `diff.renameLimit` is read from the repository, not from `Options`,
    // so the option fingerprint cannot see it move; the resolved limit
    // is a walk input of its own (#1814). The emptied-events technique
    // of the sibling tests makes a wrongly served entry observable: a
    // stale hit replays nothing and every file reads zero commits.
    let repo = build_edited_move_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    let primed = build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    assert_eq!(
        (commits_long(&primed, "x.rs"), churn_long(&primed, "x.rs")),
        (2, 5),
        "at the default limit the edited move is a rename, so `x.rs` inherits \
         `a.rs`'s commit and its four-line creation beside its own one-line edit"
    );
    empty_entry_events(cache_dir.path());

    repo.git(&["config", "diff.renameLimit", "1"]);

    let cached = build_history_index_cached(repo.path(), &opts(), &cfg).expect("cached");
    let fresh = build_history_index(repo.path(), &opts()).expect("fresh");
    assert_eq!(
        (commits_long(&fresh, "x.rs"), churn_long(&fresh, "x.rs")),
        (1, 5),
        "at a limit of one the move is an addition: one commit, the whole file \
         as churn, or the limit changes nothing observable"
    );
    assert_eq!(
        snapshot(&fresh),
        snapshot(&cached),
        "a `diff.renameLimit` edit must invalidate the entry rather than \
         replay its emptied events"
    );
    assert_eq!(
        count_entries(cache_dir.path()),
        1,
        "same `HEAD`, so the re-walk overwrites the stale entry under its key \
         rather than leaving two"
    );

    // The splice direction: an entry walked under one limit must not be
    // the base a later `HEAD` splices onto under another. Restore the
    // default, which fingerprints differently from the limit-one entry
    // just persisted, then advance `HEAD` so the run below looks for a
    // splice base rather than a pure hit.
    repo.git(&["config", "diff.renameLimit", DEFAULT_RENAME_LIMIT]);
    repo.write("z.rs", "fn z() {}\n");
    repo.commit("Ada", "ada@example.com", FIXED_NOW - DAY / 2, "feat: add z");
    let spliced = build_history_index_cached(repo.path(), &opts(), &cfg).expect("spliced");
    let fresh = build_history_index(repo.path(), &opts()).expect("fresh");
    assert_eq!(
        (commits_long(&fresh, "x.rs"), churn_long(&fresh, "x.rs")),
        (2, 5),
        "back at the default the rename is followed again"
    );
    assert_eq!(
        snapshot(&fresh),
        snapshot(&spliced),
        "the limit-one entry must not be the splice base for a default-limit walk"
    );
    assert_eq!(
        count_entries(cache_dir.path()),
        2,
        "the limit-one entry fingerprints differently, so it is neither a \
         splice base nor superseded (a splice removes the ancestor it consumed)"
    );
}

#[test]
fn a_diff_driver_algorithm_change_is_not_served_from_a_stale_entry() {
    // A `diff.<driver>.algorithm` overrides `diff.algorithm` for the paths
    // `.gitattributes` binds to the driver, so the driver sections are an
    // input of their own. The binding is committed up front and never
    // changes — the bindings are their own fingerprint term (#1760), and
    // this test is about the driver section — and the driver section
    // exists before priming, so the edit below changes the driver's
    // algorithm alone rather than creating the driver: a new section moves
    // the digest by name, which would mask a dropped `algorithm` term.
    // The driver's own algorithm is pinned to Myers as well: production
    // opens the repository under the host's global config, where a
    // `diff.rs.algorithm` would otherwise decide what the fixture primes.
    let repo = build_algorithm_sensitive_repo_with(|repo| {
        repo.write(".gitattributes", "*.rs diff=rs\n");
        repo.git(&["config", "diff.rs.binary", "false"]);
        repo.git(&["config", "diff.rs.algorithm", "myers"]);
    });
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    let primed = build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    assert_eq!(
        churn_long(&primed, "a.rs"),
        CHURN_UNDER_MYERS,
        "the bound driver primes under the Myers it is pinned to"
    );

    repo.git(&["config", "diff.rs.algorithm", "histogram"]);

    let cached = build_history_index_cached(repo.path(), &opts(), &cfg).expect("cached");
    let fresh = build_history_index(repo.path(), &opts()).expect("fresh");
    assert_eq!(
        churn_long(&fresh, "a.rs"),
        CHURN_UNDER_HISTOGRAM,
        "the driver's histogram must apply to the bound path, or this test \
         proves nothing about driver settings"
    );
    assert_eq!(
        snapshot(&fresh),
        snapshot(&cached),
        "a `diff.<driver>.algorithm` edit must invalidate the entry too"
    );
}

#[test]
fn a_big_file_threshold_change_is_not_served_from_a_stale_entry() {
    // `core.bigFileThreshold` decides whether a blob is diffed at all: one
    // over it is binary to the platform, so it records no churn and drops
    // out of the seeded file set. The seed is re-enumerated every run, so
    // output equality cannot tell a served entry from a miss here —
    // emptying the entry's events can (#951's technique): a served hit
    // then replays zero commits for the file that stays under the threshold.
    let repo = build_algorithm_sensitive_repo_with(|repo| repo.write("b.rs", "fn b() {}\n"));
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    empty_entry_events(cache_dir.path());

    // Between the two files' sizes: `a.rs` (78 bytes at both revisions)
    // becomes binary, `b.rs` (10 bytes) stays text.
    repo.git(&["config", "core.bigFileThreshold", "32"]);

    let cached = build_history_index_cached(repo.path(), &opts(), &cfg).expect("cached");
    let fresh = build_history_index(repo.path(), &opts()).expect("fresh");
    assert_eq!(
        snapshot(&fresh).keys().collect::<Vec<_>>(),
        ["b.rs"],
        "the threshold must drop a.rs from the seed, or it is not being read"
    );
    assert_eq!(
        stats_for(&fresh, "b.rs").commits_long,
        1,
        "b.rs keeps its commit, so an emptied served hit (zero) diverges"
    );
    assert_eq!(
        snapshot(&fresh),
        snapshot(&cached),
        "a `core.bigFileThreshold` edit must invalidate the entry rather than \
         replay its emptied events"
    );
}

#[test]
fn cache_hit_is_bit_identical_to_a_fresh_walk() {
    let repo = build_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    let uncached = build_history_index(repo.path(), &opts()).expect("uncached");
    let miss = build_history_index_cached(repo.path(), &opts(), &cfg).expect("miss writes");
    let hit = build_history_index_cached(repo.path(), &opts(), &cfg).expect("hit replays");

    assert_eq!(snapshot(&uncached), snapshot(&miss), "miss == uncached");
    assert_eq!(snapshot(&uncached), snapshot(&hit), "hit == uncached");
    assert_eq!(count_entries(cache_dir.path()), 1, "one entry persisted");
}

#[test]
fn incremental_splice_stitches_a_rename_in_a_new_commit() {
    // The trickiest correctness path: a *new* commit renames a file that a
    // *cached* commit had edited. The splice must re-home the cached edits
    // onto the new name — exactly as a full walk would — proving the raw
    // event log (location paths + rename edges, alias-resolved at replay)
    // survives the incremental boundary.
    let repo = Repo::init();
    repo.write("old.rs", "fn a() {}\n");
    repo.commit(
        "Ada",
        "ada@example.com",
        FIXED_NOW - 40 * DAY,
        "feat: add old",
    );
    repo.write("old.rs", "fn a() { work(); }\n");
    repo.commit(
        "Ada",
        "ada@example.com",
        FIXED_NOW - 20 * DAY,
        "fix: old bug",
    );

    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);
    build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime under old name");

    // New commit is a *pure* rename old.rs → new.rs (no content edit, so
    // gix detects a 100%-similarity rewrite the alias chain can follow).
    repo.git(&["mv", "old.rs", "new.rs"]);
    repo.commit(
        "Ada",
        "ada@example.com",
        FIXED_NOW - DAY,
        "refactor: rename",
    );

    let cached = build_history_index_cached(repo.path(), &opts(), &cfg).expect("incremental");
    let uncached = build_history_index(repo.path(), &opts()).expect("uncached");
    assert_eq!(
        snapshot(&uncached),
        snapshot(&cached),
        "cached edits re-home onto the renamed file across the splice"
    );
    // The renamed file carries the full history (all three commits).
    let new_stats = cached
        .iter()
        .find(|(path, _)| path.to_string_lossy() == "new.rs")
        .map(|(_, stats)| stats)
        .expect("new.rs ranked");
    assert_eq!(new_stats.commits_long, 3, "old edits follow the rename");
}

#[test]
fn incremental_walk_matches_a_full_walk_and_supersedes_the_tail() {
    let repo = build_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    // Prime the cache at the first HEAD.
    build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    assert_eq!(count_entries(cache_dir.path()), 1);

    // Advance HEAD by one commit; the cached run must splice it on.
    repo.write("c.rs", "fn c() {}\n");
    repo.commit("Ada", "ada@example.com", FIXED_NOW - DAY, "feat: add c");

    let cached = build_history_index_cached(repo.path(), &opts(), &cfg).expect("incremental");
    let uncached = build_history_index(repo.path(), &opts()).expect("uncached");
    assert_eq!(
        snapshot(&uncached),
        snapshot(&cached),
        "incremental splice == full walk"
    );
    // The spliced ancestor entry is removed, so only the new HEAD remains.
    assert_eq!(count_entries(cache_dir.path()), 1, "tail superseded");
}

#[test]
fn force_pushed_history_invalidates_rather_than_reusing_stale_events() {
    let repo = build_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    // Prime at the original HEAD (last commit churns a.rs by one line).
    build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");

    // Rewrite HEAD with materially different content (more churn) and a
    // new object id — a force-push: the cached head is no longer an
    // ancestor, so its events must not be reused.
    repo.write(
        "a.rs",
        "fn a() {\n    work();\n    more();\n    extra();\n}\n",
    );
    repo.git(&["add", "-A"]);
    repo.git_at(
        "Ada",
        "ada@example.com",
        FIXED_NOW - 2 * DAY,
        &[
            "commit",
            "--amend",
            "--no-verify",
            "-q",
            "-m",
            "fix: a bug harder",
        ],
    );

    let cached = build_history_index_cached(repo.path(), &opts(), &cfg).expect("post force-push");
    let uncached = build_history_index(repo.path(), &opts()).expect("uncached");
    assert_eq!(
        snapshot(&uncached),
        snapshot(&cached),
        "force-push recomputes; stale events are not reused"
    );
}

#[test]
fn cached_and_uncached_agree_under_emit_author_details() {
    // The cache stores only hashed author digests; replaying them must
    // reproduce the same emitted identities as a fresh walk (the digest is
    // injective, and a reconstructed identity hashes to itself).
    let repo = build_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let mut options = opts();
    options.emit_author_details = true;

    let fresh = build_history_index(repo.path(), &options).expect("fresh");
    let cfg = config(cache_dir.path(), true, false);
    let miss = build_history_index_cached(repo.path(), &options, &cfg).expect("miss");
    let hit = build_history_index_cached(repo.path(), &options, &cfg).expect("hit");

    assert_eq!(snapshot(&fresh), snapshot(&miss));
    assert_eq!(snapshot(&fresh), snapshot(&hit));
    // Sanity: author ids were actually emitted (so the parity above is
    // exercising the hashed-identity path, not comparing two `None`s).
    let stats = miss
        .iter()
        .find_map(|(_, stats)| stats.author_ids.as_ref())
        .expect("some file emitted author ids");
    assert_ne!(stats, &[] as &[String; 0], "author ids were emitted");
    // The emitted ids are full SHA-256 hex digests (64 chars), confirming
    // the cache stored digests and replay reproduced them verbatim — not
    // some truncated or double-hashed form.
    assert!(
        stats.iter().all(|digest| digest.len() == 64),
        "author ids are SHA-256 hex digests"
    );
}

#[test]
fn full_history_mode_caches_and_replays() {
    // `--full-history` opts out of the incremental splice (a full-DAG splice
    // is unsound), but a *pure hit* on an unchanged tree must still replay
    // correctly — the exact-entry path is traversal-mode-independent.
    let repo = build_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);
    let mut full = opts();
    full.full_history = true;

    let uncached = build_history_index(repo.path(), &full).expect("uncached full-history");
    let miss = build_history_index_cached(repo.path(), &full, &cfg).expect("miss writes");
    let hit = build_history_index_cached(repo.path(), &full, &cfg).expect("hit replays");
    assert_eq!(snapshot(&uncached), snapshot(&miss));
    assert_eq!(snapshot(&uncached), snapshot(&hit));
    assert_eq!(count_entries(cache_dir.path()), 1);
}

#[test]
#[cfg(unix)]
fn an_unwritable_cache_directory_degrades_gracefully() {
    use std::os::unix::fs::PermissionsExt;

    // A cache-write failure is an optimization miss, never a hard error:
    // the build must still return the correct index.
    let repo = build_repo();
    let cache_root = tempfile::tempdir().expect("tempdir");
    // A read-only root that does not yet contain the repo's sub-directory,
    // so `create_dir_all` (and therefore the write) fails.
    std::fs::set_permissions(cache_root.path(), std::fs::Permissions::from_mode(0o555))
        .expect("chmod read-only");
    let cfg = config(cache_root.path(), true, false);

    let result = build_history_index_cached(repo.path(), &opts(), &cfg);

    // Restore permissions before any assertion can unwind the temp-dir drop.
    std::fs::set_permissions(cache_root.path(), std::fs::Permissions::from_mode(0o755))
        .expect("restore perms");

    let cached = result.expect("build succeeds despite an unwritable cache");
    let uncached = build_history_index(repo.path(), &opts()).expect("uncached");
    assert_eq!(
        snapshot(&uncached),
        snapshot(&cached),
        "an unwritable cache does not change the result"
    );
}

#[test]
fn a_changed_window_is_not_served_from_a_stale_fingerprint() {
    let repo = build_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    // Prime with the default 12-month long window.
    build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");

    // Empty the primed entry's event log in place (still valid JSON, so it
    // loads as a hit candidate rather than being discarded as corrupt).
    //
    // Output equality alone cannot prove the window-driven fingerprint term
    // does its job: the pure-hit boundary gate (`walk_long_boundary <=
    // long_boundary`) passes in the superset direction, and replay
    // re-windows a 12-month event superset down to the current 7-day window,
    // so a *wrongly served* full entry would still yield the correct 7-day
    // answer (#951). Emptying the events breaks that self-correction — a
    // served stale hit now replays zero events and produces an empty index.
    // The shorter window changes the fingerprint, so a correct
    // `is_compatible` must reject this entry and recompute the right answer;
    // dropping `long_window_secs` from `fingerprint()` makes it served, and
    // the emptied events make that divergence observable.
    empty_entry_events(cache_dir.path());

    // Change *only* `long_window_secs`, so the `long_window_secs` term is the
    // sole fingerprint difference between prime and this run. Leaving
    // `recent_window_secs` at its default isolates the term under test —
    // dropping `long_window_secs.hash(...)` from `fingerprint()` then makes
    // the fingerprints collide and this run serve the emptied stale entry.
    let mut short = opts();
    short.long_window_secs = 7 * DAY;
    let cached = build_history_index_cached(repo.path(), &short, &cfg).expect("short cached");
    let uncached = build_history_index(repo.path(), &short).expect("short uncached");

    // The fresh short-window walk attributes the 2-day-old commit to a.rs,
    // so its `commits_long` is non-zero — an emptied served hit would zero
    // it, diverging here rather than coincidentally matching. (The snapshot
    // is never empty regardless, since b.rs is always present as a seed
    // file; the real divergence is on a.rs's in-window counts.)
    assert!(
        snapshot(&uncached)
            .get("a.rs")
            .is_some_and(|stats| stats.commits_long > 0),
        "the 2-day commit must rank a.rs, so an emptied served hit diverges"
    );
    assert_eq!(snapshot(&uncached), snapshot(&cached));
}

/// Set `cache_schema_version` to `version` in every persisted entry
/// under `root`, emptying its `events` as [`empty_entry_events`] does.
fn restamp_entries(root: &Path, version: u32) {
    empty_entry_events(root);
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            restamp_entries(&path, version);
        } else if path.extension().is_some_and(|ext| ext == "json") {
            let bytes = std::fs::read(&path).expect("read entry");
            let mut value: serde_json::Value =
                serde_json::from_slice(&bytes).expect("entry is valid JSON");
            value["cache_schema_version"] = version.into();
            std::fs::write(&path, serde_json::to_vec(&value).expect("reserialize"))
                .expect("rewrite entry");
        }
    }
}

/// The `cache_schema_version` of every persisted entry under `root`.
fn entry_versions(root: &Path) -> Vec<u64> {
    let mut versions = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return versions;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            versions.extend(entry_versions(&path));
        } else if path.extension().is_some_and(|ext| ext == "json") {
            let bytes = std::fs::read(&path).expect("read entry");
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).expect("entry is valid JSON");
            versions.push(value["cache_schema_version"].as_u64().expect("a version"));
        }
    }
    versions
}

/// An entry written before the `gix` 0.91 bump is walked again, not
/// replayed: version 3 recorded gix 0.90's rename pairings, which 0.91
/// does not reproduce, and nothing the fingerprint hashes tells the two
/// apart. The entry's events are emptied so a served stale entry would
/// show as an empty history, and the run rewrites it at the current
/// version.
#[test]
fn an_entry_from_before_the_gix_0_91_pairing_is_rewalked() {
    let repo = build_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);
    build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");
    restamp_entries(cache_dir.path(), 3);

    let cached = build_history_index_cached(repo.path(), &opts(), &cfg).expect("cached");
    let uncached = build_history_index(repo.path(), &opts()).expect("uncached");
    assert!(
        commits_long(&uncached, "a.rs") > 0,
        "the fixture has history, so a served emptied entry would diverge"
    );
    assert_eq!(snapshot(&uncached), snapshot(&cached));
    assert_eq!(
        entry_versions(cache_dir.path()),
        [u64::from(cache::CACHE_SCHEMA_VERSION)],
        "the stale entry is rewritten at the current version"
    );
}

#[test]
fn clear_cache_removes_persisted_entries() {
    let repo = build_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");

    build_history_index_cached(repo.path(), &opts(), &config(cache_dir.path(), true, false))
        .expect("prime");
    assert!(count_entries(cache_dir.path()) >= 1);

    // `clear` with caching otherwise disabled wipes without re-priming.
    build_history_index_cached(repo.path(), &opts(), &config(cache_dir.path(), false, true))
        .expect("clear");
    assert_eq!(count_entries(cache_dir.path()), 0, "cleared, not re-primed");
}

#[test]
fn no_cache_neither_reads_nor_writes() {
    let repo = build_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), false, false);

    let disabled = build_history_index_cached(repo.path(), &opts(), &cfg).expect("disabled");
    let uncached = build_history_index(repo.path(), &opts()).expect("uncached");
    assert_eq!(snapshot(&uncached), snapshot(&disabled));
    assert_eq!(count_entries(cache_dir.path()), 0, "nothing written");
}

#[test]
fn a_corrupt_entry_is_recomputed_not_fatal() {
    let repo = build_repo();
    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");

    // Overwrite every persisted entry with garbage; the next run must
    // recover by recomputing rather than erroring.
    corrupt_entries(cache_dir.path());

    let recovered = build_history_index_cached(repo.path(), &opts(), &cfg).expect("recover");
    let uncached = build_history_index(repo.path(), &opts()).expect("uncached");
    assert_eq!(snapshot(&uncached), snapshot(&recovered));
}

/// Performance acceptance check (issue #334): an incremental update of a
/// small delta on a large history must be far cheaper than a full walk.
///
/// `#[ignore]`d because it builds a few hundred commits through the `git`
/// CLI (seconds), which is too slow for the per-PR suite. Run with
/// `cargo test --features vcs --test vcs_cache -- --ignored`. The
/// supersession assertion in the non-ignored incremental test already
/// proves the *splice path* is taken; this adds the wall-clock evidence.
#[test]
#[ignore = "builds a large history; run explicitly with --ignored"]
fn incremental_update_is_much_cheaper_than_a_full_walk() {
    use std::time::Instant;

    let repo = Repo::init();
    let base = FIXED_NOW - 200 * DAY;
    let bulk = 400;
    for i in 0..bulk {
        repo.write("a.rs", &format!("fn a() {{ /* rev {i} */ }}\n"));
        repo.commit(
            "Ada",
            "ada@example.com",
            base + i64::from(i) * 600,
            &format!("edit {i}"),
        );
    }

    let cache_dir = tempfile::tempdir().expect("tempdir");
    let cfg = config(cache_dir.path(), true, false);

    // Prime the cache over the whole history.
    build_history_index_cached(repo.path(), &opts(), &cfg).expect("prime");

    // Append a 100-commit delta.
    for i in bulk..bulk + 100 {
        repo.write("a.rs", &format!("fn a() {{ /* rev {i} */ }}\n"));
        repo.commit(
            "Ada",
            "ada@example.com",
            base + i64::from(i) * 600,
            &format!("edit {i}"),
        );
    }

    let full_start = Instant::now();
    let full = build_history_index(repo.path(), &opts()).expect("full");
    let full_elapsed = full_start.elapsed();

    let inc_start = Instant::now();
    let incremental = build_history_index_cached(repo.path(), &opts(), &cfg).expect("incremental");
    let inc_elapsed = inc_start.elapsed();

    assert_eq!(snapshot(&full), snapshot(&incremental), "still correct");
    assert!(
        inc_elapsed * 2 < full_elapsed,
        "incremental ({inc_elapsed:?}) should be far cheaper than a full walk ({full_elapsed:?})"
    );
}

/// The cache's public schema surface is wired up — a smoke check that the
/// re-exported version constant and config type are reachable from a
/// downstream crate (the published API the front ends depend on).
#[test]
fn public_cache_surface_is_reachable() {
    let _: PathBuf = config(Path::new("/tmp/x"), true, false)
        .dir
        .expect("dir set");
    assert_eq!(cache::CACHE_SCHEMA_VERSION, vcs::CACHE_SCHEMA_VERSION);
}
