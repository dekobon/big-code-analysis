# 90. Re-reading a single-consumption source yields empty, not an error

**Lesson:** Before re-deriving a value from its source instead of
threading it through, check whether the source can be read twice. A
consumable source — stdin, a drained iterator, a channel — answers a
second read with *nothing*, not with an error, so the downstream
consumer sees a plausible empty collection and every result built on it
is silently wrong. Thread the materialized value out of the stage that
consumed the source; and if a comment defends the re-read as cheaper,
answer that comment in the replacement, or the re-read comes back.
The same rule covers a source that can be read twice but is mutable:
when one read feeds the work and another stamps it — a cache
fingerprint — a write between them lets the stamp certify a result
derived from a different input, so derive the stamp from the one read
the work consumed.

The failure is invisible because both reads succeed. The first consumer
drains the source as part of its normal work; the second read's empty
result is indistinguishable from "the user provided nothing", and code
that handles an empty list gracefully — usually a virtue — converts the
bug into a clean wrong answer with a zero exit status. No test that
supplies the input as a *file* can catch it, because files rewind for
free; only the consumable spelling of the same option does.

**`bca check --paths-from -` silently defeated `[check.exclude]`**
(#1306). `apply_check_exclude` re-read `--paths-from` to re-anchor the
exclude globs — a re-read the code defended in a comment as keeping the
hot path allocation-free. `-` resolves to stdin, which the walk had
already drained, so the second read returned an empty seed list, every
violation anchored against the bare `--paths` set, and a
`git diff --name-only | bca check --paths-from -` gate failed on files
the project had exempted. The fix materializes the list once, before
the walk, and carries it out in `CheckWalk::seeds`; the pre-existing
regression test for #497 passed throughout, because it spelled the
seed list as a file.

**`bca vcs` read the mailmap once for the cache stamp and again inside
the walk** (#1409). gix's `open_mailmap` swallows read errors, so a
partial read during a non-atomic `.mailmap` save would resolve the
window's authors under an empty mailmap while the stamp recorded the
full one, and the entry would never self-heal — a path found in review,
not in the field. The review's finding was that the digest half of the
pairing was convention, not a type guarantee. `WalkContext` now owns
the one snapshot, private, with `mailmap_digest()` on it, so the walk
cannot open its own, and
`the_walk_resolves_identities_through_the_captured_snapshot` writes the
inverse mailmap to disk *after* capturing the snapshot, so each of the
three possible resolutions records a different digest. The same
pairing recurred for the attribute bindings (#1760, PR #1788), where a FIFO
reproduction handed gix's stack and the fingerprint different files;
both now consume one capture.
