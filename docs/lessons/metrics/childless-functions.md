# 65. Removing a node kind from `is_func` / `is_func_space` zeroes its childless variant

**Lesson:** Before removing a node kind from a function/space dispatch
set to fix an over-count, enumerate the construct's variants and find
the one with **no qualifying children** — it is relying on the
membership you are about to delete. Gate the arm on child-presence
rather than removing it, and keep the callable test, the space test and
the space kind (`is_func_with_code`, `is_func_space_with_code` and
`get_space_kind_with_code` since #1863; `is_func`, `is_func_space` and
`get_space_kind` when this was written) gated by the *same* predicate
so the space tree stays self-consistent. The same holds for any classification arm, not only the
space dispatch: a kind that fills several grammatical roles must be
fixtured in each role before an arm naming it is deleted — the reported
fixtures show one role.

This is the inverse of lesson 19 (a *missing* arm scores a valid
construct as zero): here the arm exists and the fix is to narrow it —
and narrowing too far re-creates that zero for the childless sub-case.

**The C# expression-bodied indexer would have dropped to zero** (#464,
`8db1a3e8`). `Csharp::IndexerDeclaration` sat in both `is_func` and
`is_func_space` while `AccessorDeclaration` was in `is_func`, so a bodied
indexer counted as three functions and folded an extra entry into wmc. A
blanket removal would have fixed that — but the expression-bodied form
(`this[i] => …;`) has no `AccessorDeclaration` child and would have
counted zero. The fix gates on `!csharp_indexer_has_accessors(node)`,
opening a space only when there are no accessors to defer to, mirroring
npm's `.max(1)` reference.

**The C# expression-bodied property had the same latent zero** (#472,
`c381c117`). `PropertyDeclaration` sat in none of the three sets, so a
bodied property correctly deferred to its accessor spaces — but
`int W => _w;` opened no space at all and counted 0 while npm reported 1.
The fix generalised the predicate to `csharp_member_has_accessors` and
gated both member kinds on it at all three sites.

**A Tcl braced word is a script body and the value slot of every other
command** (#1354, #1317). Every fixture in the issue showed
`braced_word` as a `proc` / `if` / `when` body, billed as one operand
spanning the whole block beside the commands already counted, so
deleting it from the operand arm looked safe. It is also the value slot
of every command the grammar does not special-case, and `lappend l {}` —
an empty list whose brace pair is its only carrier — dropped to zero
operands where `lappend l ""` scores one. The arm is gated on holding a
non-comment named child; `node-types.json` names both roles.
