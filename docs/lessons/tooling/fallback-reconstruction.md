# 114. A fallback that rebuilds what you withheld answers as if you had not

**Lesson:** Before testing that a predicate does not depend on some
input by handing it none, read what the API does when that input is
missing. Where absence triggers reconstruction — a chain climbed from
`Node::parent`, a position re-sought, a name re-looked-up — the
predicate answers exactly through the slower path, and the test proves
the fallback works, not that the predicate is independent of it. Hand
it a value that is *wrong* and that the fallback cannot repair: an
empty chain that says "this node is the root", a parent of the wrong
kind, the wrong bytes. Then perturb the predicate to read the input and
confirm the test fails. A wrong-value probe still cannot see a read
whose answer happens to agree; that is a cost question for a read
counter, and the test should say so. (cf. lessons 94, 103)

**`Ancestors::unknown()` is not "no chain"; its structural queries
climb the tree and answer exactly** (#1700). ABC's slot peel
(`rows_own!`, `src/metrics/abc.rs`) asks five rows — `Comparison`,
`ShortCircuit`, `Ternary`, `NullSafe` and Kotlin's `Branch` — with
`Ancestors::unknown()`, on the stated premise that no owner gate of
those rows reads its ancestry. The derived test measured that premise
as `owns_kind(…, unknown()) == owns_kind(…, walk chain)` on every owner
candidate of the corpus and passed — and passed again under the
audit's deliberate previous-sibling gate on Kotlin's `Branch`, because
`unknown()`'s `parent` and `previous_sibling` delegate to the tree's
own lookups and return the same answer the chain would. The probe is
`Ancestors::known(&[])` now, the chain that says the node is the root:
a gate reading its parent disagrees with the walk under it, and the
perturbation fails. The test's doc names what it still cannot see.

**The read counter the entry asks for, and the call site it missed**
(#1793). The `no_chain` backstop compares every unchained row's
`owns_kind` under the walk's chain and under `Ancestors::known(&[])`,
and its first draft reported a `no_chain` gate perturbed to read
`node.parent().is_some()` as UNCAUGHT — true under every chain, so the
comparison could not move. `Node::parent` now records
`node_resolved_parent_lookups`, the counter `previous_sibling` already
had, and the test asserts it did not move while the rows were asked,
so a climb is reported whatever it answers. The checkpoint review then
found the counters bracketed `owns_kind` but not the `opens_space` fold
that follows it, and an `opens_by … no_chain` fn is reached only by the
latter: a climb added to Kotlin's `class_or_interface` escaped both
halves until the fold was bracketed too. A counter sees what runs
between its two reads; list every call site the dropped input could
reach before placing them.
