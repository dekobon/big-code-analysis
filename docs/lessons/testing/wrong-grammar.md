# 75. A metric assertion that passes under the wrong grammar verifies nothing

**Lesson:** When a test's claim is "grammar X parses construct Y" — not
"the metric value is N" — assert the property that actually
distinguishes the grammars. For a clean-parse claim that is
`!root.has_error()`, not a downstream count. Sanity-check the
discriminating power by running the assertion against the grammar the
test means to exclude: if it still passes, the test verifies the wrong
thing.

tree-sitter error recovery is the trap: a grammar that ERROR-cascades
still builds a partial tree, and that tree often retains enough
structure — the function node, the `return`s — for count-based metrics to
match the clean parse exactly.

**`c_keyword_identifiers_parse_and_returns_count` passed under the C++
grammar it was meant to exclude** (#721, `7c502af1`). The test's whole
purpose is the motivation for `LANG::C`: C code using C++ keywords
(`new`, `class`, `delete`) as identifiers parses cleanly under
`tree-sitter-c` where the C++ grammar ERROR-cascades. But it asserted
only `functions_sum() == 1` and `nexits_sum() == 2`, and a probe showed
`CppParser` yields the *same* values on that input despite the cascade —
it recovers a function and two `return`s anyway. The test would have
passed even if `.c` had stayed routed to the C++ grammar.

Complementary to lesson 33: there each assertion slot is proved
exercised; here the slot *is* exercised but the assertion does not depend
on the behaviour under test.
