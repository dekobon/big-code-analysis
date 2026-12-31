---
name: audit-file
description: Audit one Rust source file and report evidence without editing or posting.
---

# audit-file

Require exactly one absolute or repository-relative file. Resolve symlinks and verify the result is
an existing Rust file inside the assigned checkout. Use its canonical repository-relative path.
Read the full file including tests. Trace callers and dependencies as context; keep findings scoped
to the requested file. Use the [audit procedure](../../../docs/development/agent-workflow.md#audit)
and the applicable [review checklists](../review/SKILL.md). Report only; no edits or automatic issue filing.
