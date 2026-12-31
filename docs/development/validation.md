# Verifying a change

Contributors and agents use these steps for implementation work. For reviews follow the
[audit procedure](agent-workflow.md#audit). The [Makefile](../../Makefile) defines the commands;
[CONTRIBUTING.md](../../CONTRIBUTING.md) describes setup, stages and the fallback without
[Make](https://www.gnu.org/software/make/).

## Check the affected paths

Run `make worktree-setup` once per checkout and after interrupted setup. Verify the corpus and
binding environment. During development, use focused [nextest](https://nexte.st/) runs, such as
`cargo nextest run --workspace --all-features -E 'test(name)'`, or package tests and lints.
Confirm the selection runs the intended cases. Rebuild the binaries exercised by integration tests.
Workers report their revision, paths, checks and missing coverage to the coordinator.

## Prepare the integrated result

Review the combined diff, address findings and inspect generated changes before final verification.

- Anchor new [insta](https://insta.rs/) `assert_json_snapshot!` calls with inline expectations, an integer headline
  assertion or an `// expected:` derivation. Inspect `cargo insta test --review` results. Accept
  in bulk only for anchored, value-only shifts. Never refresh expectations to hide a failing test.
- For behavior changes to metrics, traversal or alterators, follow “Integration snapshots and the
  submodule” in [CONTRIBUTING.md](../../CONTRIBUTING.md). Review the corpus snapshots, record the
  updated gitlink and run `make role-coverage-observe` against that revision in the same change.
  Report pending commits or publication if unauthorized. Never push implicitly.
- Regenerate changed baseline records in either direction with `make self-scan-write-baseline-headroom`.
  Inspect the diff. Regenerate conflicts instead of merging baseline entries by hand.
- For help or about text run `cargo xtask` and include regenerated `man/` pages.
  `make manpages-check` verifies rendered output and index membership without editing the pages.
- Review the [change entries](../../changes/README.md) with `cargo xtask changes preview`.
  `make check-changes` checks entries and receipts. Use `cargo xtask changes validate --base <ref>`
  for historical integrity against a trusted revision.

## Select every applicable extra check

| Change | Check |
| --- | --- |
| AST traversal, `Checker`, `Getter`, metric `compute` | `make bench-scaling`; see [probe interpretation](benchmarking.md#complexity-gate) |
| Dependency or ownership changes | `make architecture` and `make architecture-test`; review [coverage limits](../decisions/architecture-tests.md) |
| Walk chain truncate/push bookkeeping | `make chain-audit`; see [chain audit](benchmarking.md#chain-audit) |
| `fuzz/` | `make fuzz-check`; report unavailable nightly or cargo-fuzz as skipped |
| Test `#[cfg(feature)]` gate | Verify the base first, then `make check-test-lang-gates-compare COMPARE_REF=origin/main` for that base. Report missing or stale refs. |
| Workflow or composite action | `make actionlint`; pass composite action files explicitly to actionlint |
| Instructions or hooks | `make check-agent-instructions` and `make plugin-test`; check that the runtime tests ran |

## Verify the final candidate

Keep the candidate fixed. Record the revision, index, working diff, untracked contents and submodule
state. Use `make verify` for [source-preserving validation](../decisions/source-preserving-validation.md).
It runs the local `make ci` checks on the current working files. For index-only or historical
review use a matching candidate or report the limitation. For repeated checks, follow the optional
cache procedure in [CONTRIBUTING.md](../../CONTRIBUTING.md). Use `make pre-commit` when in-place formatting
is appropriate. Avoid competing workspace builds. Capture both streams in a
[unique log](../conventions/repository.md#scratch). Read the single terminal
`BCA_GATE:` line. A missing or ambiguous verdict is incomplete. On failure inspect the named stage.
Report conditional skips separately even on success.

Compare contents afterward. During `make pre-commit`, [Ruff](https://docs.astral.sh/ruff/) can fix Python files.
Review any edits, repeat affected checks and obtain a passing gate on the unchanged result.
Stop and report unexpected edits or repeated drift. If Make is unavailable, use the contributor
fallback and name the omitted stages. Report the exact candidate, results, skips and residual risks.
