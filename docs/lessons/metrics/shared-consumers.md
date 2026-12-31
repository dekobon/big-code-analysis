# 67. "Compute it once" is the wrong altitude when the consumers don't share the transform's parameters

**Lesson:** Before unifying N transforms of "the same" value, list each
consumer's *parameters*. If they differ, "compute it once" yields a value
that round-trips for one consumer and silently corrupts the rest — keep
the transforms separate and share only the genuinely identical sub-step.
**When a refactor's correctness depends on a parameter, vary that
parameter in the tests**, not just the inputs.

The "duplication" you set out to remove may never have been duplication:
N legitimately different transforms that merely looked alike.

**The `WalkFile` output-name unification, attempted then reverted** (#497
follow-up, preserved on `archive/walkfile-name-normalization`). `bca`
re-derived a file's canonical identity at four places — the
`[check.exclude]` glob matcher, the baseline keyer, `--changed-only`
scope filtering, and `bca diff` pairing. Four helpers answering "which
file is this?" read as a textbook "compute it once at the walk seam"
cleanup, so they were collapsed into a single canonical `name` relative
to the longest common ancestor of the seeds. It compiled, passed the
entire workspace suite and both self-scan tiers, and shipped **three
silent correctness regressions**: single-file `bca diff --since <file>`
reported every file as both added and removed; a subdirectory scope
wrote baseline keys that lost the scope prefix, so baselines stopped
suppressing; and `--changed-only` from a subdirectory dropped violations
— a gate bypass. The consumers have **heterogeneous anchors** — exclude
wants walk-root-relative, the baseline wants baseline-file-dir-relative,
`--changed-only` resolves against the CWD, `bca diff` wants
tree-root-relative — and one LCA-anchored string is *lossy*.

Two corollaries made it expensive to catch. The regressions were silent —
wrong keys and dropped violations, no crash, no failing test. And a
*uniform* gate hid them: every CI path and the self-scan run `--paths .`
from the repo root, the one configuration where all four anchors
coincide, so the coupling stayed invisible until a review varied the
invocation shape. Full analysis:
[`output_name_normalization_design.md`](../../development/output_name_normalization_design.md).
