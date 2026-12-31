# 93. A gate that reads a typed accessor is invisible to the front-ends that read the wire

**Lesson:** When a threshold gate changes *which number* it measures,
follow the number to the wire before calling the change done. `bca
check` extracts from typed per-space accessors; the Python binding, the
CSV flattener and any JSON-walking consumer can read only what
`wire.rs` serializes. If the accessor's value has no serialized key,
every wire consumer keeps the old definition and no test fails, because
each front-end is consistent with itself. Serialize the own value as
`<metric>.value` (additive, `#[serde(default)]`), give the sum one
definition that the extractor, the wire projection and the report all
call, and pin the two front-ends against each other on one input.

The divergence has no failure signature. Each front-end passes its own
suite; the parity claim between them lives in prose — the binding's
docs, `metric_catalog`'s `skip_at_unit` flag — that nothing measures;
and the JSON shape did not change, so no snapshot moved. Nor does
writing the divergence down close it: a note at the extractor that the
JSON field of the same name now disagrees names no consumer, so nobody
follows it to the binding that reads that field. The consumer that is
wrong is the one that could not have been right: the number it needed
was never on the wire.

**`to_sarif` gated `nargs` on the subtree sum after `bca check` stopped**
(#1196, #1236). #1196 moved the CLI's `nargs` extractor from `total()`
— own parameters plus every nested closure's — to the callable's own
list, and touched neither the wire nor the binding: the wire's `Nargs`
carried sums, averages and extrema but no field for the own count, and
the binding kept reading `total` because that had been the CLI's
accessor. A two-argument function holding a three- and a two-argument
closure scored 7 in the binding and 2 in the CLI, so closure-heavy code
drew SARIF findings no CLI run produces. Filed five days later; nothing
had failed. The fix
serializes `nargs.value`, routes the CLI extractor, the report hotspot
table and the wire projection through one `Stats::own_args()`, and
corrects `skip_at_unit` for `nargs` — a documentary flag whose pinned
set had asserted a parity that stopped holding at #1196.

**The same gap had already been closed once, for four other metrics**
(#855, #958). `cyclomatic`, `cyclomatic.modified`, `cognitive` and `abc`
serialized only subtree aggregates, so the binding first over-emitted at
interior spaces, then — restricted to leaves — could not emit an interior
space whose own value breached. #958 added those four `*.value` fields;
`nargs` was not among them because its gate did not yet read the own
value. When #1196 moved it, the extractor table noted that the JSON
field now disagreed — and stopped there; the binding that reads that
field is the consumer the note needed to name.

**`hotspot_score` diverged a third time** (#1624; #709 first). `bca
metrics --vcs-per-function` scores each nested space from its own
cyclomatic, serialized as `cyclomatic.value`; the Python binding,
filling the same field from the JSON, read `cyclomatic.sum`, so an
enclosing function re-counted every nested closure's complexity. #709
had fixed the CLI side only.
`test_analyze_vcs_per_function_hotspot_matches_cli` now runs both on a
fixture where `sum != value` — which a Python lambda cannot supply,
since it opens no space — and holds for the default metric selection
and, since #1742, a selection without cyclomatic, where both sides
elide the score.
