---
name: issue-triage
description: Fetch open GitHub issues and generate a triage report with quick wins and recommended groupings. Use when asked to triage issues.
---

# Issue Triage

Generate a triage report for open GitHub issues. Read-only — no issue
creation, modification, or closing.

**Argument**: `$ARGUMENTS`

- Empty → all qualifying open issues
- `<crate-name>` → filter to issues whose title starts with that crate name
  (one of `big-code-analysis`, `big-code-analysis-cli`,
  `big-code-analysis-web`, `big-code-analysis-py`)
- `<language>` → filter to issues whose title or body references a
  specific language module (e.g., `python`, `rust`, `java`)

---

## Step 1: Fetch issues

Use the [tracker procedure](../../../docs/conventions/repository.md#tracker) for access and evidence.
Fetch open issues with number, title, labels and body. Exclude `low-priority` issues. Paginate the full
selection before classifying; report any truncation or unavailable access. Deduplicate by number.
Apply the requested crate or language filter to the actual affected scope. Confirm matches against
issue text and code. Never create labels, post comments or update records in triage mode.

## Step 2: Read every issue body

Titles can mislead. For each issue, ensure you have the full body text
(already fetched in Step 1 via `--json ... body`).

Skim each body for:

- Scope (which crate, which language module, which metric)
- Complexity signals (cross-language work, public-API impact,
  tree-sitter grammar involvement)
- Dependencies on other issues
- Root cause hints

---

## Step 3: Classify quick wins

For each issue, evaluate against these criteria.

### Positive indicators (need 3+ to qualify)

1. Touches a single crate only
2. Narrow scope — one function, one module, or one `language_*.rs`
3. Obvious fix implied by the issue description
4. Likely < 50 lines changed
5. No new abstractions needed (no new traits, modules, or public APIs)
6. No public API change (does not touch `lib.rs` re-exports, public
   traits, or shapes of `Metrics` / `FuncSpace` / language enums)
7. No tree-sitter grammar version bump required

### Disqualifiers (any one eliminates)

1. Requires a new module, trait, or public type
2. Touches multiple crates
3. Modifies the public API of the published library
4. Requires bumping a tree-sitter grammar version pin (`=X.Y.Z`)
5. Requires the same change in many `language_*.rs` files (cross-language
   sweep) — this is mechanical but voluminous, not a quick win
6. Requires regenerating snapshots (`*.snap`) across many languages
7. Bundles multiple distinct problems
8. Has the `upstream-grammar` label (cannot be fixed locally without
   coordination with an upstream tree-sitter project)

**Err on the side of NOT classifying as a quick win.** When in doubt,
put it in Remaining Issues.

---

## Step 4: Identify groupings

Two-pass approach.

### Pass 1 — By crate

Group mechanically by the crate name prefix in the title (e.g.,
`big-code-analysis:`, `big-code-analysis-cli:`). A group requires 2+
issues.

### Pass 2 — By theme

Look for cross-cutting connections:

- **Same metric**: multiple issues touching `halstead`, `cognitive`,
  `cyclomatic`, etc. across different language modules
- **Same language**: multiple issues touching one `language_*.rs`
- **Same upstream grammar**: issues blocked on the same tree-sitter
  crate version
- **Shared traversal/AST plumbing**: issues that all touch
  `parser.rs`, `node.rs`, `spaces.rs`, `checker.rs`, or `getter.rs`
- **Cross-language parity**: independent reports of the same defect in
  different languages — fixing one is a template for fixing all
- **Risk coupling**: changing code for A could break the area B touches

A theme group requires 2+ issues. Do NOT force groupings — if issues
are genuinely independent, leave them in Remaining Issues.

---

## Step 5: Produce the report

Give the selection, date, coverage and exclusions. List each qualifying issue once, with its title
and number, under quick wins, recommended groups or remaining issues. Explain the reason for each
classification and any dependencies. Omit empty groups. End with copyable issue numbers for each
suggested batch. Leave tracker state unchanged.
