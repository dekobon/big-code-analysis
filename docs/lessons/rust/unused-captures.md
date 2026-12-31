# 49. Unused `macro_rules!` captures are documentation lies

**Lesson:** Audit every `macro_rules!` capture against the expansion body
during review. A capture the body never expands is a documentation lie —
the call-site syntax says the value matters when it does not, and the
drift is invisible to every standard gate. Two acceptable fixes: drop the
capture, so the syntax matches the semantics; or wire it through the
body, so the syntax becomes load-bearing and disagreement is a compile
error. Pick the easier one. When the macro is hand-rolled because
variants need bespoke per-arm logic, drop the capture and lean on
[`formatting.md`](../../development/formatting.md) to preserve
the per-call narrative at the call site.

Decorative is not neutral: a call site reading `(Cpp, tree_sitter_cpp)`
*looks* declarative — as if the macro dispatches to that crate — when the
hand-rolled body picks a different one entirely.

**`enums::mk_get_language!` captured `$name` but hardcoded every match
arm** (#344, `0b417f2`). The `mk_langs!` driver listed
`(Cpp, tree_sitter_cpp)`, but `mk_get_language!` expanded to a 21-arm
hand-written match where `Lang::Cpp => tree_sitter_mozcpp::LANGUAGE`.
Verified via `cargo tree`: `tree-sitter-cpp` was pulled in only as a
transitive of `bca-tree-sitter-mozcpp`, never directly. The fix dropped
the second tuple element, collapsed the call site to a bare `Cpp`, and
gave every non-obvious mapping a per-line `// -> <crate>` comment.
