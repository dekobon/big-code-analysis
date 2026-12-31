# 89. A positive enumeration and a negative filter differ on what neither names

**Lesson:** Replacing a bespoke `matches!(A | B)` with a shared `!is_x
&& !is_y` predicate does not just move the rule — it changes the set.
The two agree on every kind either one names and disagree on everything
else, so the inputs that move are exactly the ones no one enumerated and
no test covers. Before consolidating, enumerate the node kinds the
container can actually hold, and decide the leftovers deliberately:
adopting the shared answer is usually right, but it is a decision, not a
refactor. The same choice exists when you author the filter: gating a
token that serves several grammatical roles *positively* — require the
one parent that means what you are counting — is closed and fails safe,
while denying the roles you thought of is open and admits the ones you
did not. When a token's roles force opposite polarities in sibling
languages, pin each direction with a test whose only job is to fail if a
later "make these consistent" pass flips it. (cf. lessons 59, 65.)

The direction of the change is what hides it. A positive filter is
closed — a grammar that starts emitting a new kind silently scores zero,
which is lesson 19. A negative filter is open, so the same grammar
change silently scores *one*, and neither shows up as a diff in the
snapshot suite unless a fixture happens to hold the construct. Both
forms read as "the obvious thing" at the call site.

**The Objective-C block arm inherited three exclusions and two
inclusions** (#1218, PR #1221). The `Objc::BlockLiteral` `nargs` arm
counted `matches!(ParameterDeclaration | VariadicParameter)`, bypassing
the shared `count_args` and so `Checker::is_empty_param_marker`:
`^(void){ … }` reported one parameter where zero belongs. Routing it
through `count_args` fixed that, put the comment and punctuation rules
on the shared footing — those had *happened* to be right, for a reason
no test asserted — and changed two shapes nobody had considered: on
invalid source `^(int a,,)` went 1 → 2 and `^({ int x; })` went 0 → 1.
Both were kept, because the function channel already reported the same
through the same helper; the block arm had been the one caller answering
differently. Recording that in the arm's comment is what stops the next
reader filing it as a regression. The same open filter counted C#'s
`params int[] xs` as 3 — the hidden `_parameter_array` lands its pieces
beside the `parameter` nodes — from the day C# joined it until a
positive `parameter | params` count pinned the rule hidden (#1828,
lesson 34).

**One token, several grammatical roles — a denylist admits the role
nobody listed** (#1274, #1280, #1297, #1383). A bare `<` is a
comparison, and in Java and Groovy also delimits generic type arguments
and type *parameters*. The gate denied `type_arguments` only, so every
generic *declaration* scored two phantom ABC conditions, and Groovy's
third form, `method_type_parameters`, would have needed naming
separately. Both were rewritten to require a `binary_expression` parent,
and Ruby then arrived with two roles nobody would have enumerated — a
superclass clause and an operator-method name — that the positive gate
covered unasked. C#, Kotlin and TypeScript carried the denylist
until #1297, each by then admitting a role nobody listed; JavaScript, Lua and
Perl had no gate at all. The caveat on the polarity: C# at first kept a
*second* allowlist entry for `x is > 0`, a comparison outside
`binary_expression` that a one-entry allowlist would have dropped
silently — the closed form's failure, which no snapshot shows. #1383
removed it on measurement, because the owning slot already scores the
decision. Neither polarity is free; the allowlist's set is the smaller
one to enumerate and its miss reads as a zero rather than a phantom.

**The same token needed opposite polarities eight lines apart** (#1275).
A `?` is the ternary operator and, in C#, also nullable-type syntax and
a constraint; in TypeScript it marks optional parameters, properties,
tuple elements and conditional types. TS/TSX got the positive gate — one
`ternary_expression` parent against eleven type-syntax producers. C#
could not: safe navigation `a?.b` emits the *same bare `?`* under
`conditional_access_expression`, and counting it is deliberate, so an
allowlist on `conditional_expression` would have silently stopped
counting it. C# denies `nullable_type` and `type_parameter_constraint`
instead — the second found only by enumerating `grammar.json`. One test
exists to fail under both an allowlist flip and an over-suppression;
nothing else in the suite noticed either.
