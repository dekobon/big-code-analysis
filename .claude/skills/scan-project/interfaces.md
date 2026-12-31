# Interface checks

## `spawn_blocking` orphan-task DoS (Lesson 13)

47. In `big-code-analysis-web`: does every `spawn_blocking` (or
    `actix_web::web::block`) call that processes user-controlled input have
    protection against orphan-task pool saturation? `tokio::time::timeout`
    cancels the *await* of the join handle, not the blocking task itself.
    Verify that one of the following holds:
    - An orphan-task counter rejects new requests once the threshold is
      exceeded, OR
    - The input is size-bounded such that worst-case runtime is a small
      multiple of the timeout.
    A semaphore alone is not sufficient.

## Hand-rolled `Serialize` field count (Lesson 28)

49. Does any hand-rolled `Serialize` impl (`impl Serialize for X`) pre-count
    fields for a length-prefixed format (CBOR, MessagePack)? If yes:
    - Is the pre-count tally derived from the same predicate set as the
      conditional body arms?
    - Is there an end-to-end CBOR or MessagePack round-trip test (not just
      JSON)? JSON quietly tolerates a wrong field count; only a
      length-prefixed format catches the tally mismatch at `st.end()`.

## NaN/infinity panics in sort and comparison (Lesson 5)

50. Is any `partial_cmp().unwrap()` on `f64` metric values reachable with NaN
    or infinity input? Sort functions must use `f64::total_cmp` (or an
    equivalent total ordering). Tests that verify NaN-safety must call the sort
    function **directly** with NaN input — wrapper-level end-to-end tests
    almost always have an upstream filter that removes NaN before it reaches
    the sort, causing the test to pass for the wrong reason.
