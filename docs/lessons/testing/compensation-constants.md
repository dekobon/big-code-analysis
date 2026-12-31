# 23. Compensation constants in parity tests blind the test to its own purpose

**Lesson:** When a parity test catches a real bug you cannot fix in the
same change, choose visibility over passability: `#[ignore]` with the
issue number, or FIXME-lock the wrong literal per lesson 19. Both
preserve the test's ability to detect *future* drift on the same input.
A per-target offset constant looks defensive but neutralises the test —
any future regression shifting the same metric by `±OFFSET` becomes
invisible, and an explanatory comment is no substitute for a failing
test, because reviewers skim comments and CI cannot. The rule
generalises: anywhere a calibration constant compensates for a known
asymmetry, that test cannot catch bugs in the asymmetric path — and the
compensation need not be a constant. A helper that pins each value
absolutely but asserts no relation *between* them has the same blind
spot: a wrong value that is individually plausible reads exactly like a
right one, with no literal to grep for and a call site identical to
every other.

**`PYTHON_ELSE_BUG_OFFSET` hid the Python over-count from the parity
test designed to catch it** (#229, `a239cf6`). `if_else_if_else_chain_parity`
detected that Python over-counted plain `if/else` by 1. Root cause:
`Node::has_ancestors(typ, typs)` returned `true` whenever the immediate
parent matched the *second* predicate, regardless of the first, so
Python's `Else` cyclomatic arm fired for every `else_clause` rather than
only loop-`else`. Instead of ignoring or FIXME-locking, the author added
`const PYTHON_ELSE_BUG_OFFSET: f64 = 1.0` with an 8-line explanatory
comment. That made the test pass for **every** Python case, including
any future regression shifting the count in a different direction. #229
fixed `has_ancestors` (renamed `parent_grandparent_match`, strictly
checking both predicates), updated the sole call site, and removed the
offset in the same commit.

**A helper that pinned absolutes recorded the wrong absolute** (#1454).
Of the five languages one commit gave a pattern-match guard, four got a
condition slot and Elixir got a flat `+1` on top of the guard's existing
sub-structure, so `when y > 5` scored 3 where every sibling scored 2 —
the spelling-dependence the change existed to remove. All five tests use
`assert_members_score`, which pins each member's pair absolutely, because
the fixtures put guarded members and their controls at different values
and `assert_every_member_scores` takes one expected value for all of
them. That choice is right; the cost is that it asserts no relation
*between* the two numbers, so Elixir's `("tok", 3, 3)` reads exactly like
its siblings' `("tok", 2, 3)` while violating
`conditions == cyclomatic() - 1`. Its own commit's four-stage review, a
green `make pre-commit`, 5,766 tests and 99.5% patch coverage all passed
over it; only reading the five legs against each other found it.
