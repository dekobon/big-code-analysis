# 17. *Merged into lesson 15*

The workspace-excluded `enums/` crate emits code into the workspace via
`enums/templates/rust.rs`, so a lint cleanup that rewrites the emitted
output without the template is undone by the next regeneration. Kept as
a sub-example of **[lesson 15](../tooling/excluded-crates.md)**;
this number is retained because existing citations reference it.
