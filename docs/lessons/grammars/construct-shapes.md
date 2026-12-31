# 10. Same language construct, different AST shape — detection must be grammar-aware

**Lesson:** Before implementing a semantic check that depends on AST
*structure* rather than node kind, examine the grammar's
`node-types.json` or parse a representative snippet to confirm how the
construct is actually represented. The per-family table is in
[`grammar-dispatch.md` §4](../../development/grammar_dispatch.md).
Treat a stub returning a constant as a to-do, not a finished
implementation, and add a test that would fail if it were a no-op — an
`else if` chain must score lower than the same chain with independent
`if` blocks.

Unlike the aliased-variant problem (lesson 2), where one rule generates
several kind_ids, this is *structural divergence*: the node
relationships themselves differ between grammars.

**Java and C# `is_else_if` always returned `false`** (#115, `013bff9`).
The C++/JS-family grammars wrap `else if` in an `ElseClause`, so
`is_else_if` checks the parent. Java and C# emit `else` as a bare
keyword token preceding a nested `if_statement` — no wrapping node — and
both implementations returned `false` unconditionally. Every `else if`
received a nesting increment instead of a flat +1, so cognitive
complexity was systematically inflated: the error grew linearly with
chain length and exponentially with nesting depth, because each false
increment inflated the penalty for everything nested inside. The fix
adopted Kotlin's strategy (`previous_sibling().kind_id() == Else`), and
the post-fix audit of the 16 implementations then in the tree produced
the first strategy table. That table is now maintained in
[`grammar-dispatch.md` §4](../../development/grammar_dispatch.md) with
the command to re-derive it — the #115 version went stale within a few
language additions, which is lesson 84 in miniature.
