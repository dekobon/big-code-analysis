---
name: cleanup-crate
description: Identify and remove verified dead Rust code in one crate. Supports --dry-run and --aggressive.
---

# cleanup-crate

Accept `big-code-analysis`, `big-code-analysis-cli` or `big-code-analysis-web`. Limit deletions to
production Rust under that package's `src/`. Never remove tests or fixtures. `--aggressive` also
lists approval candidates; it grants no additional deletion authority.

1. Inspect compiler diagnostics, lint output and references in the workspace, including examples,
   documentation, generated code, macros, conditional compilation, build scripts and trait dispatch.
   Verify each candidate under default, relevant individual and all features. Check platform-specific
   use. A text search alone cannot establish that code is dead.
2. List proven unused imports, private or crate-local dead items, empty implementations and unreachable
   code. Explain why each deletion preserves behavior. Exclude trait implementations, re-exports,
   public APIs and intentional allowances. Flag whole modules, files, feature-gated and test-only uses
   separately with `--aggressive`. Preserve uncertain cases. Stop before edits for `--dry-run` or review.
3. Recheck references before each requested deletion. Keep unrelated refactors out of scope. Follow
   the [agent workflow](../../../docs/development/agent-workflow.md) for delegated or integrated work.
   Verify compilation, affected tests and unchanged outputs after each group, then follow
   [final verification](../../../docs/development/validation.md). Report removals and exclusions.
