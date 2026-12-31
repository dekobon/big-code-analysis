# 22. Text-keyed semantic markers force trait signatures to carry source bytes

**Lesson:** When implementing a metric for a new language, ask first:
does this language encode any branch/visibility/attribute semantic in
**bare identifier text** rather than a distinct token kind? If yes, the
trait needs `&[u8]` at `compute` — plan the widening as part of the
impl, not a follow-up refactor. Standardise on
`<'a>(node: &Node<'a>, code: &'a [u8], stats: &mut Stats)` for any new
metric trait; impls that do not need the bytes discard them with `_`.
The marginal cost is zero — the slice is already on hand at the call
site — and it avoids widening retroactively across every existing impl
plus the macro-generated defaults.

No `kind_id`-based dispatch can classify semantics carried in identifier
text. The addition propagates: the supertrait, every per-language impl
(explicit and macro-generated), the call site in `spaces.rs`, and any
downstream signature checks.

**`Cyclomatic::compute` widened for Elixir keyword `Call`s** (#179).
Elixir's `if` / `unless` / `for` / `case` / `cond` surface as `Call`
nodes with untyped targets — there is no `IfStatement` kind — so
distinguishing branch-contributing calls from ordinary invocations
required reading the target's text. `Exit::compute` was already that
shape.

**`Npa::compute` and `Npm::compute` widened for Ruby visibility
markers** (#190, `c42edf2`). Ruby's `private` / `public` / `protected`
parse as bare `Identifier`s sharing a kind with every other identifier.
Every per-language impl and both call sites in `spaces.rs` were updated
in one commit. The `Checker` supertrait is `pub(crate)`, so this is
invisible downstream — but the convergence is now load-bearing for any
future metric needing source bytes.
