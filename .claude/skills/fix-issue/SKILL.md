---
name: fix-issue
description: Fix a specific numbered GitHub issue, test it and report verification. Requires an issue number.
---

# fix-issue

1. Validate one positive issue number (optional `#`). Read the issue, comments and related evidence.
   Reproduce on the current candidate. Confirm acceptance criteria, upstream grammar behavior,
   affected callers and sibling languages. For planning only use [issue-plan](../issue-plan/SKILL.md).
2. Follow all applicable [task routes](../../../AGENTS.md#routes). Explain the cause, chosen approach,
   risks and edge cases. Write a regression that fails for the intended reason. Fix every affected
   sibling within scope. Preserve compatibility and test the real interface with freshly built binaries.
3. Review the diff for correctness, complexity, unintended behavior and test gaps. Address findings,
   update documentation and add a [change entry](../../../changes/README.md) for visible effects.
   Inspect generated evidence. Follow the
   [verification procedure](../../../docs/development/validation.md), using worker checks when delegated.
4. Report the exact result for each acceptance criterion, checks, omissions and remaining risks.
   Commit, publish or [update the issue](../../../docs/conventions/repository.md#tracker) only as
   authorized. Never close an incomplete issue.
