# 7. Test infrastructure deserves the rigor of production code

**Lesson:** Every test asserts a specific value or a specific failure,
never `is_ok()` or "the section rendered". When fixing a bug, write the
test against the function whose contract is wrong, not against a wrapper
that may filter the bug-triggering input.
[`testing.md`](../../development/testing.md) carries the mechanical
form: the harness-normalisation map, the assertion shapes that are wrong
by construction, and the perturbation procedure that proves a test can
fail.

This is distinct from lesson 6: there the *provenance of the asserted
value* is wrong; here the *structure of the test* is.

**Wrapper-level tests masked by upstream filters** (`011c556a`).
`nan_safe_sort_does_not_panic` drove `generate_report` end-to-end with
NaN inputs; a `> 0.0` filter removed NaN before the sort saw it. Any
test exercising behaviour through a high-level entry point can pass for
the wrong reason whenever an intermediate stage filters, normalizes, or
short-circuits the input.

**Two chokepoints put an entire input class out of reach of the whole
suite** (#1051, `aaddda98`). `Loc` discounts the extra row a Rust
`DocComment` spans when its scanner consumes the trailing newline; at
EOF there is none, so the unconditional `end - 1` underflowed —
panicking in debug, wrapping to `usize::MAX` in release and surfacing
far away as a hash-table capacity overflow. But `check_func_space`
trims trailing newlines and appends one, and the integration suites
reach `normalize_line_endings`, which also ends with an unconditional
`data.push(b'\n')`. "A node ending at EOF" was unreachable from
*either* harness, so a regression test written the ordinary way would
have passed against the unfixed code. The fix added a verbatim helper
calling `analyze(Source::new(..))` — landed as `loc_verbatim`, since
unified into `metrics_verbatim` / `space_verbatim` — carrying a doc
comment on why it must not be "simplified" back to `check_metrics`.
Sharper than the NaN case: there one test's call path
had a filter; here two independent chokepoints normalized the input
class away from the entire suite.

**Presence without value** (`df84dd27`).
`wmc_section_present_with_class_summaries`, `nexits_section_present`,
and `abc_section_present` asserted only that a markdown header
rendered. Wrong WMC values, wrong NEXITS counts, or zero ABC magnitudes
would all have preserved the header.

**Absence assertions that pin the bug** (#681, `296e304a`). A
fully-suppressed hotspot table rendered its omission note with no
heading, and five tests asserted
`!report.contains("### Functions With Many Parameters …")` — passing
*because* the heading was missing, encoding the buggy output as the
contract. Fixing the bug turned all five red, and the reflex to "update
the test to match" would have re-asserted it.
