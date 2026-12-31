# 45. XML attribute-value normalization collapses raw TAB / LF / CR

**Lesson:** Any XML writer using attribute values for data — paths,
messages, identifiers carrying user text — must escape TAB / LF / CR as
numeric character references (`&#x9;` / `&#xA;` / `&#xD;`), not literal
bytes. The conforming-parser behaviour is silent — no error, no warning,
just normalization on read — so the only way to validate is to re-parse
with a real parser and compare scalar-for-scalar. Cite §3.3.3 in the
escape function's comment so the next contributor does not revert it on
aesthetic grounds.

XML 1.0 §3.3.3 mandates that any whitespace inside an attribute value
other than the result of a character reference is normalized to a single
space on read. The bytes survive on disk, but every conforming consumer
— Jenkins, SonarQube, GitLab CI, libxml2-based tooling — sees them
collapsed. Numeric character references survive because the value the
parser publishes is the post-replacement scalar.

**`XmlAttr::fmt` emitted literal TAB / LF / CR inside Checkstyle
attribute values** (#340, `1dfe7a1`). The source comment justified the
pass-through with "CI consumers are friendlier when newlines stay
literal", actively misstating the spec. Latent, because no production
path fed a path with embedded `\n` into an attribute value — POSIX
permits them in filenames, and a future multi-line message template
would have silently lost its structure on every consumer. The regression
test re-parses the emitted XML with `quick_xml` and confirms the
round-tripped value byte-equals the original; emitter-side byte
inspection could not have caught it.
