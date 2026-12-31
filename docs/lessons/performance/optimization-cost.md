# 92. An optimization's rationale can encode the waste it optimizes for

**Lesson:** When a collection is pre-sized to its input, ask whether it
needs to reach that size before optimizing for it — a reserve is
evidence that somebody measured the final size, never evidence the
growth was necessary. And attribute a resource peak by bisecting the
run: one metric at a time, one output destination at a time, one worker
count at a time. Reading the code ranks hypotheses it cannot
discriminate, because every allocation you suspect really is there.

A leak stated as a steady state stops looking like a leak. The sentence
justifying the reserve asserts the growth as a fact, so review checks
the arithmetic — is `descendant_count` the right size? — rather than the
premise, and the premise is the bug. Nothing else flags it either: the
retained entries are dead, so no metric value, snapshot, or exit status
moves whether they are freed or kept.

**The nesting map's reserve was sized to the leak it should have
prevented** (#1069, fixed in #1375 / PR #1377). `NestingMap` carries one
`Nesting` per node id, seeded by the parent, read by the node's own
`Cognitive::compute`, and read a last time when its children are seeded
— but never removed. The two shapes that skip that last read are the
ones the fix has to handle separately: a leaf returned early on
`children.is_empty()`, and an `exclude_tests`-pruned node reached
neither `compute` nor propagation, so freeing in the last reader means
dropping the leaf bail-out and adding a removal on the prune arm.
Issue #1069 measured that the map "converges on one entry per
visited node", and reserved `descendant_count()` up front to skip the
doubling chain, which is a real speedup for a growth that should not
have existed. On a 28 MB generated tree-sitter `parser.c` that was
540 MB of a 1,265 MB peak. Freeing each slot in its last reader leaves
the live set bounded by the traversal stack: 735 MB, and 3.3 s against
5.1 s.

**Every suspect the issue named turned out to be secondary** (#1375).
It listed the per-file working set, the `OrderedStdout` reorder buffer,
and glibc arena retention — none of them wrong to suspect, and the last
demonstrably real, since `MALLOC_ARENA_MAX=1` did lower the peak to
3.4 GB. None was the dominant term, and code reading could not say so,
because every allocation on the list is genuinely there. Selection
could: `dump` (parse only) measured 722 MB and every non-cognitive
metric 723–725 MB against cognitive's 1,264 MB, `--output-dir` came
within a megabyte of stdout — 1,266 against 1,265 MB, ruling out both
the wire clone and the reorder buffer — and `bca check`, which has no
reorder buffer at all, still peaked at 4.5 GB on the same tree.
