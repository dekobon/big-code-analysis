# Engineering lessons

Search this directory by failure mechanism before investigating a recurring defect or writing a
lesson. For example, run `rg -i 'alias|hidden rule' docs/lessons/grammars` from the repository root.
For an existing numeric citation, find the heading in the
[historical index](../development/lessons_learned.md). Historical evidence describes the project at
the time of the incident. Check current requirements in [AGENTS.md](../../AGENTS.md) and its guides.

Record recurring failures that required substantial investigation or caused real defects. Extend
an existing record for the same cause. Otherwise use `<area>/<descriptive-slug>.md` without a new
number or index entry. Choose one primary area and link related records. Preserve existing numbered
titles, evidence and citations. Use this structure:

1. Lead with the lesson and describe the observable failure.
2. Explain the mechanism and why earlier checks missed it.
3. Cite the issue or pull request and the regression test. Rebase merges can change commit IDs.
4. Explain how to verify the correction. Link standing obligations to their owning guides.

Keep incident timelines, credentials and machine identifiers out of records. Run
`make check-agent-instructions` and `make markdown-lint` after edits.
