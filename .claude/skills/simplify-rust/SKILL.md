---
name: simplify-rust
description: Review changed Rust code for reuse, quality, and efficiency, then fix any issues found.
---

# simplify-rust

Simplify the requested Rust change. Use [scope selection](../../../docs/development/agent-workflow.md#scope)
for default tracked changes, `staged`, `branch` or a file or directory. Inspect surrounding code
before editing. Follow the [Rust improvement procedure](../../../docs/conventions/rust.md). Keep each
edit within scope. Prioritize incorrect assumptions, repeated work and clear simplifications; skip
speculative improvements. Report what changed, what you left alone and verification.

## Reuse

Look for duplicated logic and missing abstractions.

- Repeated conversion code that should be a `From`/`TryFrom` impl
- Copy-pasted validation or formatting logic across functions
- Manual error mapping chains replaceable by a single `From` impl
- Identical match arms that can be consolidated
- Helper functions that duplicate standard library or crate functionality
- Per-language duplicated logic in `big-code-analysis-ast/src/languages/` that could be expressed via
  a trait method or macro instead of being copied across language modules
  (when consolidating into a macro, follow `docs/development/formatting.md`:
  hoist per-language rationale comments above each invocation, not into the
  macro body)

**Do NOT extract**: one-off logic into tiny helpers that obscure the flow. Three
similar lines are better than a premature abstraction.

## Clarity

Look for unnecessary complexity and missed Rust idioms.

- Reachable `unwrap()` / `expect()` in production code; propagate the error
- Complex nested `if`/`match` that can be flattened with early returns or `?`
- Boolean flags or stringly-typed APIs that should be enums or newtypes
- Excessive visibility on internal items; preserve the published API
- Functions longer than ~40 lines that mix unrelated concerns
- `impl` blocks far from their struct/enum definition
- Methods not grouped: constructor > getter > mutation > domain > helper
- Redundant type annotations the compiler can infer
- `to_string_lossy()` on paths used as identifiers (must use `to_str()` + error handling)
- Missing input validation on public functions (empty strings, zero-length slices)
- Unreachable code using fallback logic instead of `expect("invariant")`
- Numeric literals missing underscore separators for readability

**Do NOT simplify**: clear `for` loops into unreadable iterator chains; clear
`if`/`else` into clever `match` patterns; or add lifetime annotations the
compiler already infers.

## Efficiency

Look for unnecessary allocations and wasted work.

- `.clone()` where a borrow suffices (the parameter doesn't need ownership)
- `String` parameters where `&str` works
- `Vec` allocations where a slice or iterator would do
- Unnecessary `.collect()` into intermediate `Vec` before further iteration
- `String::from()` / `.to_string()` where `&'static str` or `Cow` works
- Missing `with_capacity()` for collections built in loops
- Repeated tree-sitter node walks where a single traversal would suffice
- Re-parsing source where an existing AST/parser handle could be reused

**Do NOT optimize**: hot-path micro-optimizations without evidence of impact.
Clarity beats performance for non-critical paths.
