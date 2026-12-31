# 56. A similarity hash must exclude the dimension it claims to be insensitive to

**Lesson:** A near-duplicate digest is defined as much by what it drops
as by what it keeps. Enumerate every transformation the match is
supposed to survive — whitespace, the symbol's own name, ordering — and
prove the digest is invariant under each one with a test that actually
applies that transformation. A test hashing two unrelated strings and
checking they differ does not prove insensitivity; only a
before/after-the-edit pair does.

**The fuzzy-baseline body hash matched everything *except* a rename,
which was its entire reason to exist** (#377).
`--baseline-fuzzy-match` keeps a renamed-but-unchanged function covered
by hashing its body instead of keying on the now-changed qualified
symbol. The first implementation hashed the full source span — but the
**declaration line carrying the name is inside that span**, so
`fn classify(…)` and `fn categorize(…)` produced different digests and
the rename still surfaced as `[new]`. The headline feature was a no-op
for its headline use case. Only the integration test
`fuzzy_match_covers_renamed_function` caught it; every unit test of the
hash passed, because none of them renamed anything. The fix elides
whole-word occurrences of the function's own bare name before hashing.

**The converse holds for a cache key: it should be sensitive to more
than its consumer reads, never less** (#1425, whole-branch review). The
VCS cache's diff-config fingerprint hashes a driver's `binary` and
`textconv` as written, although gix-diff's blob pipeline folds them
(`is_binary && binary_to_text_command.is_none()`), so `binary = true`
under a textconv reads as text and an edit between the two changes no
churn. The review proposed hashing the four classes the pipeline
distinguishes, and that version was briefly on the branch; it was
reverted. The fold is a private reading inside a caret-ranged
dependency, so reproducing it couples the key to code a minor gix bump
may change, and the two errors are not symmetric: a key finer than the
consumer costs one cold walk, a coarser one serves stale churn until
`--clear-cache`. `binary_tag` hashes the raw `Option<bool>`, and the
digest test steps `binary` under a textconv and asserts the two digests
differ. A near-duplicate digest must drop exactly the dimensions its
match ignores; an invalidation key may keep any of them.
