# 5. Library code must not panic on reachable error paths

**Lesson:** Before writing `unwrap` / `expect` / `panic!` / `assert!` /
`unreachable!()` outside `#[cfg(test)]`, ask: can this branch be
triggered by source the user supplies, a metric value the parser
produces (NaN, infinity, zero), a grammar node the next tree-sitter
version emits, or concurrent state in the web service? If yes, propagate
via `Result`/`Option` or pick a total-order primitive (`f64::total_cmp`
over `partial_cmp`). If no, put the invariant that makes it unreachable
in the `expect` message itself. Tests exercising a panic path must call
the function **directly** with the panicking input — wrapper-level tests
almost always have an upstream filter that masks the bug.

`AGENTS.md` bans these outright; the substance is that Rust makes them
ergonomic enough to slip past review on paths that turn out reachable.
Callers of this published crate treat a panic as an unrecoverable crash.

**`partial_cmp().unwrap()` reached by NaN metric values** (`011c556a`).
Two markdown-report sort comparators used it on `f64` metric fields. A
higher-level `nan_safe_sort_does_not_panic` test asserted the report did
not panic — but a `> 0.0` guard upstream filtered NaN before the sort
ever saw it, so it passed for the wrong reason.

**`unreachable!()` arms become reachable on grammar bumps.** When a bump
emits new aliased kind_ids (lesson 2), match expressions falling through
to an `Unknown` arm are safe; `unreachable!()` crashes. The same applies
to `MetricsFormat` matches in the CLI when a variant is added in one
place and forgotten in another.

Two boundaries refine this: **lesson 42** (at a PyO3 FFI boundary even
an unreachable-today panic breaks a never-raise contract, because PyO3
surfaces it as `PanicException` outside the `Exception` hierarchy) and
**lesson 62** (degrading on a poisoned `Mutex` in one place still lets
every other acquirer re-panic).
