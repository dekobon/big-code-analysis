# 71. Invalid input that collapses into the "not provided" branch fails as success

**Lesson:** At an input boundary, a parse failure must be an error value,
never the absent-value default. If a resolver returns `Option`, reserve
`None` for "not provided" and propagate present-but-invalid as `Result`
— or terminate with a message naming the bad input **and the valid set**.
The smell to grep for: a `FromStr` or lookup whose `Err`/miss is mapped
to `None`, `unwrap_or_default()`, or a filter that quietly matches
nothing.

Downstream code takes the default path, produces plausible-looking
(often empty) output, and exits 0 — the user's typo is rewarded with
success. This is the input-boundary sibling of lesson 19: there the
dispatch arm is missing; here the error value is erased at the boundary
before any arm is reached.

**`--language-type klingon` was silently ignored, and the forced-language
use case produced empty success** (#595, `ba14e9f9`). `resolve_language`
tried an extension-table lookup and returned `None` on a miss — the same
`None` that means "flag omitted, infer per file". So the walk fell back
to per-extension inference as if the flag were never given, and in the
flag's *core* use case — forcing a language onto files whose extension
cannot resolve — those files hit the skip-unrecognized guard and
vanished: no analysis, no error, exit 0. The fix resolves through the
enum's `FromStr` with an extension fallback, and a value matching
neither is a hard `die` listing the valid languages.
