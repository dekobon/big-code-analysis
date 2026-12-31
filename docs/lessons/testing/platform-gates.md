# 40. `#[cfg(unix)] { … }` inside a test body silently passes on other targets

**Lesson:** Gate the entire `fn`, never an inner block — the rule and its
inverse trap are in
[`testing.md`](../../development/testing.md). An inner-block `#[cfg]`
compiles to an empty body off-target, and an empty `#[test]` is a
*passing* test: the harness reports green with zero assertions run. The
function-level form hides the test instead.

**`from_internal_preserves_byte_uniqueness_for_distinct_non_utf8_paths`**
(`big-code-analysis-py/src/batch.rs`; caught in a draft prepared for
`515e840`, never reached `main`). The audit-tests pass on the
`analyze_batch` work caught the draft wrapping its entire body in
`#[cfg(unix)] { … }`. On Linux it exercised the byte-uniqueness contract
for non-UTF-8 paths; on Windows it would have compiled to an empty
function reported as passing, with zero coverage of the dedup invariant.

**The dual failure mode: a fixture baking in one platform's spelling
fails *spuriously* off-target** (#920 follow-up).
`test_conftest_helpers.py` fabricated `debug/bca` and `release/bca` to
exercise the CLI-locator helper, but `_locate_workspace_binary` appends
the platform executable suffix. On `windows-latest` the locator looked
for `bca.exe`, matched nothing, and two assertions failed — while Linux
and macOS were green because the suffix is empty there. Invisible to
every non-Windows runner and to local `make pre-commit`.
