# 108. A two-sided comparison that drops what one side lacks reports absence as agreement, or as a default

**Lesson:** When diffing two structures, decide for every path what a
one-sided value means before comparing anything, and give that answer
its own output: an added or removed row, never a comparison against a
default and never silence. Walk the union of both sides' keys, and
treat a missing or non-object side as an empty object so every path
under it is still classified. The two wrong shapes are an
`unwrap_or(0)` on the absent side, which turns absence into movement
(cf. lesson 71), and a `let (Some(a), Some(b)) = … else { return }`
guard, which turns it into agreement. Both produce a clean-looking
result.

Same-shaped sides are the normal case and the only one the fixtures
exercise; a mismatched pair — two captures with different `--metrics`
sets, two versions whose emitters differ — is a user's situation, not
a test's. The first shape over-reports with numbers that look like
real movement; the second under-reports, which no output can show.

**`bca diff` listed every leaf of an absent family as `0 → n`**
(#1623). Two captures with different `--metrics` sets printed 17
phantom rows for a one-function file, `mi.original 0 → 124.69` among
them reading as an improvement, and the magnitude filter hid only the
leaves that were zero anyway. The fix's first draft kept `main`'s
both-present guard and object-only recursion, so a side whose
`metrics` was not an object, and a scalar facing an object, still
vanished; the per-issue reviewers, not the author's tests, found both.
`collect_leaves` now classifies each path (`LeafValues::classify`)
over `union_keys` before descending, `presence_rows` renders the
one-sided ones, and `non_object_side_makes_every_leaf_one_sided` pins
the scalar case.
