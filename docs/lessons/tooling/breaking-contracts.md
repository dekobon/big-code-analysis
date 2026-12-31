# 72. A breaking change must sweep the encodings of the old contract, not just its name

**Lesson:** Changing a contract obligates a workspace-wide sweep for
everything that encodes the old one *incidentally*: the old literal
values (`.code(2)`), the old shapes (`<h2>` without attributes,
multi-value flag spellings, file-extension assumptions), and the doc
pages that copy-paste the old invocation. A rename-sweep on the flag or
symbol misses every one. **Expect the first sweep to miss instances** —
after each fix, re-grep with a pattern derived from what you just fixed,
not from the original symbol name.

One batch produced four independent instances:

**The exit-code remap left `.code(2)` pins in four test files** (#594,
`c9f73d68`). Moving clap usage errors from exit 2 to exit 1 invalidated
assertions in `cli_smoke.rs`, `exemptions.rs`, `include_exclude_arity.rs`,
and `vcs_jit.rs` that had pinned clap's default incidentally while
testing something else. Only the full workspace suite surfaced the set
(lesson 60).

**Fixtures encoded the silent-ignore contract** (#600, `1f13df11`).
Making `check --output` infer the format from the extension broke a SARIF
test writing to a `.json` path — tolerated when the extension was
ignored, rejected once it became meaningful. Distinguishing "fixture
encoded the old contract" from "fix regressed real behavior" was the
actual work.

**Bare-tag substring needles broke when headings gained attributes**
(#622, `8f9b35b5`). Tests matched `<h2>X</h2>` literally; adding `id=`
falsified every needle. The *negative* assertions were treacherous: a
"table omitted" caption embeds the same title after a `>`, so an
over-broad replacement still matched — each had to become a
text-plus-close (`>X</h2>`) match chosen per assertion.

**A book recipe shipped hard-failing, and the first sweep under-swept**
(#601, `c2b89e73`, `b8c060f8`). The `-I`/`-X` arity change turned the
space-separated spelling into a usage error. The recipe page used it
twice *and* carried prose describing the old greedy behavior; the first
review sweep fixed one code block and missed the second plus the prose,
which survived until a later wave re-grepped for the invocation *shape*
(`--include "a" "b"`) rather than the flag name.
