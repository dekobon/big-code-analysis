# 107. An alias resolver gives a unique-keyed collection collisions its keys cannot see

**Lesson:** When a resolver starts mapping several spellings onto one
id, every collection keyed by spelling upstream of it — a dict, a
manifest table — can name one id twice while its own keys stay unique.
The collision surfaces as two gates on one metric when the map stays
keyed by spelling, or as a silent overwrite when it is canonicalised
without a guard. Before lifting or widening such a resolver, grep the
old call sites for the duplicate guard they grew (`contains_key`,
"already set") and port it with the rules: the guard belongs beside
the resolver, where every consumer reaches it, not in the one table
layer that first hit the bug (cf. lesson 59). Where last-wins is the
contract, as for a repeated `--threshold` flag, say so where the flag
is parsed.

The collision is invisible from both sides. The input is valid under
its own type, the resolver answers each key correctly, and the result
is well-formed; nothing errors, and only a count of gates per id, or a
fixture naming one metric twice, can see it.

**The threshold-name resolver's lift left the CLI's duplicate check
behind** (#1618, first seen as #1165). `bca check` resolves `sloc` and
`loc.sloc` to the same metric; #1165 found the `[thresholds]` tables
gating that metric at both limits, two offender lines per breach, and
canonicalised the tables and the flag layer, with the tables rejecting
a second spelling. Lifting the resolver into
`metric_catalog::resolve_threshold_metric` for the Python bindings'
`to_sarif(thresholds=)` reproduced the double gating in the first
draft of the lift, in a dict whose keys were unique. The guard now
sits in the library beside the resolver, as
`resolve_new_threshold_metric`, and the tables and the dict both call
it.
