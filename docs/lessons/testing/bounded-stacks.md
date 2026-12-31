# 47. Bound the thread stack to make stack-overflow tests deterministic

**Lesson:** Spawn the walker on a thread with `stack_size` explicitly
bounded — never libtest's default. The bound must be tight enough that
any plausible recursive descent at the chosen DEPTH overflows it under
every realistic optimization, and loose enough that the iterative form's
working memory fits. Prefer letting the tree drop normally over
`mem::forget`, so teardown is exercised rather than stepped around.

Libtest's per-test stack size follows Rust's spawn defaults —
historically 2 MiB, overridable via `RUST_MIN_STACK`, not stable across
versions or build profiles. A recursion frame for a small walker is
roughly 150–250 bytes, so in release builds 10,000 frames may fit
comfortably and the test passes against the very bug it claims to catch.
A deliberately tiny stack (`stack_size(256 * 1024)`) makes the failure
deterministic.

**`deeply_nested_spaces_do_not_overflow_stack` initially used
DEPTH=10_000 on the default stack** (#338's regression test, hardened in
`940a56a`). Review flagged that release optimization could leave 10,000
small frames fitting in 2 MiB, so the test would pass against the
reintroduced bug. The fix spawned the body on a 256 KiB worker and
bumped DEPTH to 50,000.

**Update (#1056): the `mem::forget` half of this advice no longer applies
here.** `FuncSpace`, `Ops`, `AstNode`, and the two `wire` mirrors now
carry hand-written iterative `Drop` impls, so a deep chain tears down in
constant stack. The three `mem::forget` / flatten-before-drop workarounds
this lesson originally prescribed were removed, and letting the tree drop
normally is now the *stronger* test. The advice still stands for any
recursive type lacking such a `Drop`.
