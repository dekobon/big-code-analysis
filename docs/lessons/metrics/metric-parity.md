# 11. The same metric across languages must agree on the same logical construct

**Lesson:** When adding or touching a metric implementation, write the
fixture in *every* affected language and assert the metrics agree on
logically equivalent code, modulo documented exceptions. One fixture per
language under a shared test — `cyclomatic_cross_language_parity` and
its siblings — is enough; it fails the moment a language drifts.
Per-language snapshots pin behaviour against that language's own
history and cannot detect that two languages disagree. Whenever a
"modified" or "alternative" metric variant is introduced to mask a
per-language quirk, audit the **standard** variant too: the variant
probably exists because the standard one is wrong, and the standard one
is what most consumers read.

Each implementation under `src/metrics/` is written against its own
grammar, not a shared specification. Every language's snapshots still
pass, because each was written against that language's own wrong output.
Lesson 6 covers per-language provenance; this covers cross-language
agreement, which even an externally-anchored single-language test cannot
catch.

**Rust counts wildcard `_ =>`; the C family does not count `default:`**
(#106, `a54b073`). `impl Cyclomatic for RustCode` matched every match
arm including the wildcard, while the equivalent `default:` in nine
C-family languages is intentionally uncounted. Two-branch
`match { 1 => …, _ => … }` reported CCN +2 where the equivalent `switch`
reported +1.

**Bash double-counts `case…esac`** (#107, `e668f14`). It matched
`CaseStatement` *and* `CaseItem`, incrementing for the wrapper and once
per arm, where every other language counts only arms. A 3-arm `case`
reported CCN 6 against C's 5. In both cases the modified-CCN variant
(`16cd610`) papered over the asymmetry and left standard CCN divergent.

**Parity tests found real divergences during fixture authoring** (#211
Bash `28aafd6`; #212 Python `d8ed3b5`; #228 exit `6de7d58`). `e2fbd2b`
wired the four parity tests this lesson prescribes. Bash's bare `*)`
contributed a decision no other language counted; Python's `match`/`case`
was an entire dispatch hole (`cyclomatic_max == 1`, `cognitive_max == 0`
— lesson 19 class); and a later sweep found Python, the JS family, Java,
and C++ all missed `throw`/`raise` as exits. Findings on day one of the
test landing, not latent debt years later.

**The rule extends across metrics, not just languages** (#451
`30a435ae`; #456 `7021f209`; #469 `51725a9f`; #473 `43c1086b`). Where
ABC and cyclomatic must agree on the same construct, reuse cyclomatic's
already-correct gate rather than re-deriving the predicate, and pin
`abc.conditions == cyclomatic() - 1` per space (not `cyclomatic_sum()`,
which carries a per-space base of 1). Excluding the switch `default`
arm from ABC took seven languages sharing one `Default` token, plus PHP
separately through two distinct kinds. See lesson 64 for the trap in
propagating such an exclusion.
