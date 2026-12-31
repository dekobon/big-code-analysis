# 103. A chain is the queried node's own, or it is the wrong chain

**Lesson:** When a consumer holding a node's `Ancestors` asks a predicate
about that node's *children* — a body's members, a call's arguments —
hand the predicate the children's chain (`Ancestors::of_children`), not
the one it holds. `Ancestors::known`'s contract is that `chain.last()`
is the queried node's parent; a chain that is correct for the body is
off by one for every member, and a predicate reading the parent answers
for the grandparent. Build the derived chain inside the arm that has
already decided the node is a body, never before it: the derivation
allocates (an `O(depth)` copy until #1805), and placed ahead of the
kind test it runs for every node the walk visits. Where qualifying
nodes themselves sit at every depth and no consumer reads past
`parent`, hand a one-entry chain (`Ancestors::below(&[node])`) instead,
and say beside it what the first depth-reading consumer must widen. Do
not let "the predicate reads no chain today" stand in for the right
chain.

The failure is invisible by construction. A predicate that reads no
ancestry answers the same under any chain, so the wrong one passes every
oracle, every perturbation and every parity test; a gate added to the
predicate later reads the wrong parent and is wrong on exactly the
inputs the gate was added for, with no test older than the gate able to
see it. The one spelling that *does* read the chain is the one a
reviewer finds, and it has been reading the wrong parent since the
site was written. (cf. lessons 82, 101)

**The member walks in twenty files handed the row the body's chain**
(#1696). Every `npa` / `npm` walk over a class body, struct body, field
list or `@implementation` asked `member::owns(&child, code, ancestors)`
with the *body's* `ancestors`, several under a comment reading "the row
reads neither". True of every `Member` row — and already false of the
JS / TS `FuncOpener` row the same walks ask through `is_callable`, whose
`callable_when bound_arrow` / `bound_function` gates do read the chain.
The `review` skill named the contract violation; the performance audit
named the two `Ancestors::unknown()` sites in `npm/ruby.rs` as the same
shape in its climbing form. `Ancestors::of_children(body)` now builds
each member's chain once per body, with the walk's fold cache carried
(lesson 101), and `of_children_names_the_body_as_each_member_s_parent`
pins `parent(member) == body`.

**The fix built the chain before the body test and ran per node**
(#1696, review of the fix). In the four macro-generated walks the
`of_children` call sat above `match node.kind_id()`, so every node the
metric visited paid the `O(depth)` copy and a 64,000-deep expression
inside a class took 3–6 s in each of `npa` and `npm` — "one allocation
per body, never per node" was the commit message's claim and the diff's
contradiction. Moved inside the body arms, 0.04 s;
`npa/java-deep-expression` grows that depth and would have read it.

**The copy was inside the kind arm and still quadratic** (#1699,
PR #1769). `conditional_declares` built `children_chain(&conditional)`
once per preprocessor conditional — per qualifying node, as above —
and a documented conditional at every struct-nesting level copied a
prefix of growing length each time: 1.85 and 1.47 against the base's
0.97 at depth 16k in two reviewers' measurements. The existing
nest-axis probe (`loc/c-nested-conditional-docs`) grows one nest, whose
copied prefix stays shallow, and read linear throughout. `chain_below`
hands each child `[conditional]`; `loc/c-conditional-per-struct-depth`
prices the independent-at-depth axis. At the default depths the copy
read 1.50 — *on* the `<=` bound, not past it, so the probe as first
shipped would not have gone red — and at the next doubling 1.81 against
0.94 fixed, which is where its sizes now sit (`docs/development/testing.md`,
"Validate a scaling probe by removing what it prices"): a probe is
validated at the sizes it ships with. It nests structs because nested
C++ namespaces are quadratic under `loc` on `main` (#1767, found by
that validation).
Ruby's `ruby_documented_core` reproduced both halves in the same PR —
an `of_children` ahead of the wrapper test, then a `descend` into the
core itself, so `parent(core)` was the core. Its chain must end in the
*wrapper*, so `[node]` is not available there; it derives a chain only
on a wrapper hit, and `core_is_asked_with_its_own_chain` pins
`parent(core)` to the tree's and no derivation for an unwrapped core.
