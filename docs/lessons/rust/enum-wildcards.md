# 39. `#[non_exhaustive]` enum wildcards are required, not tripwires

**Lesson:** A "tripwire" is an **exhaustive** match on a closed enum,
where adding a variant produces a compile error at the match site.
`#[non_exhaustive]` forecloses that mechanism by definition. For a real
audit signal when an upstream variant is added, the options are: opt
into `cargo deny` / `cargo semver-checks` rules that flag it; add
explicit named arms for every variant you have audited and document the
unmapped default *honestly*; or generate the match from the upstream
enum via a build script that fails when the set changes. Do **not**
describe a wildcard arm as a tripwire.

Downstream matches on a `#[non_exhaustive]` enum must include a wildcard
— the compiler refuses otherwise. It is a legal requirement, not a hook
for future audits: new variants compile silently into the wildcard, and
their downstream classification defaults to whatever it maps to, usually
the most generic bucket. A reviewer relying on the tripwire framing will
not audit the match on `cargo update`.

**`From<MetricsError> for AnalysisError` claimed its wildcard was a
tripwire** (#265 batch, `e8ec96b`, corrected in `8d7ef17`). The comment
claimed a `cargo update` introducing a new variant "should be paired
with an explicit arm above." The framing was load-bearing — it implied a
reviewer would notice — but `MetricsError` is `#[non_exhaustive]`, so a
new variant lands in `Self::Parse` and the Python exception class
silently becomes `ParseError` until someone manually audits the impl.
The fix corrected the comment and noted the only real tripwire would be
removing the wildcard, which does not compile.
