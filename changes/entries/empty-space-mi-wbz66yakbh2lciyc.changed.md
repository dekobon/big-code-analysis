<!-- impact: deferred -->

**(breaking), deferred to the next major (3.0):** the MI of a space
with no code will serialize as `null` (an omitted key in TOML)
instead of `0.0`. Throughout `2.x` the serialized value stays `0.0`;
use `mi::Stats::is_empty()` to tell it apart. The change retires the
dict-side copy of that predicate in the Python bindings
(`big-code-analysis-py/src/sarif.rs`, `mi_is_empty`), which exists
only because the wire cannot yet say "empty". (#1621)
