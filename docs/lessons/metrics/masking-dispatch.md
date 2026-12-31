# 50. Independent dispatch paths counting the same event mask each other's bugs

**Lesson:** When a metric has multiple independent paths summing into the
same field, write at least one regression test whose input **only** the
path under test can classify — a bare identifier for a walker arm that
handles `!`/paren wrappers, an empty container for an arm that descends
into children, a single-arm `switch` for a container-vs-arm counter. Then
test-via-revert each new arm independently and confirm it fails when
that *one* arm is dropped. When auditing an existing metric, identify
every independent path contributing to the field and ensure each has an
input no other path covers. The same audit is owed *prospectively* when
a change removes one of the paths: replacing an ad-hoc accumulator with
one that delegates makes the result depend on every construct the
delegate can now decline being owned somewhere else, and where it is
not, the score falls to zero — indistinguishable from a construct that
legitimately scores nothing.

Both paths add into the same `Stats` field, so any fixture covered by
*either* reads the right total and passes. The dead path is invisible
from the result alone: the arm is present, the input reaches it, and
the test still passes because a parallel path summed the same count
(cf. lessons 7 and 19).

**C# `csharp_walk_for_conditions` was dead code for every existing test**
(#370, `6384590`). The `IfStatement` / `WhileStatement` / `DoStatement`
arms targeted `csharp_inspect_child(node, 1, …)` and `(node, 3, …)`,
which in tree-sitter-c-sharp land on the literal `(` and `while` token
children — the condition lives at child(2), or child(4) for do-while.
Every C# ABC test used a comparison operator inside its condition, and
those tokens were counted by an *independent* token arm. The helper
contributed zero on every input. The bug predates C# support and survived
the #369 refactor verbatim, because the refactor preserved dispatch
shapes without altering input coverage. Only a bare-identifier `if (x)`
or unary `if (!x)` could expose it.

**The same masking recurred on `BooleanLiteral` while reviewing that
fix** (#371, `efe38b7`; Groovy follow-up `f132990`). The new
`csharp_count_condition` matched the leaf tokens `True` / `False` but not
the `BooleanLiteral` wrapper the grammar interposes for a condition, so
`if (true)`, `while (false)`, and `!true` all scored 0 — but only when no
other condition token fired in the same statement. Same root cause,
different node shape, within one week.

**Removing the masking path exposed two arms that had never existed**
(#1454, and #1461 for the `in` half). Elixir's guard scored a flat `+1`,
which the fix replaced with a condition slot that classifies the guard
expression and declines what it does not recognise. Two constructs the
slot model presumes are owned elsewhere were not: `in` / `not in` had no
arm in either metric, and only `!` counted as negation, not the keyword
`not`. Inside a guard the `+1` supplied their count regardless, so
`when a in b` read correctly; outside one, `a in b` already scored 0
against `a == b`'s 1 — visible to anyone who looked, and nobody did.
Both would have fallen to 0 in the guard too the moment the slot
declined them. The audit that catches this is done before the change, by
enumerating what the delegate can refuse.

**A digest test could not isolate a field from the step that made its
section count** (#1425). `diff_config_digest` hashes each configured
`diff.<driver>` by name and then by its fields, so the step that first
makes a section a driver moves the digest by the name alone and would
mask a dropped field term — seen by perturbation. The test makes the
driver count in a step of its own, keeps a section with no behaviour
field (a bare `command`) a non-input asserted as an equality, and then
steps each field against its predecessor so every comparison isolates
one term.
