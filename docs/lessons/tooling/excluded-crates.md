# 15. Workspace-excluded crates drift outside every workspace-scoped gate

**Lesson:** Any crate in `[workspace].exclude` needs an explicit
lint/check target that does **not** go through `--workspace`. That gate
must be (a) invoked from every place the workspace gates are — the local
`make` aggregate, the pre-commit hooks, and CI; (b) carrying the same
`RUSTFLAGS="-D warnings"` posture so local and CI behave alike; and (c)
ideally backed by a sabotage test in CI, so if the recipe ever stops
failing on warnings, that test fires. Add the gate the moment you add
the exclusion.

**And sweep the crate's *output*, not just its source.** An excluded
crate that emits code into the workspace — `enums/templates/rust.rs`
generates every `src/languages/language_*.rs` — is protected from the
workspace gate while its emitted code is not. Grep `enums/templates/`
and `generate-grammars/` for any pattern a cleanup pass removes.

The exclusion is intentional: the `enums/` codegen binary ships nowhere,
so running pedantic clippy and per-PR tests against it is waste. The
foot-gun is that *every* gate following the workspace boundary silently
skips it — `cargo check/clippy/test --workspace`, the per-PR `lint` and
`test` CI jobs, `make pre-commit`'s cargo trio, and the pre-commit
clippy/test hooks.

**`unused_imports` in `enums/src/lib.rs` sat for the entire fork** (#162,
fix `157d20f`). `pub use crate::macros::*;` could not re-export
`macro_rules!` definitions — macros use a separate namespace and none
carried `#[macro_export]` — so rustc warned on every build of the codegen
binary, invisible to every gate. Only a manual one-shot check found it.
The fix (#164, `d6c96e5`) added an `enums-check` target running
`RUSTFLAGS="-D warnings" cargo check --manifest-path enums/Cargo.toml
--all-targets --locked`, wired into `make pre-commit` / `make ci` / `make
lint`, the CI `lint` job twice, and the pre-commit hook set. The CI job
also injects a known warning, asserts the gate exits non-zero, and
restores the file — pinning the gate's *effectiveness*, not just its
existence.

**A cleanup buys exactly one regeneration cycle if it skips the
template** (#158 batch 1, `a59a0e9`; formerly lesson 17). Rewriting ~254
`#[inline(always)]` attributes to `#[inline]` across the language modules
touched three attribute strings that live in `enums/templates/rust.rs`
(`impl From<u16>`, `impl PartialEq<u16>`). Left alone, the next
`recreate-grammars.sh` run would have re-emitted them and silently
undone the cleanup. The template owns the long-term posture; the
generated artifact is downstream of it.

Lesson 51 covers the complementary gap: an excluded crate also needs a
per-crate **test** recipe, because `--workspace` never exercises its
runtime dispatch either.
