# Changing Rust code

For a [Rust](https://www.rust-lang.org/) change, start with “Project conventions” in
[CONTRIBUTING.md](../../CONTRIBUTING.md). Check the workspace minimum compiler and the affected
package's feature combinations. Enumerate callers and re-exports before changing signatures.
Check the relevant [stability contract](../../STABILITY.md) for public behavior.

Use typed errors and propagate failures with `?`. No `unsafe` outside the documented binding
exception in `big-code-analysis-py/src/node.rs`. Outside tests, forbid `unwrap`, `panic!` and `assert!`.
The only permitted `expect` documents a provably unreachable failure in its message.
Wrap domain identifiers in newtypes where primitive arguments could be swapped.
Use `display()` for logs only.
Use `src/diag.rs` and `big-code-analysis-cli/src/diag.rs` for diagnostics. Add comments only
for non-obvious reasons. Keep issue references out of CLI help and its source doc comments.

For improvements, identify the specific cost or maintenance problem first. Check existing helpers,
ownership, feature gates, generated sources and downstream use. Prefer the smallest change that
clarifies behavior. Preserve public types, wire formats, error paths and metric results. Avoid
speculative dependencies and abstractions. Verify output against the original implementation and
run affected tests. Follow [validation](../development/validation.md) for the integrated result.
