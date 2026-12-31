# 32. Source-grep regression tests are theater

**Lesson:** Never string-match the codebase's own source in a test. The
rule and its three ranked alternatives are in
[`testing.md`](../../development/testing.md) — construct a parseable
input and assert the parse-tree consequence; failing that, document the
contract at every production call site; failing that, design a
compile-time check (an exhaustive `match`, a `const`-evaluated
assertion).

The grep is brittle to cosmetic edits — comment wording, rustfmt reflow,
an `impl` header rename — and satisfied vacuously by adding the
identifier in an unrelated comment. If the contract is "predicate X
names variant Y", the production `matches!()` pattern already *is* the
contract; the grep asserts the same thing a reader can see, less
reliably.

**The `FunctionDefinition4` source-grep test** (#285, #302, `fe5bf6a`).
Because the pinned tree-sitter-mozcpp emits no input producing that
kind_id, a parse-and-assert test was impossible, so the fix read
`src/checker.rs` and `src/getter.rs` from disk and counted occurrences
inside each `impl` block. It passed code review and shipped. #302 showed
it was both fragile — a rustfmt pass joining two `impl` lines breaks the
block extraction — and vacuous: adding `// FunctionDefinition4` to one
block satisfies the count without wiring the variant. The remediation
deleted the test and added contract comments at the four production
sites citing #285 and listing the sister sites.

**The same shape over a Makefile** (#1826, PR #1838). A regex over the
`release-check` recipe grew, one reviewer bypass at a time, to read
past blank lines, comments and `ifeq` blocks, and still accepted the
audit inside `ifeq (1,0)` and could not see `.IGNORE: release-check`.
Each sharper pattern bought one case. Running the recipe against
stubbed tools replaced it, since GNU make is the only reader that says
what a recipe does.
