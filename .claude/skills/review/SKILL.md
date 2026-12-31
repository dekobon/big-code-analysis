---
name: review
description: Review local or staged changes, a named commit, a revision range or a pull request. Report only.
---

# review

Review the requested working changes (default), `staged`, `branch`, `pr N`, commit, `base..head`,
path or glob. Follow [scope selection and audit reporting](../../../docs/development/agent-workflow.md#scope).
Review only. Never implement fixes, update memory or publish findings in this workflow. For a
combined review-and-fix request, return verified findings to the caller for the separate repair phase.

Read the selected versions with enough surrounding context to verify each finding. Trace callers,
contracts and tests. Search [lessons](../../../docs/lessons/README.md)
by failure mechanism when useful. Distinguish introduced regressions from existing concerns. Give the
trigger and observed consequence. Exclude style preferences covered by automation. For an empty scope
say so. If coverage is incomplete, identify what is missing and withhold approval.

Check the changed behavior, invariants, edge cases, failure paths and regression coverage first.
Select additional questions by the affected surface. Read only the relevant sections:

- [Correctness, errors and public contracts](contracts.md) for behavior or interface changes.
- [Runtime cost and input handling](runtime.md) for resource use, concurrency or external inputs.
- [Tests and maintainability](quality.md) for coverage, reuse and readability.

Use every applicable group in a broad review. Keep the selected scope throughout.
