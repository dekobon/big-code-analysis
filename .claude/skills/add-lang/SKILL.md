---
name: add-lang
description: Add a tree-sitter language or update a grammar pin through registration, AST, metrics, tests and docs. No commits.
---

# add-lang

## Update an existing grammar

Identify the existing language and requested grammar version. Skip new-language registration and
collision checks. Keep the bump separate from unrelated edits. For each step report the evidence:

1. Update the exact workspace and excluded pins, affected locks and registration version.
2. Regenerate enums using [the generator](registration.md) and inspect the diff. Dump affected
   constructs before and after. Check alias variants, role coverage and sibling dispatch.
3. Run affected language tests, cross-language parity and corpus comparisons. Explain metric drift
   in the change entry and review changed snapshots. Apply all triggered [checks](../../../docs/development/validation.md).
4. Run `make verify` on the final candidate and report the gate verdict and skips. Leave commits
   and publication to the user.

## Add a new language

Parse `$ARGUMENTS` as: `<lang-name> <grammar-crate>=<version> [<file-ext>...]`

- `<lang-name>` (required): PascalCase enum variant name, e.g. `Go`,
  `Ruby`, `Swift`. Must not collide with existing variants in
  `big-code-analysis-ast/src/langs.rs` or `enums/src/languages.rs`.
- `<grammar-crate>=<version>` (required): the tree-sitter crate name
  and pinned version, e.g. `tree-sitter-ruby=0.23.1`. The version MUST
  be pinned with `=X.Y.Z` (project convention — see `AGENTS.md`).
  The Rust path is the crate name with hyphens replaced by underscores
  (e.g. crate `tree-sitter-c-sharp` → Rust path `tree_sitter_c_sharp`).
- `<file-ext>...` (optional): file extensions to associate with the
  language, e.g. `rb`. If omitted, infer from the lowercase lang name
  (e.g. `Go` → `go`).

If any required argument is missing, ask the user once before
continuing.

## Constraints

- **No commits.** This skill leaves the working tree dirty. Final
  review and commits are the user's responsibility.
- **No public-API breaks** in unrelated crates. The new language
  variant is itself a public-API addition (acceptable; minor bump);
  do not change other variants or trait signatures.
- **Pin the grammar version** with `=X.Y.Z` in the root `Cargo.toml`
  (`[workspace.dependencies]`) and in `enums/Cargo.toml`; the
  `big-code-analysis-ast` manifest inherits the pin with
  `workspace = true`. Never use a range without explicit user
  approval. `utils/check-excluded-manifests.py` (in `make pre-commit`)
  fails on a caret range in `enums/Cargo.toml`, and the
  `grammar_version_matches_cargo_toml_pin` test in
  `big-code-analysis-ast/src/langs.rs` fails when the `mk_langs!`
  version literal (Step 2c) disagrees with the root pin.
- **Cross-language parity.** All 13 metric trait impls
  (`Abc`, `Cognitive`, `Cyclomatic`, `Exit`, `Halstead`, `Loc`, `Mi`,
  `NArgs`, `Nom`, `Npa`, `Npm`, `Tokens`, `Wmc` — the set
  `src/metric_suite.rs` keys on a parser) must list the new
  `<Lang>Code` in a real impl, an `implement_metric_trait!`
  invocation, or — for Halstead — `impl_halstead_forwarding!`.
- **A role table with zero grandfathered debt.** Every language needs
  a `role_table!` in `big-code-analysis-ast/src/roles/<lang>.rs`
  (Step 3a). The three role gates in `make pre-commit` keep
  removal-only baselines, so a new language cannot add `pending`
  cells, unclaimed kinds, or bypass sites to them.
- **Worktree safety.** Run all work in the current worktree; the
  worktree rules in `AGENTS.md` apply.
- **Tooling.** Prefer symbol-level editing for `.rs` code when a
  code-intelligence tool is available, targeted `Edit` otherwise and
  for `.toml`/`.md`.

## Work in phases

Use the developer book and [task routes](../../../AGENTS.md#routes). Search historical lessons by
construct. For a new language complete every phase in order:

1. [Setup, code generation and registration](registration.md). Check the checkout and grammar first.
2. [AST implementation](ast.md), including documentation support, role coverage and alias audit.
3. [Metric implementations](metrics.md). Compile and test affected siblings before continuing.
4. [Language tests and documentation](tests.md). Verify exact values, anchors, parity and gates.
5. Review the whole addition, including untracked files. Use the [simplification](../simplify-rust/SKILL.md),
   [optimization](../rust-optimize/SKILL.md) and [test quality](../audit-tests/SKILL.md) checklists
   in a single review. Apply only in-scope corrections and repeat affected phase checks.
6. Follow [verification](../../../docs/development/validation.md), including `make bench-scaling` and
   `make chain-audit` for a new language. Review snapshots and report outstanding submodule changes;
   leave commits and publication to the user. Report pins, coverage, unsupported constructs, parity,
   checks, remaining manual steps and any missing evidence. Do not declare incomplete work finished.
