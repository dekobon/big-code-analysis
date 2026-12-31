# 80. An assertion that only runs at release time rots silently

**Lesson:** A check that runs only on a rare trigger is **not** a per-PR
gate — treat its load-bearing assertions as untested until they are
mirrored into the suite that runs on every PR, and extract
embedded-in-YAML scripts so they are lintable and locally runnable
(`make smoke`). The mirror counts only if it *discriminates*: when an
invariant is about a value's **representation** (integer vs float, one
error type vs another), assert the property that distinguishes them and
prove the discriminating power with a negative control.

Siting an assertion *only* on the rare trigger is legitimate but narrow.
It holds when the per-PR environment cannot produce the measurement
honestly — a wall clock on a shared runner — and then only if every
mechanical part of the guard is mirrored per-PR and the rare gate fails
fast rather than hanging. Audit such a gate for **direction of
degradation**: apparatus that emits numbers rather than verdicts tends to
report a truncated or empty measurement as an excellent one, so every
partial-measurement path needs its own explicit verdict rather than a
derived statistic.

**Three `v2.0.0` smoke assertions rotted between rc1 and the stable tag**
(#995, `6e23d46e`; hot-fixed in `c53e504b`). The wheel and release
workflows only run their matrices on a `v*` tag or an opt-in label, and
the assertions lived as inline shell/Python heredocs inside the workflow
YAML — invisible to `cargo test` and `pytest`. So the #530
integer-serialization change (`cyclomatic.sum` now emits `3`, not `3.0`)
and the #614 `AnalysisError` → `AnalysisFailure` rename left the smokes
asserting pre-2.0 strings; both stayed green on every PR and failed only
when the tag forced the matrix to run, blocking publication. The fix
extracts the smokes into checked-in `scripts/smoke/*`, mirrors the
invariants into per-PR tests, and adds a path-filtered `smoke-dryrun.yml`.

**The per-PR test that should have caught #530 coerced the regression
away** (#995). `format_smoke.rs` already round-tripped `cyclomatic.sum`
across JSON / YAML / TOML / CBOR — but every extractor read the value via
`as_f64()`, which yields `3.0` for both the integer `3` and the float
`3.0`. The round-trip passed identically before and after, so it could
never have flagged a `u64` → `f64` wire regression. The discriminating
check is `serde_json::Value::is_u64()`, now pinned with
`halstead.volume` as a negative control proving the assertion
distinguishes integers from floats.

**The converse: moving an assertion onto a rare trigger, and what had to
be true first** (#1068, `0eeb6fe0` / `93c23cd4`). The `cognitive` and
`tokens` deep-nesting tests carried wall-clock assertions per-PR, and
those produced a *false failure* in four environments: `windows-latest`
against an absolute 8 s budget (10.9 s), a local `make pre-commit`
running clippy alongside the suite (5.6x), the same host under load
(3.9x), and `cargo llvm-cov`, whose instrumentation skewed even a
best-of-three ratio to 3.5x. Since the `coverage` job runs in CI, the
assertion redded the build on a measurement artefact, and a shared runner
cannot produce an honest wall clock — so #1068 moved the timing half to a
quarterly bench. Three things made that acceptable rather than a rot
vector. Everything *mechanical* stayed per-PR as ordinary unit tests:
that each generated shape is affine in bytes, parses without error, and
nests proportionally to its depth parameter; that each probe's metric
reads non-zero on its own shape; that the log-log fit recovers 1.0, 2.0
and 0.0 on synthetic data. Second, the rare gate fails fast — a probe
exceeding `MAX_CELL_WALK` is abandoned before its deeper cells are built,
so a reintroduced quadratic walk is *reported* rather than left to run
out the job timeout. Third — what the first cut got wrong twice — the
apparatus degraded toward a flattering number: `run` pushed each cell
into the schedule before comparing it against the budget, so a rejected
cell was still walked once per round; and `Report::failures` reported an
abandoned probe by its fitted exponent, computed over the cells that
finished, printing `0.00 > 1.50` — a pass-shaped number for the worst
regression the gate can see. Both were caught in review, not by a failing
test, because neither produced a failure to catch.
