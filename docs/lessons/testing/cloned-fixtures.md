# 41. Clone-based hash/eq tests don't pin the dedup contract

**Lesson:** Any test pinning a hash/equality contract for a value type —
especially one used as a set, dict, or dedup key — must construct both
compared instances through the **production constructor twice**, not
once-plus-clone. The clone path tests only the derive; the two-call path
tests the constructor's determinism. Apply this anywhere
`#[derive(Hash, PartialEq, Eq)]` or PyO3's `#[pyclass(eq, hash)]` reaches
a consumer calling `.contains()` or collecting into a `HashSet`.

`Clone` produces a byte-identical struct by definition, so a clone-based
test holds regardless of what the constructor does — including under
regressions that mix per-call state (a static counter, a UUID, a
timestamp) into a field.

**`equal_errors_hash_equal` on `PyAnalysisError`**
(`big-code-analysis-py/src/batch.rs`; introduced in `96fe3ab`, corrected
in `515e840`). The audit-tests pass found `let a = …; let b = a.clone();`
pinning the `Hash` / `Eq` contract that `set(results)` dedup promises in
Python. Verified by revert: perturbing `new_internal` to interleave a
`static AtomicU64` into the `error` field left the clone-based test
passing — the counter never advances, because the clone bypasses the
constructor — while the two-call form correctly failed.
