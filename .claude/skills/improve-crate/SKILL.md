---
name: improve-crate
description: Plan or apply behavior-preserving refactors in one Rust crate. Supports --dry-run.
---

# improve-crate

Accept one of `big-code-analysis`, `big-code-analysis-cli`, `big-code-analysis-web` and optional
`--dry-run`. Resolve the package manifest. Limit changes to Rust in its `src/` and `tests/`.

1. Use the [Rust improvement procedure](../../../docs/conventions/rust.md). Inspect the actual code,
   callers, compiler diagnostics and available metrics. Prioritize specific maintenance problems such
   as duplicated domain logic, excessive ownership, confusing control flow and repeated traversals.
   Never target a score. Record the expected observable behavior before refactoring.
2. Present independent areas with risks, exclusions and tests. For `--dry-run` or assessment only,
   stop here without creating branches or modifying files. Leave API, schema, dependencies, other
   crates and behavior changes out of scope. Defer ambiguous or overlapping work.
3. Apply requested safe refactors in small groups. For delegated work or requested integration use the
   [agent workflow](../../../docs/development/agent-workflow.md). Review each diff, compare actual
   outputs including metrics, and preserve failed work. Report applied and skipped areas with evidence.
   Follow [verification](../../../docs/development/validation.md).
