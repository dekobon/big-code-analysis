---
name: scan-project
description: Audit the library, AST, CLI and web crates for defects and metric errors. Report findings without edits.
---

# scan-project

Audit the core library, AST, CLI and web crates, including all language modules. Report only.
Follow the [audit procedure](../../../docs/development/agent-workflow.md#audit). Enumerate actual
modules from the selected revision, including new languages and shared helpers. Group by metric
core, language families, traversal infrastructure, CLI and web. Assign each file once; check boundary
contracts across groups. Record coverage so another reviewer can resume without persistent memory.

Use [review checklists](../review/SKILL.md) and the matching domain checks. For authorized
execution, build matching binaries and compare representative parsed inputs, metrics and serialized
results. Verify unexpected results against independent expectations. Reproduce and deduplicate
findings before reporting. Include evidence, proposed fixes and verification for each confirmed cause.
Follow the [tracker procedure](../../../docs/conventions/repository.md#tracker) only if filing was requested.

Assign the relevant checks with each file group. Cover all groups in a full scan:

- [Grammar aliases, traversal and language dispatch](grammars.md)
- [Metric aggregation, parity and selection](metrics.md)
- [Web tasks, serialization and ordering](interfaces.md)

These are inspection prompts. Report recommendations without editing the candidate.
