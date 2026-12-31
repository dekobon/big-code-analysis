# 85. Coverage measures execution, not discrimination

**Lesson:** Never accept a coverage percentage as evidence a line is
tested — it is evidence the line is *reached*. The full procedure, and
the covered-count-not-percentage rule, are in
[`testing.md`](../../development/testing.md). The general shape is that
**any scalar summary of a set** — coverage percent, test count, file
count, snapshot count — can hold steady or improve while the set
underneath it changes; compare the sets themselves whenever the
comparison is the point.

**A 100%-covered argument that no test ever varied** (#1105, PR #1128).
`CommaIndex::splits` (`src/cfg_predicate.rs`) looks up each region's
splitting commas with
`partition_point(|entry| *entry < (depth, region.start))`. Replace that
`region.start` bound with `0` and the function panics on ordinary input
such as `any(all(unix, test), all(windows, foo))`, slicing with an
inverted range — yet before this PR added rows covering that shape, the
perturbation failed **no test at all**: 3,969 tests, every one still
green with the bound wrong. `splits` measured at 11 of 11 regions
covered, entered 150,200 times in a single run. llvm-cov was not
malfunctioning; it was answering the question it is asked. No test had
two sibling `all(...)` regions at the same depth where the *earlier* one
held a comma, so the bound was never the difference between right and
wrong.

**The file-level percentage was not measuring one copy of the code**
(PR #1128). `cfg_predicate.rs` read 73.26% region coverage — apparently poor,
and flatly inconsistent with the 100% on the function under review. Both
numbers were right: the coverage data holds **five** instantiations of
`big-code-analysis`, one per workspace crate that links it, and only one
ever executes — 25 function entries with a non-zero count against 44 at
exactly zero, inflating every denominator. The same artifact made
`spaces.rs` appear to lose coverage while its *covered* count stayed
byte-identical, and dragged the workspace figure from 86.01% to 85.99%
in a change that covered 97 more regions than it started with.

**A test *count* standing in for the test set** (#1120, PR #1128).
Switching `make test` to `cargo-nextest` had to preserve coverage, and
two listings of the *same tree* gave 4,741 and 4,731 — which reads as ten
tests dropped until you notice one listing includes `#[ignore]`d entries
and the other omits them. Diffing the executed-test set, generated the
same way on both sides, showed zero removed.

**The same shape in a different subsystem** (#1054, PR #1092). The dump
walk's `prefix.truncate` calls each restore one nesting level's rail
after a subtree renders. `cyclomatic.modified` is the only nested metric
object, so `dump_object`'s per-field truncate is the only thing keeping
the fields *following* a nested object on the right rail; removing it
mis-indents `cyclomatic`'s trailing `sum` / `value` in every dump — a
visible output defect, with all 2,869 lib tests still passing. Found by
perturbing each of the six `truncate` lines in turn rather than by
consulting a report.

**The metric a test is *named* for is the one it pins** (#1135, #1137).
Every `Loc` implementation ends its match with a catch-all inserting the
row into PLOC, so a token the author never considered silently becomes a
line of code. Tcl and iRules routed their row terminator through it and
Perl routed the `#` inside its `comments` node through it: a realistic
fourteen-row Tcl file reported `ploc 13` against a true `7`. The guards
that should have caught this are the `*_cloc` tests — and several,
`irules_cloc` among them, assert `cloc` and `blank` and leave `ploc`
unasserted. The catch-all's own metric was precisely the one no test
named, while `src/metrics/loc/tcl.rs` measured 95% line coverage carrying
the bug. The repair is a sweep
(`a_comment_row_is_never_counted_as_code`) asserting *all four* LOC
sub-metrics for every language and comment spelling; it found the Perl
case immediately after being written for the Tcl one. #1696's
`python_self_attribute_under_a_non_pattern_node_is_not_bound` was the
same shape one level down: named for the `Member` row's wrapper-kind
check, on a fixture whose walk stops at the outer attribute and never
reaches it; the pin moved to the row, asked with the inner node's chain.
