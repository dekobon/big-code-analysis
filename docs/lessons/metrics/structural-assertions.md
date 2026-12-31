# 31. Shared structural fixes need a structural assertion in every per-metric test

**Lesson:** When one fix has both a **structural** arm (a predicate that
opens a FuncSpace) and per-metric **body-walker** arms (the counts
inside it), every per-metric test must assert *both* halves: that the
FuncSpace opens with the expected `SpaceKind` and name, and that the
metric sum matches. Use `check_func_space` (or
`test_support::assert_child_space_kind`) at the top of each test,
followed by the `check_metrics` value assertion. Coverage that *looks*
complete because three metrics each have a regression test can be split
three ways and guard nothing about the structural change.

A body-walker assertion alone is not enough: counts can fire from a
fallback scope — a synthetic Unit wrapper, a `SpaceKind::Class` default,
a zero — and pass vacuously even after the structural arm is reverted.

**Java/Groovy annotation-type recognition** (#280, #307, `ba2a8e3`,
`d637a98`). The #280 fix wired `AnnotationTypeDeclaration` into
`is_func_space` for both languages so `Npa`, `Npm`, and `Wmc` would walk
annotation-type bodies. Three per-metric regression tests were added. An
`audit-tests` pass later found only the Wmc test caught a revert — and
only because it asserted `interface_wmc_sum() == 0`, vacuously true when
no Interface FuncSpace opens. Npa and Npm both passed with
`AnnotationTypeDeclaration` removed, because their counts came from the
file-level Unit scope. #307 tightened both with `check_func_space`
assertions and factored the six structural assertion sites into a shared
helper.

**Plain `interface I {…}` shares the bug** (#311). Tests in `npm.rs` and
`npa.rs` assert non-zero `interface_*_sum` with no structural check, so
reverting the `InterfaceDeclaration` arm would pass them vacuously too.
