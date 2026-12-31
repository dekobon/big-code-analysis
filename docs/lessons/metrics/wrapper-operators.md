# 58. A wrapper-node + keyword leaf is one operator, not two

**Lesson:** Classify exactly **one** kind per operator and verify with
`bca ops` that the occurrence count matches the source. For a compound
operator wrapping reusable leaves, classify the compound and
parent-guard the leaves to `Unknown` under that compound only — a
blanket suppression drops every legitimate standalone use. See
[`grammar-dispatch.md` §5](../../development/grammar_dispatch.md).

This is the mirror image of lesson 50: there two independent paths
summing one field *masked* a zero; here one arm listing two aliases of
the same token *inflates* the count. Both are invisible until you assert
the exact operator stream.

**Python Halstead double-counted `await` and split `not in` / `is not`**
(#413, `4adf1a24`). The operator arm listed `Await | Await2` — the
expression node *and* its keyword token — so three `await`s scored
`n1=4, N1=8` instead of `n1=3, N1=5`, while `yield` was already correct
(only `Yield`, not `Yield2`), making `await` inconsistent with its own
sibling. The same arm dropped `lambda`, `match`, `case`, and `nonlocal`
entirely. The fix lists one kind per operator and classifies the
compound `Notin` / `Isnot` while a guarded arm returns `Unknown` for
`Not | In | Is` **only when their parent is the compound** — so
standalone `not x`, `a in b`, and `for x in y` keep counting.

**The same double-count hit Ruby closures, in a different metric** (#465,
`7e4328a0`). tree-sitter-ruby parses a stabby lambda `->(z) { … }` as a
`Lambda` node *containing* its body `Block`/`DoBlock`, and
`RubyCode::is_closure` matched all three, so one lambda scored
`nom.closures = 2`. The keyword forms `lambda { }` / `proc { }` were
already correct, so only the stabby form was asymmetric. Same
parent-guard fix. The trap generalises past Halstead: any predicate
listing both a container and a kind it can contain double-counts.
