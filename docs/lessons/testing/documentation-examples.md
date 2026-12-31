# 29. Compile-test API doc samples by linking against a scratch crate, not `mdbook test`

**Lesson:** Treat API doc samples as production code under `cargo
check`. Use a scratch crate (or a `tests/` integration file with
`#[allow(dead_code)]`) that depends on the library via `path = "../"` and
compiles every sample against the local checkout. Run it before
committing book chapters and whenever a diff touches
`big-code-analysis-book/src/`. The cost is one scratch file; the
avoidance is reader-facing API typos.

`mdbook test` runs each fenced ```rust block as a doctest, but only
against the book's own `Cargo.toml` dependency list — it does not
resolve `use crate_under_test::…` against the local checkout. Typos,
wrong argument counts after a signature change, and silently-renamed
re-exports all sail through `mdbook build` and `mdbook test` until a
reader copies the sample and reports back.

**The "Using as a Library" chapter caught `LANG::JavaScript` before
publish** (#259, `8ee83ea`). Eight new pages carried samples driving
`get_function_spaces` / `analyze`. Writing them against rustdoc surfaced
one real typo — the variant is `Javascript` — and one outdated method
name. The samples were compiled in a scratch crate depending on the
library by path, fixed, then copied back. `mdbook test` alone would have
shipped the typo.
