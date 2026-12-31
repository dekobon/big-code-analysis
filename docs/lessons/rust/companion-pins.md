# 38. Co-pinned runtime + build-time companion crates must share an exact patch

**Lesson:** Identify co-pinned crate pairs spanning the runtime /
build-time FFI boundary in any dependency family you adopt (pyo3 /
pyo3-build-config, sqlx / sqlx-macros, opentelemetry /
opentelemetry-otlp). Use exact pins (`= "X.Y.Z"`) on **every** crate in
the pair, not the caret default, and put a one-line comment at each pin
naming the partner and the contract they share. The diagnostic for "did
this happen?" is `cargo tree -d`. A `cargo update` PR bumping one
without the other should fail review immediately.

Cargo's default caret can resolve two crates implementing halves of one
contract to different patches. A build-time symbol or link flag emitted
under the older patch can then disagree with what the runtime crate of
the newer patch expects, and the symptom is a mysterious link error at
test time, not a compile error in either crate.

**`pyo3` / `pyo3-build-config` were pinned preventatively, before the
drift could surface** (#265 batch, `50c7fca`). The build script calls
`pyo3_build_config::add_libpython_rpath_link_args()`; whether it emits
`-Wl,-rpath` or `-Wl,-rpath-link`, and where the path comes from, depend
on the build-config patch. Both were spelled `"0.28"`, so cargo was free
to resolve them independently. At fix time both happened to resolve to
`0.28.3` and `cargo tree -d` was clean — but the next `cargo update`
could have moved one. Pinning to `= "0.28.3"` forecloses it: a future
bump now requires a deliberate paired edit. Catching the drift at the
pin is far cheaper than bisecting two interlocked patches after a link
failure.
