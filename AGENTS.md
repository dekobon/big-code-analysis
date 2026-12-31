# big-code-analysis

This Rust workspace publishes a 2.x library, `bca` and `bca-web`. The internal
`big-code-analysis-ast` dependency has an exact version pin. The default branch is `main`.
Read the implementation and tests first. This is the shared instruction file for Claude Code and
OpenCode. Keep project policy here and in the linked guides. A personal `CLAUDE.local.md` needs
`@AGENTS.md` to include these instructions.

## Working boundaries

- Work only in the assigned checkout. Check branch, revision and existing changes. Preserve unrelated
  work and interrupted attempts. Never infer ownership from a name, discard unexpected changes,
  remove or prune worktrees, or switch to another checkout. Write outside the tree only under the
  [scratch rules](docs/conventions/repository.md#scratch).
- Respect the requested scope. Plans, reviews, audits and dry runs report in the conversation.
  Keep fixes local. Staging, commits, integration, tracker changes and persistent memory writes
  require authorization for those actions. Publication (including submodule pushes and pull
  requests) always requires explicit instruction. Keep private targets and credentials out of artifacts.
- Keep small tasks local. Delegate only when authorized, with explicit ownership. Workers never
  delegate. Follow the [agent workflow](docs/development/agent-workflow.md) before delegation.
  Reconcile the [handoff](docs/development/agent-workflow.md#handoff) before resuming interrupted work.
- Protect [stable public interfaces](STABILITY.md). Enumerate callers before signature changes.
  Add a [change entry](changes/README.md) with each user-visible change. Use
  `cargo xtask changes new <slug> <category> <text>` and check `cargo xtask changes preview`.
  Only release preparation edits `CHANGELOG.md`.
  Mark source breaks **(breaking)** and defer them to the next major.
- Fix mirrored language defects across affected siblings. Dump each grammar's construct. Prove
  regression tests fail before the fix and cover each affected language. Never rewrite a test file
  to add one test. Never loosen expectations to get a pass.
- Prefer `pub(crate)` unless re-exported. Wrap interchangeable identifiers in newtypes. Identifier
  paths use `to_str()` with an error, never `to_string_lossy()`. No production `unwrap`, `panic!`
  or `assert!`. Reserve `expect` for documented unreachable invariants. Anchor new snapshots.

<a name="routes"></a>

## Load by task {#routes}

Apply all matching rows. Read the relevant sections once. Search [engineering lessons](docs/lessons/README.md)
by failure mechanism. Use the [skill catalog](docs/development/agent-workflow.md) for specific workflows.

| Before working on | Read |
| --- | --- |
| Rust | [Rust conventions](docs/conventions/rust.md) |
| Metrics, language traits, role tables or anything under `big-code-analysis-ast/src/` | [Grammar dispatch](docs/development/grammar_dispatch.md) and [role module docs](big-code-analysis-ast/src/roles/mod.rs) |
| Documentation extraction or recognition | [Implementation architecture](docs/development/documentation_extraction.md#architecture) |
| Tests, fixtures, perturbations or feature gates | Relevant [testing guide](docs/development/testing.md) sections. For changed test gates run `make check-test-lang-gates-compare` with a verified base. |
| CLI help or about text | Run `cargo xtask`, inspect and include the regenerated `man/` pages. Keep issue references out of help. |
| `rustfmt-bail` finding or `macro_rules!` consolidation | [Formatting](docs/development/formatting.md) |
| Traversal, `Checker`, `Getter`, metric `compute` | [Complexity probes](docs/development/benchmarking.md#complexity-gate) and [validation](docs/development/validation.md) |
| Fuzzing | [Fuzzing guide](docs/development/fuzzing.md), running locally and definition of done |
| Thresholds, `bca.toml` or `.bca-baseline.toml` | [Contributor guide](CONTRIBUTING.md) “Metric baseline”, [freshness](docs/development/baseline_freshness.md), [threshold recipe](big-code-analysis-book/src/recipes/thresholds.md) |
| Bindings, `uv.lock`, ruff | [Contributor guide](CONTRIBUTING.md) “Python bindings” |
| Language addition or grammar bump | [add-lang](.claude/skills/add-lang/SKILL.md) and [developer book](big-code-analysis-book/src/developers/). Regenerate enums, inspect aliases, check parity and corpus results, then run the final gate. |
| Release notes for a version | [Release checklist](RELEASING.md) and [entry guide](changes/README.md). Freeze the source, review eligibility, then `cargo xtask changes prepare <version>` writes both receipt and notes. Stop before commit unless authorized. |
| Prose | [doc-author](.claude/skills/doc-author/SKILL.md), [writing conventions](docs/conventions/documentation.md). Keep `README.ja.md` in step with `README.md`. |
| Git operations, tracker, measurements or shell scripts | [Repository operations](docs/conventions/repository.md) |
| Review or audit | [Scope and reporting](docs/development/agent-workflow.md#scope). For diffs and named commits use the project [review](.claude/skills/review/SKILL.md) unless the user specifies another workflow. |

Keep grammar crates and the `tree-sitter` runtime pinned `=X.Y.Z` in root and excluded manifests.
Members inherit workspace pins. The `tree-sitter-language` shim stays caret-ranged. Isolate bumps.

## Verify implementation work

Follow [validation](docs/development/validation.md) before editing. Run focused tests during
implementation, refresh required artifacts and run triggered extra checks. Use `make verify` on
the integrated working candidate. Use `make pre-commit` when in-place fixes are appropriate.
Require a single `BCA_GATE: pass` on an unchanged candidate. Report
failures, incomplete runs and skipped stages. Use canonical suppression names (`nexits`, never `exit`).
Hook feedback and `make self-scan` follow this policy.

## Responding to bca metric feedback

**Responding to `bca` metric feedback.** A threshold violation is a
reason to review readability, not proof of a defect. Improve the code
where that helps the current task; lowering a score is not itself a goal.

- **Do not game the metric.** Do not extract a helper that exists only
  to move complexity off one function, split a cohesive function at an
  arbitrary line, collapse readable branches into a dense expression,
  or inline/obfuscate logic to dodge the count. These lower the
  per-function score without necessarily improving readability.
  New helpers also add names and interfaces that readers must understand.
- **Refactor only when it truly clarifies.** A good split has a name
  that means something and a boundary a reader would have drawn anyway.
  If you cannot name the extracted piece without inventing a
  `foo_part2`, reconsider the split.
- **When the complexity is essential, suppress with a reason.** Some
  functions are clearest left whole, such as a
  dispatch `match`, a hand-rolled parser table, an exhaustive state
  machine. For these, do not contort the code: add a suppression marker
  with the rationale on the same line:
  `// bca: suppress(cognitive) -- exhaustive opcode dispatch`.
  A clear function with an honest marker is better than a
  "compliant" tangle.
- **Keep the fix within the task.** Review findings relevant to the
  current change. Findings may concern other functions or the whole
  file; mention unrelated findings without expanding the edit.

Attribute a score before sizing a fix: Rust's `?` feeds cyclomatic and
nexits, string literals feed halstead, inline tests feed file `sloc`.
Size any new helper against every gated metric, reading the live
`bca.toml` for the limits.

## Tone

Criticism is welcome: point out mistakes, suggest better approaches,
cite relevant standards. Be skeptical and concise.
