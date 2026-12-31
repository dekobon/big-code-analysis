# 87. An assertion can be correct and still be about the wrong rows

**Lesson:** Review the selector as carefully as the assertion, and treat
"how many rows did this match" as part of the test — see
[`testing.md`](../../development/testing.md) for the assertion shapes.
When a test's name states a property, check that the rows it selected are
*capable of violating* that property; if they are not, the test is
decoration regardless of how specific its assertion looks.

Hierarchical text makes this sharper than it sounds: indentation-based
output has rows that are prefixes and suffixes of each other, so an
off-by-one in a column count, or a `contains` where a whole-line
comparison was needed, lands on a real line and asserts something true
about it.

**A connector test that asserted about the `metrics` header instead of
the metric groups** (#1054, PR #1092).
`last_emitted_metric_group_uses_closing_connector` selected group lines
with `line.starts_with("   |- ")` — three columns — while metric groups
sit six columns in: three for the root space's own connector, three more
for the `metrics` line's. The filter matched exactly one line, the
`metrics` header itself, and the assertion that the last match uses the
closing `` `- `` was a true statement about that header. The test passed
with **every metric group rendering a dangling `|-`**, the precise defect
its name claims to prevent. The repair filters at six columns, asserts
more than one group was found so the filter cannot silently empty, and
checks every non-final group.

**Substring matching cannot work on rail-indented output**
(#1054, PR #1092). A deeper rail *ends with* the shallower one, and labels like
`sum` and `value` recur across several groups, so a substring search
accepts exactly the mis-indentation under test. Whole-line sequence
comparison is the only form that discriminates.
