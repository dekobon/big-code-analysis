# 53. Positional `node.child(idx)` breaks when the grammar permits an optional preamble slot

**Lesson:** Prefer `child_by_field_name(role)` over positional
`node.child(idx)` for any slot whose grammar permits an optional
preamble. The full rule, including the preamble inventory and the
fallback when no field is exposed, is in [`grammar-dispatch.md`
§3](../../development/grammar_dispatch.md). The minimum new-test bar
for a dispatcher arm is **one fixture per optional preamble the grammar
permits** — not just the form the corpus already has. When migrating a
slot from positional to field addressing, dump the AST for *each*
spelling of the construct before choosing the fixture: two spellings
that look interchangeable can put the `;` at different indices, and an
empty-slot regression test written against the wrong one passes
vacuously under the old code. The same rule holds upward: a fixed-depth
parent climb (`up.nth(2)`) is positional addressing of an ancestor.
Climb by role, stepping over at most one optional wrapper, and verify
the position from the siblings along the chain you climbed rather than
by re-reading the construct from its front.

Each language's grammar makes a different choice about which slots are
optional, so the bug is per-language and per-statement-kind, not
per-walker. The grammar exposes roles by name precisely because position
is not load-bearing.

**One review pass found four positional-child bugs** (#395 / #403,
`57547a1`, `5db8078`). Extending the unary-conditional walker from three
languages to eleven produced four silent miscounts: PHP `Argument` wraps
both `m(!$a)` (one named child) and `m(name: !$a)` (three), and the
dispatcher took `child(0)` — the *name* — so the named form reported zero
conditions. Go's `if x := f(); x` puts the declaration at `child(1)` and
the condition at `child(2)`, so the dispatcher counted the assignment.
C++'s `if constexpr (cond)` shifts the condition clause from `child(1)`
to `child(2)`, so the constexpr form returned zero. Lua's `repeat … until`
exposes a `condition` field the dispatcher ignored in favour of
positional lookups fragile to BLANK-ALIAS shifts. All four survived the
feature commit, a simplify-rust pass, *and* an audit-tests review,
because no pre-existing test exercised the optional-preamble form for any
of the four languages — the fixture corpus had grown around the simpler
shape.

**Two `for` headers that read alike put the `;` at different indices**
(#1276). `for (int i = 0; ; i++)` and `for (i = 0; ; i++)` scored
differently under the positional cascade because Java's
`local_variable_declaration` swallows its own `;` and Groovy's does not
— so the empty-condition fixture first written for the fix passed
against the old code and had to be respelled. In the same change, Go's
`node.child(1)` survived the author's own rewrite of the function while
comment-survival tests shipped for the two languages beside it. Every
other grammar the fix touched exposes a `condition` field. One level
deeper, every `*_inspect_container` but Tcl's and iRules' still unwraps
with `node.child(1)`, so `if ((/* n */ a))` scores zero there — #1181's
defect inside the wrapper, left open.

**Elixir's section lookup climbed exactly two parents** (#1574). A
trailing bracketed keyword list `[do: …, else: …]` inserts a `list`
between `keywords` and `arguments`, so the climb from a pair landed on
`arguments` instead of the Call and answered "no owner" plausibly:
`with` lost its modified-cyclomatic `else` tier, `for … reduce:` scored
its accumulator head as a decision, `cond` lost its free `true ->`, and
keyword-form `if` / `unless` lost ABC's `else` condition. The fix climbs
by role over at most one bracketing `list` and decides from the chain's
siblings: no operand may follow the argument, and in a bracketed list no
operand may precede `keywords`. That is also what rejects a non-trailing
or nested list.
