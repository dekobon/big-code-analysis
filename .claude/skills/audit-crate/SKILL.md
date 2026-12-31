---
name: audit-crate
description: Audit one Rust crate for defects and maintainability. Report only.
---

# audit-crate

Resolve one exact package name (default `big-code-analysis`) to its local manifest. Reject unknown or
ambiguous names. Enumerate library and binary roots, modules, features, examples, build scripts and
tests. Exclude nested packages, generated build outputs and repository fixtures. Inspect cross-crate
callers for context. For workspace members scope authorized checks with `cargo -p` on the chosen
subcommand; use the manifest directly for excluded packages.

Follow the [audit procedure](../../../docs/development/agent-workflow.md#audit) and applicable
[review checklists](../review/SKILL.md). Check feature combinations, boundary contracts, documentation
accuracy and mirrored language behavior. Report coverage, skipped files and verified findings.
No automatic fixes or issue filing.
