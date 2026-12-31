# 106. An equivalent rewrite is bit-exact only when it preserves the original's rounding

**Lesson:** When a rewrite must reproduce a float computation
bit-for-bit — the contract behind a stamped version, a cache key, a
"no behaviour change" claim — preserve the original's *rounded
intermediates and comparison semantics*, not just its algebra. `o < v +
T` and `o − v < T` are the same inequality over the reals and round at
different points as doubles; one is what the old code computed and the
other is a different function at the boundary. Derive the new structure
(a sort, a binary search, a cursor) from the old predicates'
monotonicity, keep each predicate's rounding where it was unless you
have proved an alternative equivalent, and verify against a frozen copy
of the old code as the oracle — not against the rewrite's own tests,
and not by inspection, which is what accepted the wrong form here. A
differential sweep is evidence, not a proof: the argument for *every*
input is the monotonicity, and the sweep is what checks it was applied.

The rearranged form reads as *more* obviously correct because it names
the band's edges, and ordinary fixtures can miss the disagreement: the
two forms part where a value sits within an ulp of a rounded boundary,
which round numbers at small magnitudes rarely reach. A review that
reasons "same inequality" passes it. The gap shows only when a fixture
is constructed on the boundary or a fuzz draws enough bit patterns to
land there.

**The issue's own plan was not bit-exact** (#1267). The resolution plan
for `apply_percentile`'s O(n log n) rewrite proposed counting the tie
band as `partition_point(o < v + T) − partition_point(o < v − T)` and
called it "bit-exact identical for every input"; the plan and the
author's first draft both accepted it. Against the pre-fix scan's
`|o − v| < T`, that form rounds `v ± T` where the scan rounded `o − v`,
and closes the band's left edge where the scan's was open. An
independent reviewer's 200 000-vector fuzz against the frozen scan put
it at 72 912 mismatches; the shipped kernel — the scan's `less`
predicate verbatim and its tie predicate decomposed into `o − v <= −T`
and `o − v < T`, each binary-searched over the same sorted copy — at
zero, and `[0, 1e-9]` / `[0.5, 0.5 + 1e-9]` are the two-element
fixtures that separate them. Later review passes found two smaller
instances of the pattern: a test asserted the sign of `1.0 − NaN`,
which Rust leaves unspecified, and a "NaN entropies" fixture never
carried a NaN to the kernel because the extractor's `.max(0.0)` had
scrubbed it first (cf. lesson 7).
