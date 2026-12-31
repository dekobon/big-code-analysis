# 36. `serde_json::to_value` re-sorts JSON object keys via `BTreeMap`

**Lesson:** When crossing a serde → insertion-ordered-runtime boundary,
route through `serde_json::to_string` and re-parse on the other side,
not through `to_value`. The `preserve_order` feature is an alternative
but applies workspace-wide and may interact with downstream crates
expecting the default sort. The diagnostic test **cannot** compare
structurally-equivalent containers: it must compare the emitted key
order against a hand-pinned sequence whose source order is deliberately
non-alphabetical, or compare raw JSON bytes positionally.

`Value::Object` is backed by `BTreeMap` unless `preserve_order` is
enabled, which this workspace does not. Any `Serialize → to_value →
re-emit` round trip alphabetises the keys regardless of the `Serialize`
impl's declaration order.

**`bca.analyze()` field order silently re-sorted** (#265 batch,
`6574aff`). The first PyO3 cut serialised `FuncSpace` via `to_value` and
walked the tree to build a Python `dict`, producing
`{"end_line", "kind", "metrics", "name", "spaces", "start_line"}` instead
of the declaration order the CLI emits. Byte-for-byte parity with the
CLI was the bindings' stated contract, and the trap was invisible
because `dict ==` is order-insensitive in Python, so every test
comparing dicts passed. The fix routes through
`serde_json::to_string(&space)` plus CPython's `json.loads`, which builds
the dict in input order.
