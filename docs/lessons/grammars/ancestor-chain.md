# 82. When several predicates need an ancestor, propagate the chain, not a flag per predicate

**Lesson:** Before propagating a flag to kill an `O(depth)` ancestor
lookup, **count the predicates that want ancestry**. One, and a flag is
right. Several, and propagate the chain, then verify node by node
against `Node::parent` that a known chain answers exactly what climbing
answers, on a fixture per grammar family that consults an ancestor.
Give the chain type an unknown variant so unconverted callers stay
correct, and pin the walker's own bookkeeping with a debug-only
assertion: a chain trusted unvalidated turns a desynchronised walker
into wrong answers, and a parity test against a *replica* walker cannot
see the real one drift. Perturb the push as well as the pop: a walk
that pops without pushing empties the chain on its first node, where an
`is_none_or` containment check passes vacuously, so the push half needs
a consumer whose answer depends on the parent (#1684, PR #1687: Tcl's
`keeps_children`). A known chain makes each *step* `O(1)`, not the
climb: a predicate that walks to the first ancestor that is not X is
still `O(depth)` wherever X nests without bound or its stop is absent,
so propagate the *answer* and add a `bench-scaling` probe of that
shape. Before deriving a chain, check whether the caller's walk carries
one: for the `find` / `count` `call` filter, which had `ancestors` in
hand, a forwarding `_with_code` spelling was cheaper, and linear, where
a new `Node::parent` climb would have been neither (#1580).

`tree_sitter` stores no parent pointer — `Node::parent` restarts at the
root and descends — so any predicate asking a node for an ancestor is
`O(depth)` per node and quadratic over a deeply nested file. The standard
fix is to propagate state downward, since the walker visits parents
first; *what* you propagate decides how far the fix generalises.

**The same root cause was fixed three times before the general form
appeared** (#1052, #1062, #1084). #1052 (`tokens`' per-leaf ancestor
walk, filed as a DoS vector) and #1062 (`cognitive`'s
`get_nesting_from_map`) each propagated a derived flag, fixing two call
sites and leaving the pattern everywhere else. The #1068 benchmark
harness then measured three more walks as quadratic,
`Checker::is_else_if`, `Node::count_specific_ancestors` and
`elixir_is_inside_quote_block`, fitting `time ~ depth^k` at 1.97, 1.95
and 2.01 against linear controls at 0.99–1.01 in the same run.

**A chain type with an "unknown" variant makes the blast radius a
choice** (#1084). `Ancestors` wraps either a known slice — where the
parent is `chain.last()` and each ancestor's own chain is the prefix
before it, so a predicate applied one level up stays as cheap as one
applied to the node — or `unknown()`, which climbs with `Node::parent`
for callers that reached a node some other way. Call sites that cannot
supply a chain stay correct at the old cost, so the 64-file change
stopped where its evidence did; the remaining climbs are enumerated
in #1088 rather than blocking the fix. The walker maintains the chain with
`truncate(depth)` on arrival and `push(node)` after the per-node
computes, correct for a LIFO pre-order because every node popped between
a parent and its child sits at a strictly greater depth.

**Cheap steps, unbounded climb** (#1525, #1533). To score a parenthesised
`requires (A<T> && B<T>)` as compile-time, every C++ `&&` token climbed
the known chain through `binary_expression` ancestors to look for a
`requires_clause`. On a left-nested `a && a && …` chain that is every
ancestor, so 8,000 terms took 4.4s in a debug build, and 0.09s once
reverted. `make pre-commit` passed, no `bench-scaling` probe was a C++
boolean chain, and a timed review run caught it. #1533 restored the
scoring as walk state, the clause's end byte recorded on entry, behind
three `*/cpp-and-chain` probes that fit 1.97 with the climb reinstated.

**A stop bounds a climb only where a stop is near** (#1767). #1084's
`count_specific_ancestors` probe read linear because its stop, the
enclosing `compound_statement`, sat one step up. A C++ namespace nest
has none above a declaration, so the climb reached the root from every
one: 12.8s for 32,000 levels in a release build, against 0.25s for a
function nest as deep. The fix folds the answers down the chain through
the walk's `FoldCache`, and it folded only the climbs it found:
cognitive's enclosing-function scan (#1864), a Python `npa` climb
(#1867) and the JS family's `const`-binding climb through destructuring
patterns (#1868) kept the shape, the last spelled as an iterator bound
to a name that no search for the first two matched. Price such a climb
where the stop is absent, and sweep for the same loop elsewhere
([Adding a probe](../../development/benchmarking.md#adding-a-probe)).
