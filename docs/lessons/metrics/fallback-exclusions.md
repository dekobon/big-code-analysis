# 64. A default/fallback-arm exclusion is per-construct

**Lesson:** The exclusion is anchored to the **construct**, not the node
kind. Confirm the construct's own node pays the nesting/decision
increment — so its default really is redundant — before suppressing, and
confirm the shared node kind is not also serving a chain construct where
the arm is a legitimate +1. See
[`grammar-dispatch.md` §8](../../development/grammar_dispatch.md) and
lesson 11 for the cross-metric agreement rule. A construct can offer two
candidate defaults; exactly one is free. Decide by counting reachable
paths, and write the fixture that carries both arms — one that carries
either is satisfied by the wrong rule.

**Ruby `case`-else is +0 but `begin`/`rescue`-else is +1** (#451,
`30a435ae`). The shared `R::Else` node appears under three constructs. A
`case` / `case_match` parent already pays a nesting increment, so its
`else` is the switch default (+0, matching Kotlin `when`-else and Java
switch-default). But `begin` pays *no* nesting — only `R::Rescue` does —
so `begin` / `rescue` / `else` is the no-exception branch, the analogue
of Python `try` / `except` / `else`, which is +1. **The issue's own fix
plan proposed suppressing rescue-else too**; doing so would have
introduced a *fresh* divergence from Python. The fix gates only on
`parent ∈ {Case, CaseMatch}`.

**Elixir `receive` with both `_ ->` and `after` had two free arms**
(#1581, caught by the whole-branch review). #1581 made the `after`
timeout clause free as "receive's default arm, the role `_ ->` plays in
a `case`" — but `_ ->` stayed free under `receive` too. `receive do
{:a, y} -> y; _ -> 0 after 10 -> :t end` has three reachable paths and
scored one decision, the same as a two-path `case`. The per-issue
review and `audit-tests` both passed, because every fixture had one arm
or the other and never both. The rule is now one free arm: the catch-all
if the `do` section has one, otherwise `after`.
