# 113. A fingerprint over a resolved function hashes its inputs, not a sample of its outputs

**Lesson:** When a cache keys on something that is *resolved* — a path
→ attribute state, a name → identity, a key → config value under a
precedence chain — fingerprint the ordered content of every source the
resolver reads, plus the resolver's own switches, and nothing else.
Do not hash the resolved answers for the inputs you happen to have,
and do not hash the rules that won: any summary of outputs drops the
losers, and a loser decides the answer for some other input. Use fixed
tags and length-prefixed bytes; keep the paths that decide a rule's
scope and drop the invocation-dependent spellings of a source.

Two source states can agree on every sampled input and disagree on an
input the sample never asked — a path deleted before `HEAD`, a path a
reordered rule now binds. Tests restricted to the sampled inputs miss
that difference. Hashing the ordered sources closes the blind spot, at
the cost of invalidating on some edits that change no resolved answer.

**The diff attribute bindings in the history cache's fingerprint**
(#1760, PR #1788). Three designs each failed on a different sample. Per-path
state over the index missed historical paths absent from the current
index and invalidated on unrelated file additions and removals. The
set of winning
`(pattern, state)` rules survived adds and removes and missed a
reorder of two overlapping rules — both still won somewhere — and a
`core.ignoreCase` flip that bound a new path to a rule already in the
set; hashing each winner's source path then made `-p .` and `-p "$PWD"`
thrash the cache, since gix spells `info/attributes` under whatever
path discovery was handed. Each hole was a reviewer's reproduction
against a fixture the design's tests had passed. The term that landed
hashes the index's repository-relative `.gitattributes` paths and
blob ids, the bytes of the system, user and `info/attributes` files in
gix's load order, and `core.ignoreCase`; dropping any term, hashing a
source's invocation path, or hashing its lines as a set each fails its
own test row; the committed-attribute splice and the rule reorder have
integration tests against a fresh walk, and a unit test pins the
case-flip invalidation (cf. lesson #90).
