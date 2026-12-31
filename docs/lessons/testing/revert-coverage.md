# 33. Test-via-revert proves coverage one slot at a time

**Lesson:** When proving a parity or coverage test catches drift, visit
**every delta slot** the refactor introduced, not just one. For macros
with bracketed extras lists (`op_extras: [...]`, `operand_extras: [...]`,
`[$($variant),+]`), each list is its own slot and each list's *contents*
must be revert-proved. For multi-variant languages in one macro
invocation, each variant is its own slot. Route assertions through a
helper taking the language path and variant name as strings (via
`stringify!`) so a failure identifies *which* of the N×slots is broken,
and so future work that adds a slot fails loudly if the helper is not
extended.

A single test-via-revert proof — "I dropped one thing from one site and
the test failed" — protects that one thing at that one site. The
remaining N×slots stay ungated, and the test reads as a four-way parity
guard while being a one-way regression guard for a single token.

**JS-family `get_op_type` parity only revert-proved the operator token**
(#299, `45d907f`, `06f6a68`). The test asserted four-way parity on
`function f(a){return a?.b?.c;}` and its comment claimed "dropping a
common variant from any one language's macro invocation must fail this
test." An `audit-tests` pass perturbed every slot and found that true
only for the operator-token slot. Dropping any entry from the
per-language `operand_extras` lists — `Identifier2`, `String2`,
`NestedIdentifier`, `MemberExpression4`, TS's `PredefinedType` — left the
test passing, because the `a?.b?.c` fixture never produces those kinds.
One of the gaps it could have caught (TS classifying `String2`
differently in `is_string` versus `get_op_type`) was surfaced
independently and filed as #313.

**`impl_simple_is_string!` only revert-proved one variant per language**
(#301, `7192d56`, `5829560`). The initial test exercised one canonical
string literal per language. Test-via-revert with `Rust::StringLiteral`
proved the macro arm was reached, but Csharp (4 variants), Php (7), Ruby
(11), Perl (7), Bash (5), and Groovy (3) were each defended by a single
literal — dropping `Csharp::VerbatimStringLiteral`, `Ruby::Subshell`, or
`Php::Heredoc` left the test passing. The hardened form asserts one
variant per language via an `assert_variant_is_string` helper with
`stringify!`-derived labels, so failures name both language and variant.
