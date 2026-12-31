---
name: batch-fix
description: Fix multiple GitHub issues with dependency ordering, isolated work when authorized, and integrated verification.
---

# batch-fix

Accept one or more positive issue numbers with optional `#` prefixes. Deduplicate and reject invalid
arguments. `--sequential` forces one issue at a time. For a planning request stop after scheduling.

1. Read each issue and comments. Verify scope, current reproduction, prerequisites and duplicates.
   Report inaccessible or resolved issues. Map actual files, affected languages, crates and shared
   outputs. Identify dependency cycles before changing anything.
2. Schedule prerequisites first. Prefer small independent changes early. Serialize changes sharing a
   crate, language dispatch, contracts, generated files or underlying behavior. Treat cross-language
   changes as a single unit. Report the order, reasons and excluded issues.
3. Follow the [agent workflow](../../../docs/development/agent-workflow.md). For authorized integration,
   start from a verified clean base on a fresh integration branch. On resume reconcile the
   [handoff](../../../docs/development/agent-workflow.md#handoff) before any writes. Stop on unexplained changes.
   Without integration authority work locally in sequence. Never discard pre-existing or failed work.
4. Use the [issue fix procedure](../fix-issue/SKILL.md) per issue. Workers return targeted evidence,
   independent [entry paths](../../../changes/README.md) and residual risks. The coordinator owns
   shared outputs and tracker updates.
   Review each diff before integration. Check dependent paths after each group. On failure, preserve
   the candidate, isolate the first failing change, and defer its dependents. Continue independent work
   only on a known good base. Never merge partial or unverified results.
5. Check `cargo xtask changes preview` for omissions and duplicates. Leave entries with their fixes.
   Review interactions and follow [final verification](../../../docs/development/validation.md).
   Report each issue's result, evidence, outstanding work, retained branches and worktrees. Only update
   requested issues after integrated verification; leave publication to separate authorization.
