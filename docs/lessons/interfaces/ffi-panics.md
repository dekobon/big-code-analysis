# 42. `unreachable!()` at a PyO3 FFI boundary surfaces as `PanicException`

**Lesson:** At any FFI boundary documenting a never-raise contract,
even an *unreachable-today* panic violates it (cf. lesson 5), because
PyO3 re-raises it as `pyo3.PanicException` — extending `BaseException`
directly, outside the `Exception` hierarchy Python callers' handlers
cover. Replace `unreachable!()` / `panic!()` / `assert!()` on those
boundaries with a defensive structured-error fallback: a synthetic
error in the result slot, or an explicit `Err` branch. The fallback
should name the broken invariant in its message so telemetry surfaces
it, but it must not abort the call. Apply to every `#[pyfunction]` /
`#[pymethods]` documenting partial-success semantics.

`except Exception:` — and every narrower form — does not catch it. The
panic aborts the call, every accumulated result is discarded, and the
caller sees an uncatchable exception. The Rust idiom that reads as
"defensive" is, at the FFI boundary, the inverse.

**`analyze_batch`'s `Ok(None)` arm** (`big-code-analysis-py/src/batch.rs`).
The original `96fe3ab` shipped a defensive `PyAnalysisError` fallback; a
review-remediation pass in `e670f8b` regressed it to `unreachable!()`
with a comment claiming it would "fail loudly in development" — exactly
the failure mode this lesson warns against — and `515e840` restored the
fallback. At the time, the single-file bridge returned `Ok(None)` only
when `skip_generated=true` and `analyze_batch` hard-coded `false`, so
the arm was unreachable. But the documented contract is "never raises on
per-file errors", which demands a structured `AnalysisError` in the
result slot. The restored fallback names the invariant break and tells
the operator to audit `analyze_path` for new skip surfaces, so the
contract survives any future refactor adding a second one (a gitignore
filter, a size cap).

**Both premises have since fallen, and the fallback did not survive to
catch it.** #706 routed the bindings through the walker's
`read_file_with_eol` gate — a second and *unconditional* `Ok(None)`
source (three bytes or fewer, a UTF-16 BOM, a non-UTF-8 leading
window) — and the #542 commit (`3220e2a0`), which made the arm
legitimately reachable by flipping `skip_generated` to default `true`,
**deleted the synthetic fallback** and replaced it with a bare
`Ok(None) => {}`. That deletion is precisely why #1238 was silent: the
fallback's message — "audit `analyze_path()` for new skip surfaces" —
was written for this exact event, and the event arrived with the guard
already gone. The batch docstrings' "`skip_generated=False` guarantees
one element per input" was unsatisfiable for two releases, and the
endorsed `zip(inputs, results)` attributed metrics to the wrong paths
with nothing to observe. The corollary this lesson missed the first
time: a defensive fallback for an unreachable arm is at maximum risk at
the moment the arm becomes *partially* reachable, because the commit
that legitimises one source reads the whole fallback as obsolete and
removes it — taking the guard against every *other* source with it.
Keep the fallback scoped to the still-invalid residue, or replace it
with something a refactor cannot silently drop (an exhaustive reason
enum from the callee).
