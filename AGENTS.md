# big-code-analysis

Rust workspace: published 2.x library, `bca`, `bca-web`, exact-pinned internal `big-code-analysis-ast`.
Default branch: `main`. Read implementation and tests first. Claude Code and OpenCode share this file.

## Working boundaries

- Check branch, revision and existing changes. Stay in the assigned checkout. Preserve unrelated
  and interrupted work. Never infer ownership from names, discard unexpected changes or remove or
  prune worktrees. External writes follow the
  [scratch rules](docs/conventions/repository.md#scratch).
- Plans, reviews, audits and dry runs report in chat. Keep fixes local. Staging, commits,
  integration, tracker changes and persistent memory writes require authorization. Publication
  (including submodule pushes and pull requests) requires explicit instruction. Omit credentials
  and private targets from artifacts.
- Keep small tasks local. Follow the [agent workflow](docs/development/agent-workflow.md) when
  authorized to delegate. Assign exclusive paths. Workers never delegate. On resume reconcile
  the [handoff](docs/development/agent-workflow.md#handoff).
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

Apply all matching rows once. A loaded skill counts as read. Reopen only missing or changed sections.
Search [lessons](docs/lessons/README.md) by cause.

| Before working on | Read |
| --- | --- |
| Architecture, dependency or ownership changes | [Ownership map](docs/architecture.md) and [architecture rules](docs/conventions/architecture.md) |
| Rust | [Rust conventions](docs/conventions/rust.md) |
| Metrics, language traits, role tables or anything under `big-code-analysis-ast/src/` | [Grammar dispatch](docs/development/grammar_dispatch.md) and [role module docs](big-code-analysis-ast/src/roles/mod.rs) |
| Documentation extraction or recognition | [Implementation architecture](docs/development/documentation_extraction.md#architecture) |
| Tests, fixtures, perturbations, feature gates | [Testing](docs/development/testing.md). Changed test gates: `make check-test-lang-gates-compare` with verified base. |
| CLI help or about | Run `cargo xtask`; inspect and include regenerated `man/` pages. No issue references in help. |
| `rustfmt-bail` finding or `macro_rules!` consolidation | [Formatting](docs/development/formatting.md) |
| Traversal, `Checker`, `Getter`, metric `compute` | [Complexity probes](docs/development/benchmarking.md#complexity-gate) and [validation](docs/development/validation.md) |
| Fuzzing | [Fuzzing guide](docs/development/fuzzing.md), running locally and definition of done |
| Thresholds, `bca.toml` or `.bca-baseline.toml` | [Contributor guide](CONTRIBUTING.md) “Metric baseline”, [freshness](docs/development/baseline_freshness.md), [threshold recipe](big-code-analysis-book/src/recipes/thresholds.md) |
| Bindings, `uv.lock`, ruff | [Contributor guide](CONTRIBUTING.md) “Python bindings” |
| New language or grammar bump | [add-lang](.claude/skills/add-lang/SKILL.md), [developer book](big-code-analysis-book/src/developers/). Regenerate enums, inspect aliases, check parity and corpus results, run final gate. |
| Versioned release notes | [Checklist](RELEASING.md), [entries](changes/README.md). Freeze source, review eligibility. `cargo xtask changes prepare <version>` writes receipt and notes. |
| Prose | [doc-author](.claude/skills/doc-author/SKILL.md), [writing conventions](docs/conventions/documentation.md). Keep `README.ja.md` in step with `README.md`. |
| Git operations, tracker, measurements or shell scripts | [Repository operations](docs/conventions/repository.md) |
| Review or audit | [Scope and reporting](docs/development/agent-workflow.md#scope). Default to local [review](.claude/skills/review/SKILL.md) for diffs and named commits. |

Keep grammar crates and the `tree-sitter` runtime pinned `=X.Y.Z` in root and excluded manifests.
Members inherit workspace pins. The `tree-sitter-language` shim stays caret-ranged. Isolate bumps.

## Verify implementation work

Read [validation](docs/development/validation.md) before editing. Run focused tests, refresh artifacts
and run triggered checks. Finish with `make verify` (`make pre-commit` for in-place fixes).
Require one `BCA_GATE: pass` on an unchanged candidate. Report failures, incomplete runs and skips.
Use canonical suppression names (`nexits`, never `exit`).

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
