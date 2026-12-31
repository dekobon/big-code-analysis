# 99. A probe guards only the axis it grows

**Lesson:** When a change adds a walk that *descends* — into a
preprocessor conditional, a parenthesised expression, a nested block —
give it a `bench-scaling` probe whose size axis is nesting **depth**, and
watch it fail with the defect reinstated. A width probe over the same
construct measures the sibling loop and fits linear while the descent is
quadratic in depth. Choose the axis from the shape of the work, not from
the shape of the fixture that was convenient to render: every loop the
walk runs per node is a candidate axis, and the probe must grow the one
that loop runs over.

The gates cannot tell the two apart. `probe_workload_is_exercised`
checks that the measured metric comes from the repeated construct, and
the exponent bound checks the fit, so a width probe that renders a
thousand siblings in a row satisfies both — and a walk that re-descends
a nest for each sibling is still linear on it when the nest is one
level deep, or absent. Pre-commit, bench-scaling and chain-audit all
pass; only an input nested as deep as it is wide shows the slope.
(cf. lesson 96, where the probe's *shape* hid the cost.)

**Nested `#ifdef` chains were O(depth²) under three green gates**
(#1613). `conditional_declares` answered "does this conditional hold a
declaration" by walking every branch at every depth, and the stretch
scan asked it for each comment — so a doc comment above each level of a
nest cost O(depth) per comment. The two probes added with the change,
`loc/c-dangling-docs` and `loc/cpp-structural-docs`, repeat a doc block
above an `#include` — no conditional at all — and fit 1.00 and 1.03. A
reviewer's depth fixture ran 8.1 s at 8,000 levels, ×4 per doubling.
The answer is now memoised per conditional for the walk, and
`loc/c-nested-conditional-docs` fits 2.01 with the memo disabled and
1.00 with it. The parenthesised-docstring walk of #1610 carries the
same exposure and had the same gap: its cap at 200 levels was bounded
by CPython's `MAXLEVEL`, and `halstead/python-nested-paren` was added
only when a review noticed that no probe priced the cap.

**The right axis on the wrong spelling measures the lazy path** (#1696).
`nom/wide-arrow-array` grew width, the axis of the JS arrow gate's
sibling scan, and read 0.99 — on `const cb = [() => 1, …]`, a *bound*
arrow whose ancestor test answers before the scan is asked. The
positional form `run(() => 1, …)` the scan exists for took 3.4 s at
4,000 and was never rendered. Grow the axis on the spelling that reaches
the code under test, and confirm by reinstating the defect that the
probe moves.

**And the construct the workload renders must reach the arm**
(#1748). #1603 named `halstead/perl-dash-keys` as the guard for the
`-and` / `-not` sign test, and its exponent would have stayed near
1.0 with the quadratic fix in place: its `-foo` lexes as the file-test
operator `-f` on `oo`, no `DASH` token is emitted, and the arm under
measurement never ran. An `eprintln!` in the helper and one in the
arm showed zero hits per `bca metrics` run; the width probe that does
reach the peel is `abc/perl-bareword-keys`, and the depth probe that
prices the climb (`abc/perl-nested-signed-keys`) was written after.
Before trusting a
probe's exponent, confirm by a hit count that its shape reaches the
code path — the axis can be right and the spelling wrong (#1696 above)
or the spelling can be right for a different arm entirely.
