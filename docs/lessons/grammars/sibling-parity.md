# 3. Per-language modules mirror each other — fix the bug in every sibling

**Lesson:** Before claiming a fix in one module is complete, grep the
siblings for the same identifier and apply the same change. Land them in
**one commit** so the diff makes the symmetry visible; splitting across
PRs hides it. `AGENTS.md` carries this as policy; the recurrence record
below is why it is worth a mechanical check rather than good intentions.

```bash
rg '<symbol_or_match_arm>' \
  src/languages/language_{javascript,mozjs,typescript,tsx}.rs \
  src/{getter,checker}.rs
```

The four JS-family modules are deliberate structural twins — Mozjs was
the original and the rest were forked from it — so a defect in one
usually exists in two to four. The same holds for any fork
(Java/Kotlin, C/C++/Mozcpp) and for the **per-metric** axis.

Five same-omission-four-modules instances: `get_func_space_name`
returning the wrong enum because imports were never updated after the
copy-paste, so anonymous functions rendered in Mozjs's namespace (#37,
`64c80b8`); modern operators `=>`, `...`, `?.` missing from all four
Halstead classifications (#42, `b0e27f2`); `typeof` / `instanceof` /
`void` misclassified as operands (#45, `18f6c48`); and `Do` not counted
as an operator (#35, `68db037`).

**"Fork of Mozjs" is the common case, not a universal** (#38,
`6fd6f79`). `is_else_if` checked `IfStatement` instead of `ElseClause`
in JavaScript and TSX while Mozjs and TypeScript were already correct.
Grep all four; do not assume the bug is everywhere or nowhere.

**The per-metric axis fails the same way** (#227, `e347260`).
`tokens.rs` documented and applied a `usize::MAX → 0.0` sentinel
collapse in `tokens_min()`, and `loc.rs` did the same at three sites —
while `cognitive.rs`, `cyclomatic.rs`, `nom.rs`, `nargs.rs`, `exit.rs`,
and `abc.rs` leaked the raw sentinel (1.8446744e19) straight into JSON
for any space that never observed a value. The `tokens.rs` guard
explicitly *anticipated* the propagation in its doc comment; it had
never landed. A defensive guard added to one file under `src/metrics/`
must be propagated across the family with the same `rg` checklist.
