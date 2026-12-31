# 48. Hand-written enum lists need a match-based companion to enforce exhaustiveness

**Lesson:** Any time you maintain a hand-written list of enum variants —
for parameterized tests, dispatch tables, name-lookup matrices, or "the
canonical iteration order" — add a co-located match-based guard whose
arms list every variant. The guard need not be called; the compile error
is the guarantee, and `#[allow(dead_code)]` is the right attribute. Note
the placement: a guard inside `#[cfg(test)]` fires only under the test
target, so `cargo test --workspace --all-features` is what catches the
drift and a bare `cargo build` will not. Say so in the guard's doc
comment.

`const FOO: &[Enum] = &[Enum::A, Enum::B]` looks like "every variant"
but the compiler does not enforce it. Adding `Enum::C` without extending
the array compiles cleanly; only `match` expressions trigger
`non-exhaustive patterns`. `#[non_exhaustive]` does not weaken this —
within the defining crate exhaustiveness is still checked; only
cross-crate matches need the wildcard (lesson 39's opposite-direction
concern).

**`ALL_VARIANTS` in `src/metric_set.rs::tests` was advertised as
compile-error-on-drift and was not** (#339, hardened in `654f24c`). Five
tests iterated the list. Adding `Metric::Foo` without extending the array
would have silently lost coverage in all five until `Display`/`FromStr`'s
`match self` surfaced it through an unrelated path. The fix added a
sibling `fn _all_variants_exhaustive_guard(m: Metric)` whose arms must be
extended in lockstep; a missing one fires `E0004`.

Lesson 51 covers the runtime half: a compile-time guard proves the list
is complete, not that each arm dispatches to the right target.
