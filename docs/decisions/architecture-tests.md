# Check specific dependency boundaries

Run `make architecture` and `make architecture-test` for dependency changes. The
[workspace check](../../utils/architecture.py) reads [Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html).
It checks direct normal and build dependencies by package name, including optional and
target-specific declarations. Development dependencies and transitive external packages are
outside its scope. Adding or removing a member requires updating the inventory.

The same check scans selected Rust modules and their children, including inline tests. It
flags `git` and `gix` in scoring, terminal output in metrics, spaces and operator analysis,
and direct `exit` or `die` calls in CLI discovery and dispatch. The scan ignores comments
and literals. It checks spelling, so review aliases, indirect calls and macro expansions
separately. A local identifier with a reserved spelling can also trigger the check.

Use the [ownership map](../architecture.md) to select forbidden dependencies. Check workspace
package edges separately from [AST module layering](../../utils/check-layering.py) and
[grammar dispatch](../development/grammar_dispatch.md). Package checks cannot see a call through
a re-export or a consumer reading the wrong field. Exercise those decisions with behavior tests.

A general ban on module cycles would reject intentional relationships between nodes and
classifiers described in the [documentation architecture](../development/documentation_extraction.md#architecture).
Prefer rules that identify the owner and the dependency that crossed its boundary. For each
rule, check that its source selection is nonempty and that an isolated violation fails.
Review aliases, conditional dependencies and exemptions when changing selectors.
