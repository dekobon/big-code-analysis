# 1. Trait implementations are not metric implementations

**Lesson:** When adding a language, audit which metrics genuinely do not
apply (`wmc`/`npa`/`npm` for non-class languages, `nargs` for languages
without formal parameters) and which were merely deferred. A new entry
in `implement_metric_trait!(Cognitive, ...)` — or any of the seven
metric-trait no-op blocks — must be a deliberate decision carrying a
one-line justification, not a leftover from scaffolding. Add a positive
test that exercises non-trivial control flow and asserts a **non-zero**
value before declaring the language done.

Routing a language through the default no-op macro in `src/macros.rs`
satisfies the type system and silently emits zero for every input.
There is no compile-time signal, no runtime warning, and the suite
passes because zero is a valid metric value, not a sentinel for
"unimplemented". Genuine no-ops must stay (`PreprocCode`,
`CcommentCode`, `wmc`/`npa`/`npm` for classless languages) — they just
cannot be the default for a newly-added language.

**Bash Cognitive / Exit / ABC silently zero for every script** (#71,
`d2be869`). Every Bash file in every report read `0` on those columns
regardless of script complexity, and Maintainability Index ranked Bash
as artificially clean. The fix needed real implementations plus a
breaking signature change to `Exit::compute` (now `code: &[u8]`, because
Bash parses `return` and `exit` as ordinary `Bash::Command` nodes
discriminated by source text, not node kind).

**Audit (#188).** The full default-impl matrix is now documented at each
`implement_metric_trait!` invocation site. Every (language, metric) pair
is classified as a *real default* (a comment gives the reason) or a
*placeholder* (a comment cites the follow-up issue and a smoke test pins
the current 0 so the assertion fires when the real impl lands). Note the
bracketed-trait arms (`[Tokens]`, `[Nom]`, `[NArgs]`, `[Mi]`) are *not*
no-ops — they inherit a working trait default; only the named-trait arms
(`Abc`, `Cognitive`, `Halstead`, …) emit silent-zero bodies (#207).
