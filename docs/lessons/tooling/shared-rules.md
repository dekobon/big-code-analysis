# 59. A rule re-implemented in every module is a recurring regression class — give it one home

**Lesson:** When a rule must hold identically across modules that
deliberately mirror each other, declare it once — a `Getter` trait
default, a `Node` primitive, a shared predicate — and let each caller
contribute only its own parameters. **A recurring-regression issue trail
(one fix per language, or per surface, for "the same bug") is the trigger
to consolidate.** A pure consolidation is verified by zero snapshot drift
across every affected caller, including the integration snapshots.

**Enumerate the sites by the quantity they compute, not by the shape of
the bug.** A site that arrives at the same wrong answer by different code
does not match the pattern you are grepping for, and consolidating only
the sites that *do* match converts one surface's bug into a divergence
between surfaces — a worse failure, and one no parity test covers. A
report's list of affected sites is a starting point, not a census. And
**delete the extra copy** rather than teaching each one the rule: a
corrected duplicate only stages the next drift.

The cost is not the duplication but *omission by default*: a newly added
language — or a sibling cloned from a template predating the rule —
ships without it and silently produces wrong output until its own
bespoke fix lands. The compiler gives no signal (cf. lessons 48, 51).

**The Halstead string-interpolation operand skip was re-patched in nine
sites across seven issues** (#420). The rule — a string literal is one
operand *unless* it wraps interpolation — was implemented independently
in the JS-family macro, Python, C#, Kotlin, Perl, Tcl, PHP, Elixir and
Ruby, with three different mechanisms, and the trail
`#180 → #183 → #184 → #191 → #192 → #199 → #277` is the same skip
rediscovered per language. The fix introduces
`Getter::string_operand_type(node, interp_kinds)` over a
`Node::wraps_any(&[u16])` primitive; each language supplies only its
interpolation child-kind set. The shared helper helps only once a
caller uses it: Java's grammar grew `string_interpolation` with Java 21 templates,
its getter kept `StringLiteral` in the unconditional operand arm, and the
wrapper double-billed until #1703, found only when #1691's `StringLit`
row declared a `wraps` set and review asked what read it. The same
shape across CLI surfaces
(#825, #827, #837; formerly lesson 78): three surfaces each re-derived
"did this get worse?", all three got the lower-is-worse `mi.*` family
backwards, and no test ever set `lower_is_worse` — the fix routes all
three through `thresholds::breaches_limit` and tests the minority case.

**The third producer did not look like the bug** (#1163, #1271). The
span end-row rule was reported in `FuncSpace::new` and `Ops::new`, both
a `match` on `SpaceKind`; `function.rs` computed the same quantity as a
blanket `end_row() + 1` with no kind branch, matching neither the buggy
pattern nor a search for `SpaceKind`. Fixing the two named sites would
have left `bca functions` disagreeing with `bca metrics` about where a
Perl function ends — a divergence introduced *by* the fix. #1271 named
five window-boundary subtractions; a sweep for the quantity found a
sixth in `BlameWalk::new` and a seventh in `days_between`.

**A corrected duplicate re-arms the bug, and a port reuses the target's
own copy** (#1195, #1247; #1520, #1523). Three sites held "where does
the unit's row span start"; #1195 anchored one and #1247 was the drift
between the other two, so the fix removed both duplicates and reads the
span from the single owner. Ruby and Go each own a copy of the ABC
predicate-slot rule; the #1523 fix, pointed at Ruby's rule as just
rewritten by #1520, routed Go's tagless cases through Go's older copy,
and `case *p:` regressed in the same branch (the trail runs on
through #1526, #1527 and #1529).
