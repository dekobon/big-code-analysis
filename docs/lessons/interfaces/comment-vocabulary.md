# 30. User-facing comment markers should match the codebase's internal vocabulary

**Lesson:** When choosing a verb for a marker that lives inside source
comments across many languages, pick the verb **the codebase's own
internal vocabulary already uses**. That alignment removes the cognitive
bridge between the comment a user writes and the module a reviewer
reads. Industry precedent comes second; internal consistency comes first,
because it is what future contributors keep tripping on. Cross-check
against at least three suppression vocabularies outside the host
language (`#noqa`, `eslint-disable`, `@SuppressWarnings`,
`cppcheck-suppress`, `# type: ignore`) — if your verb is the outlier
across that set *and* against your internal model, redesign.

Suppression markers originally used `bca: allow`, mirroring Rust's
`#[allow]`. Hard-renamed to `bca: suppress` in #263 before they shipped
widely. `allow` reads correctly inside `#[allow]` only because it sits
in a closed four-level vocabulary (`allow`/`warn`/`deny`/`forbid`) inside
attribute syntax. Stripped of both — a free-text comment in a codebase
with no `warn`/`deny`/`forbid` siblings — it reads as "this code is
permitted to be complex" rather than "suppress the violation report".
Everything internal already said suppress: `src/suppression.rs`,
`SuppressionPolicy`, `FuncSpace::suppressed`, `--no-suppress`. And
`allow` as an embedded-comment verb is essentially unique to Rust
attributes; the rest of the ecosystem uses `disable`, `ignore`, or
`suppress`.
