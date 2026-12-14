//! Pins the workspace lockfile against `h2 0.3` (RUSTSEC-2026-0258) and
//! against `cookie` below its RUSTSEC-2026-0594 fix.
//!
//! `actix-http` 3 is pinned to `h2 0.3`, whose last release (0.3.27)
//! queues empty HTTP/2 DATA frames without limit; the fix exists only in
//! `h2 0.4.16`. This crate keeps the line out of the graph by building
//! `actix-web` without its `http2` feature — a plaintext daemon never
//! negotiates HTTP/2 anyway — and the lockfile drops the crate once no
//! workspace member can enable it.
//!
//! `deny.toml` bans `h2 <0.4.16` as well. That ban is live only while
//! cargo-deny roots its graph at every workspace member (`--workspace`,
//! which `utils/check-deny-manifests.sh` passes since #1823): rooted at
//! the root package alone, as CI once ran it, this crate's closure is
//! never visited and the ban cannot fire — which was misread as krates
//! filtering the crate out when the feature was dropped. This test reads
//! the lockfile directly, so it holds whatever roots a future cargo-deny
//! invocation selects, when `http2` comes back through a re-enabled
//! default or a new dependency that turns it on.
//!
//! `cookie` is held out the same way. `actix-web` 4 depends on
//! `cookie 0.16`, whose private (encrypted) jar can repeat a nonce after
//! `fork`; the fix is in `cookie 0.18.3`. The API sets and reads no cookie,
//! so this crate builds `actix-web` without its `cookies` feature and the
//! lockfile carries no `cookie` at all. Unlike `h2`, nothing else depends
//! on it, so the pin has no entry to count; the test checks instead that the
//! scan still finds a package the lockfile must hold.

use std::path::Path;

/// First `h2` release with the RUSTSEC-2026-0258 fix.
const H2_FIXED: (u64, u64, u64) = (0, 4, 16);

fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v.split('.').map(|p| p.parse::<u64>().ok());
    Some((it.next()??, it.next()??, it.next()??))
}

/// First `cookie` release with the RUSTSEC-2026-0594 fix.
const COOKIE_FIXED: (u64, u64, u64) = (0, 18, 3);

/// Every entry of `package` in a `Cargo.lock`, as `(major, minor, patch)`.
fn locked_versions(lock: &str, package: &str) -> Vec<(u64, u64, u64)> {
    let name = format!("name = \"{package}\"");
    let mut versions = Vec::new();
    let mut in_package = false;
    for line in lock.lines() {
        if line == "[[package]]" {
            in_package = false;
        } else if line == name {
            in_package = true;
        } else if in_package && let Some(v) = line.strip_prefix("version = \"") {
            let v = v.trim_end_matches('"');
            versions.push(
                parse_version(v).unwrap_or_else(|| panic!("unparseable {package} version {v:?}")),
            );
        }
    }
    versions
}

/// Every `h2` entry in the workspace `Cargo.lock`, as `(major, minor, patch)`.
fn locked_h2_versions(lock: &str) -> Vec<(u64, u64, u64)> {
    locked_versions(lock, "h2")
}

fn workspace_lock() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../Cargo.lock");
    std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{} must be readable from the web crate dir: {e}",
            path.display()
        )
    })
}

#[test]
fn lockfile_carries_no_cookie_release_older_than_the_rustsec_2026_0594_fix() {
    let lock = workspace_lock();
    // Non-vacuity: `actix-web` is this crate's own dependency, so a scan
    // that finds none of it no longer matches cargo's lockfile format.
    assert!(
        !locked_versions(&lock, "actix-web").is_empty(),
        "no actix-web entry in Cargo.lock: the `[[package]]` scan no longer matches \
         cargo's lockfile format"
    );
    let vulnerable: Vec<_> = locked_versions(&lock, "cookie")
        .into_iter()
        .filter(|v| *v < COOKIE_FIXED)
        .collect();
    assert!(
        vulnerable.is_empty(),
        "Cargo.lock resolves cookie {vulnerable:?}, below the RUSTSEC-2026-0594 fix \
         {COOKIE_FIXED:?}; something re-enabled `actix-web/cookies` (see \
         big-code-analysis-web/Cargo.toml)"
    );
}

#[test]
fn locked_versions_reads_only_the_named_package() {
    let lock = "[[package]]\nname = \"cookie\"\nversion = \"0.16.2\"\n\n\
                [[package]]\nname = \"cookie_store\"\nversion = \"0.21.1\"\n\n\
                [[package]]\nname = \"cookie\"\nversion = \"0.18.3\"\n";
    assert_eq!(
        locked_versions(lock, "cookie"),
        vec![(0, 16, 2), (0, 18, 3)]
    );
    assert_eq!(locked_versions(lock, "h2"), vec![]);
}

#[test]
fn lockfile_carries_no_h2_release_older_than_the_rustsec_2026_0258_fix() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../Cargo.lock");
    let lock = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{} must be readable from the web crate dir: {e}",
            path.display()
        )
    });
    let versions = locked_h2_versions(&lock);
    // Non-vacuity: h2 0.4 is in the lock through other dependents today,
    // so an empty scan means the selector broke — or the last dependent
    // left, in which case this test has nothing to pin and should go.
    assert!(
        !versions.is_empty(),
        "no h2 entry in Cargo.lock: either the `[[package]]` scan no longer matches \
         cargo's lockfile format, or nothing depends on h2 any more and this test is \
         obsolete"
    );
    let vulnerable: Vec<_> = versions.iter().filter(|v| **v < H2_FIXED).collect();
    assert!(
        vulnerable.is_empty(),
        "Cargo.lock resolves h2 {vulnerable:?}, below the RUSTSEC-2026-0258 fix \
         {H2_FIXED:?}; something re-enabled `actix-web/http2` (see \
         big-code-analysis-web/Cargo.toml)"
    );
}

#[test]
fn locked_h2_versions_reads_each_package_block_independently() {
    let lock = "[[package]]\nname = \"h2\"\nversion = \"0.3.27\"\n\n\
                [[package]]\nname = \"http\"\nversion = \"0.2.12\"\n\n\
                [[package]]\nname = \"h2\"\nversion = \"0.4.18\"\n";
    assert_eq!(locked_h2_versions(lock), vec![(0, 3, 27), (0, 4, 18)]);
}
