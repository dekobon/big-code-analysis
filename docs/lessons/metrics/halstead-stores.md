# 4. Halstead `n1`/`n2` and `--ops` come from different stores — keep them in sync

**Lesson:** Treat `len(dedupe(ops.operators)) == n1` and
`len(dedupe(ops.operands)) == n2` as a load-bearing invariant. Whenever
you change Halstead classification, add a `kind_id` to `is_primitive`,
or touch finalize / parent-merge, add a regression test that runs both
`metrics()` and `operands_and_operators()` on the same input and asserts
it. When auditing a new language, also check no kind_id is classified as
*both* operator and operand — `TokenRole` (then `HalsteadType`) is
exhaustive but the
routing in `getter.rs` is not, and a copy-paste can land one kind_id in
two arms.

`HalsteadMaps::operators` is an `IntKeyHashMap<u16, u64>` keyed by
`kind_id`; `--ops` is built from a parallel text-keyed structure plus the
`primitive_types` `HashSet<String>`. Three independent failure modes
have produced visibly disagreeing counts:

**Many tokens collapse to one kind_id** (#31, `2b1083b`).
`Cpp::PrimitiveType` covers `int`/`float`/`double`/`char`/`void`;
`Rust::PrimitiveType` covers `i32`/`u8`/`f64`/`bool`;
`Typescript::PredefinedType` covers `string`/`number`/`boolean`. N
textually-distinct operators collapse to one map entry, so `n1`
undercounts by `N - 1` while `--ops` correctly lists all N. The fix
stores primitive-type operators by source text.

**Parent scopes accumulate without recomputing** (#32, `b12d899`). The
finalize pass merged children into parents but never recomputed parent
ops, double-counting at every nesting level.

**One kind_id in both maps** (`2248bcc`). TypeScript `String2` — the
`string` type keyword — was classified as an operator (correct) *and* an
operand (wrong). Not a collision, but the visible symptom is identical.
