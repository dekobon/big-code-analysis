# 52. Pre-order traversal evaluates parents before children

**Lesson:** Any pre-order AST metric treats the parent's combinator as a
**completed value** before any child is visited. Arms keyed on a child
node that try to influence the parent's already-computed result — "the
`!` resets the sequence", "the modifier downgrades the score" — run too
late to do what their comment says. The reverse direction works: state
established on the ancestor that pre-order reaches first, read by every
descendant. Never write back from a later sibling to an earlier one. A
sentinel cleared by a later token is only as reliable as its clear
event: when you replace one, enumerate every arm that *sets* it and
every path that skips the clear — the reported trigger is usually the
most visible member of a family — and perturb the *new* predicate, since
a preservation pin cannot fail against the old code.

When proposing such an arm, **write the failing test first** (assert
`cognitive("!a && !b && !c") > cognitive("a && b && c")`). If it passes
against the current implementation, the arm was already dead. If it
fails, the fix belongs at the token level — dispatch on the `AMPAMP` /
`PIPEPIPE` token, visited *after* its `UnaryExpression` siblings — not at
the expression level. A reset can also be dead because its *trigger*
never occurs; there, classify from a structural parent node instead of
threading state through a terminator the grammar may never emit. Do not
leave the dead arm in place as documentation of intent: it misleads
every subsequent maintainer about what the algorithm does.

**`BoolSequence::not_operator()` was dead at 15 call sites across 18
language impls** (#392, `0b30837`). The documented intent was "NOT resets
the sequence so the next boolean always scores +1." In pre-order the
`BinaryExpression` parent of `!a && !b && !c` is visited first —
`eval_based_on_prev` runs against the empty prior sequence and the `&&`
scores its +1 — and only then does the walker reach the `UnaryExpression`
children where the reset fires. By then the `&&` is counted, and the
reset can only affect future `BinaryExpression` nodes that
`eval_based_on_prev`'s span check already prevents from continuing.
Empirically `!a && !b && !c`, `*a && *b && *c`, and `a && b && c` all
scored identically. The arms were removed wholesale; the only behaviour
change was that `a && !(b && c)` now collapses into one sequence — the
one case where the reset genuinely fired first — matching SonarSource's
intent.

**A sibling write-back the element node never saw** (#421, `620c5aa8`,
refining #417 `0f499b41`). Comprehension `for` / `if` clauses are
*siblings* under the comprehension node, so a `for_in_clause`'s nesting
increment was written back onto the shared `nesting_map` slot for later
siblings. But a comprehension nested in another's *element* position
(`[[y for y in x if y] for x in xs if x]`) is visited before the outer
clause writes back, so it under-counted (6 against 10 for the equivalent
explicit loops). #417 shipped this as a documented limitation; the
follow-up deleted the write-back and derives depth on the comprehension
node itself — visited first, so every descendant inherits it regardless
of sibling order.

**A reset keyed on a delimiter the grammar never emits is dead the same
way** (#455, `f633300f`). Kotlin's ABC assignment counter pushed a
`Const` sentinel on a `val` declaration and cleared the stack only on an
explicit `SEMI` — but tree-sitter-kotlin emits *no* `SEMI`, even for an
explicit semicolon. The sentinel leaked past the declaration and
suppressed every later standalone `=`, so `val x = …; a = 1; b = 2`
reported zero assignments; the comment calling the implicit-terminator
case "benign" actively misled, and a permissive `Var` left by `var`
declarations masked it in the existing tests. The fix classifies the `=`
structurally from its parent (`property_declaration` /
`class_parameter`), so no sentinel can leak.

**The same stack leaked two more ways** (#1277). ASI makes JavaScript's
`SEMI` optional, so `const a = 1` without one suppressed every later
`=`, and TypeScript's `x as const` promoted a live `let` slot even in
semicolon-terminated code. The stack was kept for Java, Groovy and C# on
the belief that their grammars require the `;` (Groovy's does not) and
leaked anyway, arriving too late: live from `final` to the next `;`, it
scored `final Runnable r = () -> { x = 1; };` as zero. All seven
languages now classify the `=` from its parent chain.
