# 6. Snapshot tests pin behaviour, not correctness

**Lesson:** When writing or accepting a snapshot, ask: "if the code were
wrong in a plausible way, would this snapshot still pass?" If yes,
derive at least one assertion from an external source — the metric
specification, a hand-computed value, or a reference implementation in
another language module — never from the current code's output. Keep at
least one hand-derived test per metric per language as an external
anchor; snapshots are scaffolding around it, not a substitute. The same
holds wherever the expected value is *produced* rather than asserted: a
gate checking generated artifacts against their generator, or a triage
computed from the model it is meant to audit, can only confirm that
model. Name the oracle outside it — prior human work, the previous
revision, a fresh-context reviewer — before trusting a green result. A
hand-typed expected value is no exception when its author also wrote
the rule under test: check it against the construct's spelled-out twin
(`case a, b` against `if a || b`) and against the same input on `main`.

`AGENTS.md` carries the enforceable form of this ("Anchor every
`insta::assert_json_snapshot!` call", with the three acceptable anchor
shapes), and `utils/check-snapshot-anchors.py` gates it against
`.snapshot-anchor-baseline.txt`. What follows is why that gate exists.

`insta` records whatever the code emits when the test is written. If the
code is wrong, the snapshot freezes the wrong value, and
`cargo insta test --accept` rubber-stamps it with no human verification.

**JS-family Halstead snapshots agreed with misclassified operators.**
Issues #35, #42, #45, and #50 each involved an operator wrong in two to
four modules. Every snapshot passed, because each pinned the buggy `n1`
/ `n2` rather than values derived from the Halstead specification. The
bugs survived until someone audited the operator list against language
documentation.

**The human-readable derivation drifts while the snapshot stays right**
(#143, `2799547`). The Tcl `tcl_logical_operators` test carried a
`// &&=1 and ||=1 inside expr; sum=3` comment against an accepted value
of 5 — the comment forgot the outer `if`. The snapshot was correct; only
the prose had drifted, and the mismatch was invisible until the bare
snapshot gained an `assert_eq!(…, 5.0)` immediately above it. A comment
can silently desync from reality; a literal value in source cannot.

**A generated gate checked against its own generator** (#1478, PR #1479).
`check-test-lang-gates.py` derived ~3,200 per-language `#[cfg]` markers,
and its `over_gated` check compared each against that same derivation —
so it could catch a hand edit and nothing else. Comparison rules that
stopped at the first `(` of an `assert_eq!`, or read a variant's
`.extensions()` receiver as a parse, gated 34 grammar-free tests onto
languages they never touch; the check stayed green, and a triage run to
confirm the branch ("3,001 lost builds, 0 suspicious") used the same
derivation and certified every one. The defects were found by oracles
outside the model: the 167 gates humans had written earlier, which the
generator had to reproduce before generating anything; a comparison
against the previous revision, which caught two parity sweeps gated on
four of the twenty-three language features; and a fresh-context review.
That comparison was also the one check a PR label switched off — on the
very PR where the derivation's bugs were live.

**Hand-typed expectations that agreed with the rule they tested**
(#1448, #1453, PR #1524; #1523). Four ABC fixes passed their own
anchored tests and fell only to a whole-branch review. Ruby
`when a, b` scored below `if a || b` and `when -a && -b` below
`when -a`; the #1448 gate's C++ folds and the Go port's `case *p:`
dropped to 0 against `main`, where `if *p` was already 0, so no twin
could show it. Each expected value
came from the reasoning that wrote the code, so the anchor `AGENTS.md`
requires certified the rule rather than checked it.

For grammar bumps, run `cargo insta test --accept` per file only after
spot-checking that the diff is metric values shifting in a direction
consistent with the grammar change, not structural changes hiding a
regression.
