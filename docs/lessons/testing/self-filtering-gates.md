# 91. A gate can filter out its own subject before the check runs

**Lesson:** Before trusting a filtered gate, prove the subject reaches
the check and that reintroducing the guarded condition makes it fail.
A rule cannot protect an artifact the tool removes first. Inspect the
tool's input set; if it omits the subject, use an unfiltered check or
guard the raw artifact directly. Record the gap where a reader would
otherwise mistake a config entry or suppression marker for coverage.

A successful exit can mean that the subject passed its checks or that
it never reached them. The exit status alone cannot distinguish these
cases. A config entry or suppression marker suggests the subject was
checked, so its presence can end the investigation before anyone
inspects the filter.

**cargo-deny cannot guard `h2 0.3.27`** (RUSTSEC-2026-0258, Scorecard
alert #776; `3df3b2c3`, `b60943b5` — direct pushes to `main`, no PR).
The crate reached the tree only through `actix-web`'s default `http2`
feature, and no patched 0.3 release exists, so the fix was to drop the
feature: this daemon reaches the network through a plain
`HttpServer::bind`, which serves HTTP/1.x only. Note the reason is that
call and not a property of actix — `bind_auto_h2c` speaks plaintext
HTTP/2 without TLS, and is itself `#[cfg(feature = "http2")]`, so
dropping the feature removes the H2C entry point along with the
vulnerable crate. The obvious belt-and-braces guard, a `[bans] deny` on
`h2 <0.4.16`, was then found dead: re-enabling `actix-web/http2` left
cargo-deny silent on 0.19 and on the 0.20 CI's action bundled, with
`-L debug` logging `filtered h2 0.3.27`. That observation was right and
its diagnosis wrong. The filter was not krates dropping the crate; it
was the graph's roots. CI ran cargo-deny from the repository root with
no `--workspace`, and the root manifest is also the `big-code-analysis`
*package*, which does not depend on actix, so the web crate's whole
closure went unvisited. #1823 established that by measurement (155 of
374 crates unread) and `utils/check-deny-manifests.sh` now passes
`--workspace`; on the pre-fix lockfile the same ban then fires
(`error[banned]: crate 'h2 = 0.3.27'`), and it is in `deny.toml` as a
live guard beside the lockfile test. A `filtered <crate>` debug line
means *unreachable from the chosen roots*, not *invisible to
cargo-deny*; check the roots before concluding a check cannot see a
crate.

**A scaling probe that never reaches the scan it prices reads linear
with or without the memo** (#1602, #1697 cost audit). The probe's
comments sat inside the list; the scan walked the siblings after it;
the probe read 1.0 with the memo and 1.0 without. The proof the probe
discriminates is the same as this lesson's: remove the memo and watch
the exponent leave the bound (`docs/development/testing.md`, "Validate a
scaling probe by removing what it prices").

**Production readers were classified as tests** (#1777). PR #1780
introduced `cfg(any(<os>, test))` for the ELF reader; #1777 reused it
for the Mach-O and PE readers. Their inner `reader` modules compile
on the relevant OS or in tests, keeping unused parsers out of other
targets' builds under `-D warnings`. The self-scan's `exclude_tests`
classifier treats that shape as test code and prunes the parsers, so
their suppression markers were not what made the scan pass. An
unpruned `bca check --no-config --threshold nexits=5 -p <file>` found
`Headers::debug_directory` at 9 with no marker and `file_offset` at 15
with its marker attached to the inner closure instead of the function.
The two functions and the closure now carry markers for unpruned
checks. The cfg gates remain, and
`big-code-analysis-cli/src/build_info/build_id/elf.rs` documents the
self-scan's omission. Add `--no-suppress` to the command to inspect
scores behind the current markers as well.
