# Architecture and ownership

Use this map to find the owner of a change. The arrows show direct production dependencies
between workspace crates. The [workspace manifest](../Cargo.toml) defines the build and feature sets.

```text
big-code-analysis-cli ─┐
big-code-analysis-web ─┼─> big-code-analysis ─> big-code-analysis-ast
big-code-analysis-py  ─┘
```

The [benchmark harness](../big-code-analysis-bench/Cargo.toml) consumes both libraries.
[xtask](../xtask/Cargo.toml) reads CLI and web command definitions to generate manual pages.
Both are contributor tools. The root library exposes the [stable API](../STABILITY.md),
including selected [AST exports](../src/lib.rs). The AST crate owns the
[Tree-sitter](https://tree-sitter.github.io/tree-sitter/) grammars. Each root language feature
forwards to its counterpart in the exact-pinned AST dependency.

## From source to a report

1. The caller supplies bytes and a language through `Source`, or uses the file helpers.
   [File readers](../big-code-analysis-ast/src/tools/file_io.rs) use the same
   [normalization](../big-code-analysis-ast/src/tools.rs) as in-memory inputs.
   A skipped file and a failed read have distinct outcomes in the classified API.
2. [Ast](../src/spaces/ast.rs) lets a caller reuse a parse. [Roles](../big-code-analysis-ast/src/roles/mod.rs)
   classify constructs. The [metric walk](../src/spaces/compute.rs) decides what to count and when
   to combine results. The [documentation layers](development/documentation_extraction.md#architecture)
   share recognition with line counting and account for work during extraction.
3. The [catalog](../src/metric_catalog.rs) defines scalar names, scopes, direction and scale.
   [Threshold](../src/metric_catalog/threshold.rs) validates limits and evaluates measurements.
   [Extractors](../src/metric_catalog/scalar.rs) pair the CLI's native measurements with
   Python dictionary paths. For example, `nargs` includes parameters of lambdas folded
   into the current space. Closures with their own space contribute only to the subtree total.
4. [Wire types](../src/wire.rs) define serialized analysis results. Some compute types expose
   `to_wire()` for compatibility. [Output writers](../src/output/mod.rs) own report formats.
   [History analysis](../src/vcs/mod.rs) provides a separate path from Git history to scores,
   rankings and optional enrichment of source metrics. Web and Python share the
   [ranked report projection](../src/wire/vcs.rs). Each chooses its own default limit and
   decides how to report paths that cannot be represented in UTF-8.

## Execution boundaries

The [CLI](../big-code-analysis-cli/src/commands.rs) prepares an [action](../big-code-analysis-cli/src/operation.rs)
with the collectors it needs. `FileOutput` selects a text tree, a per-file document or an
aggregate sender. Metrics and operator trees use separate channel types. The command drains
aggregate file results after workers join. The bounded
`diff --since` channel has a concurrent collector so workers can always make progress.
[Discovery](../big-code-analysis-cli/src/walk.rs) resolves file lists.
The [runner](../src/concurrent_files.rs) dispatches files and joins workers. Its public callback
returns an I/O result. The runner prints per-file errors and suppresses broken pipes. The CLI
also tracks [walk failures](../big-code-analysis-cli/src/lib.rs) separately from
[threshold outcomes](../big-code-analysis-cli/src/commands/check/outcome.rs). The first failing
stage determines the summary: traversal, reading, analysis, then writing. During `diff --since`,
errors return to the [command](../big-code-analysis-cli/src/commands/diff_cmd.rs) so its
temporary directory drops before process exit.
The [web adapter](../big-code-analysis-web/src/web/server/routing.rs) derives HTTP routing and
the discovery index from one declaration, and
the [Python adapter](../big-code-analysis-py/src/lib.rs) owns Python objects and exceptions.

See the [extension rules](conventions/architecture.md) and the decisions on
[boundaries](decisions/architecture-boundaries.md) and [checks](decisions/architecture-tests.md).
