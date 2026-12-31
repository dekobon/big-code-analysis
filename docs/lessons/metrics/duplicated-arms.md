# 51. Hand-rolled match arms drift from their enum list without an integration coverage guard

**Lesson:** Any hand-rolled dispatch macro emitting one match arm per
enum variant — `mk_get_language!`, `mk_action!`-style routers, manually
typed `From<X> for Y` impls — needs a sibling integration test walking
every variant and pinning the result to a **directly imported**
reference. Compare against the import, not the macro under test, or the
test is tautological. Pair the per-variant tests with a variant-count
guard (`Lang::into_enum_iter().count() == EXPECTED_VARIANT_COUNT`) so
adding a variant without extending the test trips it. Workspace-excluded
crates need this wired into a per-crate recipe in `make pre-commit` /
`make ci`, mirroring `enums-check` from lesson 15 — `--workspace` does
not touch them.

Correspondence-by-convention has no compile-time tie: a typo in one
arm's backing crate, a missing arm for a new variant, or a copy-paste
resolving `Cpp` to `tree_sitter_mozjs` all type-check and ship silently.

**Dropping the unused capture fixed the lie; the dispatch table still had
no coverage** (#344 fix `0b417f2`; coverage added in #350, `0f16162`).
Lesson 49 traces #344 to `mk_langs!` capturing `(Cpp, tree_sitter_cpp)`
while the hand-written match resolved `Cpp` to mozcpp. Dropping the
capture eliminated the *lie* but left all 21 arms untested, in a crate
with no `tests/` directory that `cargo test --workspace` never reaches —
so the only signal would be a runtime panic reaching a caller. #350
added `enums/tests/dispatch.rs` with a per-variant
`lang_<variant>_resolves_to_<crate>` test comparing against a directly
imported `LANGUAGE`, plus the count guard. Test-via-revert: swapping the
`Cpp` arm to `tree_sitter_mozjs` fails `lang_cpp_resolves_to_mozcpp`.
