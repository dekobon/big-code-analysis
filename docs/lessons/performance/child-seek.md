# 96. A tree-sitter child seek is O(log n) only through a grammar repetition

**Lesson:** Answer "which sibling sits next to this child" from the walk
that pushed the children, never from a tree-sitter seek on the parent.
`goto_first_child_for_byte`, `Node::child(i)`, `next_sibling` and
`goto_previous_sibling` are O(log n) only when the parent's children are
stored as a grammar `repeat()`'s balanced hidden subtree. Over a flat
child array each is O(index), and a per-child sibling question is
quadratic. Whether an `ERROR` is flat is a property of how recovery
assembled it, not of its kind or position: name the shape you measured
and the property, not a category that correlates with it. Record a
wide node's children when the walk pushes them, lend the record through
the ancestor chain, and gate the shape with a `bench-scaling` probe whose
body really flattens: plain repetition folds into nested
`binary_expression`s and keeps its repeat structure, so a probe needs a
stray `{` or `$d` per unit before it measures the flat case, or a run
of comments ahead of the repetition, which is flat in code that parses.

The cost is invisible on the inputs anyone tests. A list's elements
keep the repetition's hidden levels in valid code and in an unclosed
list alike, so a seek that is documented O(log n) is O(log n) there,
and a timing probe written from the same shapes fits linear. Only a
flat run of children exposes the scan. An `ERROR` holding its children
as one flat array is one, and real files produce it: a Perl debugger
script whose tail fails to parse has 30,798 direct children under its
root. Whatever sits ahead of a repetition is another, in valid code
(#1868).

**Perl ABC and Halstead were quadratic under a flat `ERROR`** (#1584,
found while writing #1575's probes). `children_after` /
`children_before` from #1545 and #1558 carried an O(log n) claim that
held for the unclosed-list probe written beside them, because that list
kept its repeat structure. With a `{` per body the root became a flat
`ERROR` and the bareword-key and misparse lookups ran 4.07× per
doubling, 8.99 s at 32,000 keys. Halstead and `ops` hit the same scan
through the dash-key and `not`-key helpers, and
`Ancestors::previous_sibling` made Kotlin Halstead quadratic on a
*valid* string of 8,000 `$a` interpolations (11.47 s). The fix records
each node with more than `WIDE_PARENT` children into a per-depth
`SiblingCache` as the metric, `ops` and `find`/`count` walks push them,
and every lookup falls back to the old seek on a miss; five probes trip
at 1.7–2.1 with the cache ignored and fit 0.9–1.1 with it.

**"Which `ERROR` is flat" was documented wrong three times in one PR**
(#1684, PR #1687). The AST export's indexed walk was quadratic on the
Perl shape above, and the cost note went through "every recovery
`ERROR`" — the wording this entry carried until then — then "the root
`ERROR` of a file that ends mid-parse", then "an `ERROR` at the root".
Each read as a tightening of the last, each was checked, and each check
built the one counter-example the current wording asserted against: a
mid-file `ERROR` balanced under hidden `_ERROR` repeats; a Perl file
that does not end mid-parse yet gets a flat root beside a Rust file that
does and gets a nested, balanced one; a root `ERROR` whose skipped run
stayed balanced beneath it beside a nested `ERROR` holding its popped
tokens flat (cf. lesson 84).

**Comments ahead of a list's first element are a flat run in code that
parses** (#1868). A comment between a list's `(` and its first operand
is the list's own child, outside the operands' `repeat()`, so a seek or
a scan from the list's first child steps over each one. Perl ABC's
pattern-role check read two siblings of every pattern that way, and a
list of 16,000 comments and then 16,000 patterns took 6.5 s against
0.05 s for `loc`. `abc/perl-pattern-list`, the probe written for that
check, holds no comment and read linear throughout. Both reads now go
through the walk's record. Four more scans of the same shape, each from
a parent's first child and once per child, are measured in #1888.
