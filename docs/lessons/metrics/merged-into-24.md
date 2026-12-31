# 76. *Merged into lesson 24*

A traversal-level filter that skips a subtree with a bare `continue`
suppresses only *accumulated* metrics; span-derived and
`finalize`-derived values never see the skip. Kept as a sub-example of
**[lesson 24](../metrics/traversal-finalization.md)**;
this number is retained because existing citations reference it. See also
lesson 83, which covers the other way `sloc` goes wrong.
