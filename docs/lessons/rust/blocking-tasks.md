# 13. `tokio::task::spawn_blocking` is uncancellable

**Lesson:** `tokio::time::timeout` cancels the *await* of the join
handle and nothing else. Anywhere `spawn_blocking` (or
`actix_web::web::block`) runs against user-controlled input with a
non-trivial worst case, one of three must hold: the work checks for
cancellation periodically and exits early; the server tracks orphaned
tasks and rejects new work once the count crosses a threshold; or the
input is size-bounded so the worst case is a small multiple of the
timeout. **A semaphore alone is not sufficient.** When adding a blocking
endpoint, test that submitting above `blocking_pool_size / timeout_secs`
per second makes the server reject rather than queue.

Dropping the `JoinHandle` does not cancel the task — the Tokio docs say
so explicitly, and `actix-web`'s `web::block` inherits it. Pairing a
semaphore with a timeout bounds neither the blocking pool nor the CPU
time of one request: timed-out tasks release the permit but keep their
thread-pool slot.

**Pathological-source DoS in `big-code-analysis-web`** (#110,
`94c8141`). `run_parse` acquired a permit, called `web::block`, and
wrapped the handle in a timeout. On expiry the handler returned 504 and
dropped the permit while the parse kept running. About 18 req/s at a 30s
deadline saturates the 512-thread default pool, after which every new
request — including healthy ones — queues until an orphan finishes.
Permit limits do nothing, because the bottleneck is the pool. The fix
added an orphan counter that 503s once `BCA_MAX_ORPHANED_TASKS` is
exceeded. The combination *looks* defensive in review precisely because
each piece is correct in isolation; the gap is at the seam.
