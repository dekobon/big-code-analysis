# 28. Hand-rolled `Serialize` with conditional fields must pre-count for CBOR

**Lesson:** A hand-rolled `Serialize` emitting a conditional field set
must compute its field count from the **same predicates** it uses in the
body; the two halves cannot drift. If the format mix includes CBOR /
MessagePack / any length-prefixed binary encoding, only those formats
catch a tally bug — never trust a JSON-only test pass. A local macro
pairing the predicate with the field name in one place is the cheapest
defence; the alternative is a comment asking future authors to keep the
tally in sync, which everyone ignores.

`serialize_struct(name, len)` writes `len` before the first field, and
CBOR / MessagePack reject the payload at `st.end()` if the emitted count
diverges. JSON writes no length prefix and tolerates the mismatch
silently.

**`CodeMetrics::serialize` tracks the count across 13 conditional arms**
(#257, `1169231`, simplified by `66a0d8c`):

```rust
let field_count = always_on.iter().filter(|m| sel.contains(**m)).count()
    + usize::from(emit_wmc)
    + usize::from(emit_npm)
    + usize::from(emit_npa);
```

The simplify pass collapsed the arms into a local `emit_if!` macro,
making the 1:1 correspondence visually obvious without changing the
invariant. The integration snapshot suites are JSON-based and would
**not** catch a tally bug; only an actual CBOR consumer does, and there
was no end-to-end CBOR test in the workspace at the time.
