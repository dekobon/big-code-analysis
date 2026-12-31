# 25. Crate-root `pub use module::*` silently leaks every newly-`pub` sub-module item

**Lesson:** Replace crate-root globs with explicit
`pub use module::{X, Y, Z};` before stabilising anything that depends on
the API surface (a `prelude`, a `cargo-public-api` baseline, a
`STABILITY.md`). Internal callers reaching previously-leaked items have
to be re-routed via `pub(crate) use` or fully-qualified paths — surface
that drift in the same change, not as a chase later. Do not add a new
`pub use module::*` to `lib.rs` once it has been curated.

A glob makes every `pub` item in the submodule part of the published
API, whether intended or not. Reviewers cannot see what the line exports
without enumerating the file: internal CLI helpers, test-only types, and
trait methods bumped to `pub` for one call site all become
SemVer-relevant. The leak is invisible until someone removes the glob and
watches the curated list grow.

**Seventeen globs in `src/lib.rs` hid accidentally-public items** (#255,
`bab3da9`). Replacing them revealed several items the crate's own
internals reached at `crate::X` paths, working only because the glob made
them `pub` at the root. Tightening required adding `pub(crate) use`
lines for `metrics_inner`, `Search`, `check_func_space`, and the
per-metric type tags — all public-by-accident, with nothing but the glob
making it look deliberate.
