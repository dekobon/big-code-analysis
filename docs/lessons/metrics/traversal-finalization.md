# 24. A cross-cutting traversal feature must reach finalize and span-derived metrics

**Lesson:** "Skip / gate / prune metric X" must reach **every** place X
is read, aggregated, or derived — not just the per-node `compute` call.
Audit each metric against the new feature by how it is *produced*:
node-accumulated metrics honour a walk-level `continue`, but span
subtractions and `finalize` roll-ups never see it, and anything derived
from a stale field inherits the error. Either route every metric through
the node-accumulated path, or give each non-accumulated metric an
explicit hook the feature calls.

Then test it. Audit the **default** of every `Stats` type first: any
non-zero default (Cyclomatic's `1.0` McCabe baseline is the canonical
one) propagates through finalize and looks indistinguishable from a real
computation. Write at least one test asserting `== 0.0` on an
*unselected* metric whose default is non-zero; a `> 0` anchor on the
selected metric is necessary but not sufficient.

**`MetricsOptions::with_only` gated compute but ran finalize for every
metric** (#257, `1169231`, `d758f89`, `d5f9ff2`). The first cut of
`with_only(&[Metric::Loc])` correctly gated each `T::X::compute` call
but left `compute_minmax` / `compute_sum` / `compute_averages` /
`compute_halstead_mi_and_wmc` unconditional, so `cyclomatic_sum`
reported the McCabe baseline (`1.0` × function count) with Cyclomatic
deselected. `loc_only_skips_other_metrics` caught it only because it
asserted strict `== 0.0`. The fix threaded `selected: MetricSet` through
every finalize helper. `mi_auto_pulls_dependencies` was strengthened for
the same reason — asserting only `mi.is_finite()` would have passed
against the `inputs_are_empty` short-circuit returning `0.0`.

**`exclude_tests` pruning left unit-level `loc.sloc` at the full-file
extent** (#722, `1f52b742`; formerly lesson 76). `Checker::should_skip_subtree`
— a `continue` in the walk loop — correctly dropped `ploc`/`cloc`/`lloc`
and the node-counted metrics for a pruned `#[cfg(test)]` subtree. But
`sloc` for the file space is a pure span subtraction over the root node,
so skipping children never moved it: a file reported `sloc 11757` beside
`ploc 2451`, `blank` inflated by the elided rows, and `mi.*`'s
`16.2·ln(SLOC)` term never benefited. The fix records each pruned
subtree's row span on its enclosing space and subtracts it in `sloc()` —
and had to move the `finalize` call *ahead* of the prune `continue`, so
`state_stack.last_mut()` is the pruned node's true enclosing space
rather than a sibling's still-open one.
