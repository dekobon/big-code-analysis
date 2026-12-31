---
name: issue-plan
description: Investigate a GitHub issue, propose a resolution and rate difficulty, complexity and priority. Report only.
---

# issue-plan

Accept one positive issue number with optional `#`. Read the issue, comments and linked requirements.
Recheck the premise against the current source and tests. Identify affected APIs, language siblings,
fixtures, dependencies and missing evidence. Cite the relevant paths. Explain the cause, alternatives,
trade-offs, ordered changes, edge cases, regression tests, documentation and verification. Separate
confirmed facts from assumptions and identify blockers. Rate each dimension below with a reason.

Return the plan in the conversation. Do not implement, edit issues, add labels or save memory.
If separately requested, follow the [tracker procedure](../../../docs/conventions/repository.md#tracker)
for posting a plan or applying an existing low-priority label.

## Difficulty (how hard is the implementation?)

- **Low**: Single file change, obvious fix, < 50 lines.
- **Medium**: Multiple files or modules, requires careful thought, 50–200
  lines. Cross-language fixes that mirror the same change in several
  `language_*.rs` files typically land here.
- **High**: Cross-crate changes, new abstractions, public-API
  modifications, tree-sitter grammar version bumps, > 200 lines.

## Complexity (how many moving parts?)

- **Low**: Isolated change, single crate, single module.
- **Medium**: Touches 2–3 modules or coordinates between components.
- **High**: Systemic change, public-API impact, snapshot churn across
  many languages, risk of cascading breakage.

## Priority (how important is this?)

- **Low**: Nice-to-have, cosmetic, or affects a rarely-used path.
- **Medium**: Affects correctness or developer experience but has
  workarounds.
- **High**: Blocks progress, causes incorrect metric values, security
  issue, or affects published API correctness.
