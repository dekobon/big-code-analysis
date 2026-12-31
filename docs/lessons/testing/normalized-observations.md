# 86. A test helper that normalizes the value under test blinds every caller at once

**Lesson:** In a test helper, normalise the **expectation**, never the
**observation** — the rule and the removal check are in
[`testing.md`](../../development/testing.md). Where a helper already
normalises, remove the normalisation and count the failures: none means
the dimension is untested, and a large number means you just recovered a
guard across the whole caller list for free.

Nothing in any individual test looks wrong. The assertion is still
specific, still compares real data, still fails on a real regression in
the dimensions that survive. The dimension normalised away simply stops
being tested anywhere, and the larger the caller list the more complete
the blindness.

**`check_ops` sorted both sides, so eighteen per-language tests could not
see a nondeterministic vocabulary** (#1091, PR #1093). The helper was
introduced sorting `operators_str` and `operands_str` — the values
returned by the code under test — alongside the expectations. `Ops`
vocabularies were built from `HashMap` keys, and Rust's `RandomState`
reseeds per map instance, so their order differed on every run and even
between two parses in one process. The consequence reached users: `bca
ops` printed byte-different output for an unchanged input on consecutive
invocations, with the connector glyphs moving so a different entry got
the closing `` `- `` each time. Every one of the eighteen callers parsed
real source and compared real vocabularies, and not one could observe it.

Note the order was *documented* as arbitrary, so the helper's sort
accommodated a sanctioned non-guarantee rather than hiding a stated
contract — which is exactly why it survived: nothing was being violated,
so nothing complained, and the property could never become a contract by
accident. The fix sorts in production and removes only the actual-side
sort. Reverting the production `sort_unstable` calls fails 20 of the 27
tests under `ops` and `output::dump_ops`.
