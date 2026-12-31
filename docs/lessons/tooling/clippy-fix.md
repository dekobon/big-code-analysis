# 18. `cargo clippy --fix` is one lint at a time

**Lesson:** After every `cargo clippy --fix` pass — especially with
`-W <single lint>` scoping the rewrite — re-run the full project gate in
**both** `--all-features` and default-features flavours before
committing. `cargo clippy --workspace --all-targets -- -D warnings` is
the load-bearing verification. Treat `--fix` as a proposal generator,
not a verification.

`--fix` runs the borrow checker once, applies the suggestion for the
warned lint, and exits. It never re-runs the full default lint set
against the rewritten code, so an auto-applied fix can satisfy its
target while introducing a different lint the `-D warnings` gate cares
about.

**#158 batch 1 (`a59a0e9`)** ran `--fix -W clippy::implicit_clone` over
`path_min.drain(..).map(|p| p.to_path_buf()).collect()` in `guess_file`.
The rewrite to `.clone()` satisfied `implicit_clone` and made
`clippy::map_clone` fire on the same line, because `.map(|p| p.clone())`
is redundant with `.cloned()`. The `--all-features` gate — the only one
re-run — missed it, since `map_clone` was default-feature scoped on that
clippy version. The next default-features CI tick would have failed the
build.
