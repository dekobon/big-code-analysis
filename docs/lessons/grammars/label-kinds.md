# 61. The label-child node kind is grammar-specific

**Lesson:** Before reusing a sibling's child-kind-gated predicate in
another language, dump the AST for the construct in the *target* grammar
and confirm the gating kind appears there — the semantic role transfers,
the node kind does not. The per-family table is in
[`grammar-dispatch.md` §4](../../development/grammar_dispatch.md). Add
a fixture exercising the gated branch (a labeled jump, not a plain one)
and test-via-revert that branch alone; a suite of only unlabeled inputs
proves nothing.

A copied gate compiles, runs, and matches nothing, because the kind it
names never appears under that grammar's construct. No compiler signal,
no clippy warning, and no test failure unless a fixture exercises the
exact gated shape.

**The SonarSource jump-statement fix needed a different label kind per
grammar family** (#435, `e81b3f31`). Adding labeled-`break`/`continue`
gating to the shared `js_cognitive!` macro required
`is_child(StatementIdentifier)`: JS-family labels surface as
`statement_identifier`, not the `Identifier` Java and Groovy use, nor
Go's `LabelName` or Perl's `Label`. Copying Java's gate would have
silently scored every `outer: for (…) { break outer; }` at +0. The fix
was verified to resolve `StatementIdentifier` for all four enums the
macro instantiates before relying on it.
