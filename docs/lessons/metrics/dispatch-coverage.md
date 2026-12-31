# 19. Metric dispatch enumerates kinds — missing arms score valid constructs as zero

**Lesson:** Treat a metric impl's arm list as a coverage claim, not a
complete spec. After touching or auditing one, grep
`src/languages/language_<lang>.rs` for every kind whose name suggests the
construct (`rg 'For[A-Z]'` for loops, `rg 'Conditional|Ternary'` for
`?:`) and confirm each is matched or excluded with a comment. **When
fixing one language's omission, build the audit table for the other
~20** — a survey table in the fix issue catches sibling bugs in the same
pass. Anchor each known-wrong-but-unfixed case in a regression test with
an inline `FIXME(#NNN)`, so the bug stays visible in CI and the eventual
fix flips a literal value rather than re-deriving the right one.

The metric is implemented and its dispatch table is populated, so
nothing reads as missing: the kind the table omits scores zero, exactly
like a construct that legitimately scores nothing (cf. lessons 1 and 2).

**C/C++ ternary `?:` uncounted for cognitive** (#172, `b2ae93f`). The
nesting arm listed `ForStatement | WhileStatement | DoStatement |
SwitchStatement | CatchClause` and omitted `ConditionalExpression`,
while every JS-family impl already had `TernaryExpression`. Every C/C++
file in the corpus scored 0 for ternaries; the fix moved 363 DeepSpeech
snapshots.

**C++ range-based `for` uncounted** (#173, `7eef01a`). The same arm
matched only `ForStatement`, missing `ForRangeLoop`. Classic loops
scored `+1 (+nesting)`; range-based scored 0. 99 snapshots moved.

**Java enhanced-for uncounted** (#178, `96b73d6`). Discovered via the
cross-language audit table built off #173 — without that sweep it would
have stayed invisible. The same audit confirmed JS `for...of` was fine
(the grammar folds `for...in` and `for...of` into one kind) and locked
four regression tests so a future grammar split fails loudly.

**The audit table paid off across eight more languages within a week**
(#212 `d8ed3b5`; #224 `baf98d8`; #225 `ea75e35`; #226 `7fce6f7`).
Python `match`/`case` contributed 0 to both cyclomatic and cognitive —
the dispatch predated PEP 634 and was never updated. Cognitive ternary
was missing from Java, C#, and PHP; cyclomatic `??` from all four
JS-family languages; cognitive labeled `break`/`continue` from Java, and
every form of `goto` from C#.

**The FIXME anchor made three bugs visible in CI before their fixes were
scheduled** (#167, `4b41187`; links added in `e8b9a4e`). `c_ternary`,
`c_range_based_for`, and `c_recursion` deliberately asserted the
current-wrong values with inline FIXMEs later retargeted at `FIXME(#172)`
/ `FIXME(#173)`. Each failed loudly the moment its dispatch arm changed.
