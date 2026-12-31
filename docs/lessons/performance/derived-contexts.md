# 101. A cache lent through a context value is dropped by every derivation of that value that does not forward it

**Lesson:** When a walk lends a memo through a context value it hands
down (`Ancestors` carrying a `FoldCache`), audit every place that
*derives* a new instance of that value — an iterator over ancestors,
a `children_chain`, a `..self` struct update, a fold's step closure —
and make each one forward the cache or say why it must not. Forward
only the caches whose key survives the derivation: one keyed by node
id does, one keyed by the walk's position does not. A derivation that
rebuilds the value with the cache field `None` is type-correct,
answers identically, and silently restores the cost the cache exists
to remove, on exactly the call paths that reach the predicate through
the derived value rather than the original. Then pin each seam with a
counter on the memoised work (not on the answer, which is the same
either way) and, for a seam that reaches the predicate through a
derivation, perturb the derivation as well as the walk.

The failure hides in the way the forwarding-default trap in
`docs/development/grammar_dispatch.md` section 7 does: the predicate reads
as memoised at its definition, the walk reads as lending at its
construction, and the drop sits in a third place neither reader opens.
Until a counter test exists on the seam that reaches the predicate
through the derivation, every walk-level perturbation reads as covered,
so write one per seam before the sweep and confirm it passes clean.

**Tcl's argument-list scan stayed quadratic under `bca metrics`
after it was memoised** (#1686, found in plan review). The fix stored
`argument_slots_are_readable`'s answer in the `FoldCache` the metric
walk already lent. The metric walk reaches that predicate through
`braced_word_op_type`, which asks about a brace's *parent* via
`ancestors.iter(node).next()`, and `AncestorIter::Chain` rebuilt each
yielded `Ancestors` with `folds: None` — a deliberate choice copied
from `fold_down`'s step closure, where the cache's `RefCell` is
already borrowed, into an iterator that holds no borrow at all. Every
other seam (dump, `find`/`count`) hands the predicate the original
chain and would have memoised; the headline one would not. The
iterator now forwards the cache, `an_iterated_ancestor_keeps_the_walk_s_memo`
pins it, and the benchmark table records that dropping it moves only
the `halstead/` and `ops/` probes to 2.03–2.05 while the dump and
count rows stay at 1.0. The same review found a second:
`children_chain`'s one caller rebuilt its chain with `Ancestors::known`,
so Doxygen's `conditional_declares` memo (#1613) never reached a
conditional under an `ERROR`; `Ancestors::below` now re-roots the chain
with the fold cache carried.

**And the fix's first draft carried one cache too many.** `below`
forwarded the `SiblingCache` as well, which is keyed by depth over the
nodes the walk has *pushed* — and the node a derived chain descends
into is one it has not. Doxygen never asks that cache, but Java's
`is_doc_target` seeks a sibling after a `package`, and on a wide
`ERROR` holding one the lookup tripped `Ancestors::lookup`'s
walk-must-record `debug_assert!`: a debug-build panic on malformed
Java where `Ancestors::known` had seeked quietly, caught by the review
of the review. So "forward the cache" is not "forward every cache": a
memo keyed by node id survives any derivation, and one keyed by
*walk position* is valid only on the chain the walk built.

**The inverse hole: a public representation is a constructor**
(#1737). Keying the word slot on the walk's visited node needed one
place to record the visit, so `with_folds` became test-only and
`for_walk` the sole lender. `AncestorIter` was a `pub enum` whose
`Chain` variant carried `Option<&FoldCache>`; a non-test caller could
build one, call `next()`, and hold a chain lending the cache with no
visit recorded — proved by compiling exactly that against the non-test
crate. Making the constructor private did not make the invariant hold
while the type's shape could be spelled from outside. It is a struct
over a private enum now, and the same probe fails with E0599. When a
cache may only be attached one way, audit every `pub` field, variant
and tuple that can name it, not only the functions.

**The walks' `SiblingCache` had no counter** (#1584): dropping
`.with_siblings` passed both crates' library suites until PR #1782
added `sibling_cache_reads`.
