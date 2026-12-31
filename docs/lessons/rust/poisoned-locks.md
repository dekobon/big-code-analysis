# 62. Recovering a poisoned `Mutex` needs `clear_poison()`, not just `into_inner()`

**Lesson:** When you degrade rather than propagate on a poisoned shared
lock, enumerate **every** site that acquires it — across crates — before
deciding the recovery is complete. If any downstream acquirer would
re-panic, a local `into_inner()` is a half-fix; call `clear_poison()` so
peers see a usable lock. Anchor the regression test on the
poison-cleared invariant (`!is_poisoned()`), not merely on the absence of
a panic, or a bare-`into_inner()` regression slips through. Recovery is
only justified when the guarded data tolerates a partial peer update.

Poisoning is sticky: `lock().unwrap_or_else(|e| e.into_inner())` hands
back the inner data for *this* acquisition without clearing the flag. So
if more than one site acquires the lock, recovering in one fixes only
that one; every other acquirer still sees `Err` and, if it unwraps,
re-panics — often in a *different crate* from the one you patched, so a
green library-crate test hides it.

**Degrading `Count::call` on a poisoned `stats` mutex** (#445,
`995c6fbb`). The worker aggregates into a shared `Arc<Mutex<Count>>`; a
panicked peer poisons it and the old `.lock().unwrap()` cascaded a
pool-wide abort — the hazard #425 fixed in `dispatch_preproc`. A bare
`into_inner()` would have let `Count::call` return `Ok(())`, but the
CLI's `run_command_count` reads the same lock with
`into_inner().expect(...)` and would have re-panicked on the still-set
flag. Here the guarded data is two monotonically-incremented counters,
so the worst case is a slight undercount, never an unsafe state.
