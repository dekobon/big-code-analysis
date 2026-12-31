# 88. A text scan that does not lex the language measures noise

**Lesson:** A tool that reads source as text to produce a number must
model the language's lexical structure — strings, raw strings, comments,
**and char literals** — before it matches anything. Without that it does
not report a wrong number occasionally; it reports a confident, uniform,
plausible one every run, which is then quoted as fact. Give the scanner
its own tests, and pin **both** directions: the under-lex that misses
constructs and the over-lex that swallows them. **Do not try to buy the
distinction back with a sharper pattern.** Whether a quote opens or
closes a literal is *state*, and a regex sees only the characters around
it, so no lookbehind can separate the two cases.

The remedy for a wrong claim is normally "run the measurement" (lesson
84). That does not help here, because the measurement *was* run. When
the instrument is wrong, re-running it reproduces the same wrong answer,
and re-running it is exactly what a careful person does before quoting
it.

**A `=>` regex over raw Rust counted other languages' lambdas** (#1136).
The first hand-rolled probe (since replaced by `utils/check-rustfmt-bail.py`) matched match-arm headers by
regex, so every JS, C# and TypeScript fixture embedded in a Rust string
literal registered as a match arm. `src/metrics/nom.rs` reports **16**
arm lines to the raw regex and **0** once string spans are excluded; it
has no bailing arms at all. The over-counting script was committed to
the rule file, and the figures it produced were handed to the agent
implementing the fix as its starting scope — which is how a measurement
error becomes a plan to edit files that were never affected.

**The same scanner then hid what it was built to find.** Adding string
and comment spans left char literals unlexed, so a `b'"'` read as an
unpaired double quote and opened a span running to the next `"`
anywhere later in the file. `src/vcs/git/diff_parse.rs` probed 4 of its
15 arms. A gate whose entire purpose is to catch regions that *read as
clean* had, in its own implementation, a region that read as clean.
Nothing currently bailing was hidden, so no count moved: the blindness
was to future entries, which is the only thing a ratchet exists to
catch. The sibling `utils/check-snapshot-anchors.py` had the identical
gap (#1192), hiding every later `insta::assert_json_snapshot!` behind a
`b'"'`. Lifting the fix's `char_literal_end()` closed both; it must
return `None` for a lifetime, since `'a` has no closing quote and
reading it as a literal swallows the file the other way.

**The third gate in the family, and the proof no pattern would have
done** (#1219, PR #1221). `utils/check-diagnostic-prefix.py` matched
raw-string opens by regex, so three shapes opened a span hiding every
later severity literal: `let p = "dir/r";`, where an ordinary string's
closing quote follows an `r`, and an unterminated `r"` in a trailing
`//` or a `/* … */` comment, which a scanner skipping only whole-line
comments cannot see. The first settles the approach: `/` is a
legitimate raw-open context, so the character before `r` carries no
information; what differs is that the `"` **closes** a literal.
Stripping comments first fails too, since `"http://x"` truncates
mid-literal, and finding where a comment starts needs to know whether
you are inside a string, which is the lexer. All three were latent:
both scanners gave identical output over all 559 tracked Rust files.

**Porting a lexer without porting the shape that makes its tests
discriminate** (#1219). The port's lifetime fixture used an *even* number
of lifetimes, so a greedy `char_literal_end` pairs them off, every bogus
span closes before the offender, and the test passes against the exact
bug it names. The donor's suite had recorded that trap — "Three
lifetimes, not two, and a real char literal after the call" — and the
copy dropped it. When you lift a scanner, lift its fixtures' arithmetic,
not just its assertions.

**An `rg` for one operand order inventories one operand order**
(#1747). `rg 'suppress\(cyclomatic, halstead\)'` counted 34 markers
and the fix removed 34; four spelled `(halstead, cyclomatic)`,
`(halstead)` and `(halstead, cyclomatic, abc)` survived as a second
encoding of the policy the new path entry replaced. Grep the metric
name (`suppress\([^)]*\bcyclomatic`), not the canonical spelling; the
same batch's `§B2` relabel would have missed two bare `B2` (#1730).
