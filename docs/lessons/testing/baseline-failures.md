# 60. "Fails on the branch" is not "fails on `main`"

**Lesson:** Bisect against `main` before calling a failure pre-existing.
A downstream assertion green on `main` and red on your branch is your
regression to fix, not a background condition to step around. And run
`cargo test --workspace --all-features` after any change to metric
computation or AST traversal — `AGENTS.md` requires it because the
crates that pin concrete metric numbers are exactly the ones a
library-scoped run skips.

`big-code-analysis-cli`, `-web`, and `-py` each assert concrete values:
the web crate's `test_web_metrics_json` compares a full serialized blob
byte-for-byte, and the py SARIF / threshold tests pin per-metric numbers.
`cargo test -p big-code-analysis` never compiles any of them.

**The #437 LOC min/max fix went stale in the web crate** (#437,
`cbe18b21`; fix `bdc44a13`). Making `compute_minmax` include each
container's own span legitimately raised `sloc_max` / `cloc_max` /
`blank_max`, shifting `test_web_metrics_json`'s expected JSON. The review
ran only `-p big-code-analysis` and merged clean; the failure surfaced at
the full-workspace gate. A subsequent agent then dismissed it as
"pre-existing" without checking `main` — but it passed on `main` and
failed on the branch, which is the definition of a regression.
