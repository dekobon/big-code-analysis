---
name: doc-author
description: Write, revise or review contributor and user documentation, READMEs and book pages. Review mode is read-only.
---

# doc-author

Use the [writing conventions](../../../docs/conventions/documentation.md) for human-facing prose.
Resolve the target and mode (`write`, `revise` or `review`). Review mode produces findings only.
Use [lessons-learned](../lessons-learned/SKILL.md) for engineering records. Keep changelog entries,
doc comments and generated output in their own workflows. Change the source of generated pages.

1. Identify the audience, question and assumed knowledge. Extend an existing home where possible.
   For substantial material show an outline before drafting. Keep temporary status out of durable docs.
2. Check claims against code, tests and real interfaces. Link authoritative sources on first mention.
   Explain unfamiliar concepts. Verify examples in isolated fixtures when practical. Label unverified
   claims. Update affected translations, including `README.ja.md` alongside `README.md`.
3. Read the saved text with the convention's structure, completeness, language and proofreading checks.
   For small changes focus on the affected passage and its context. Give consequential changes an
   independent read-only review when authorized. Report unavailable review. In review mode stop with
   locations, consequences and concrete suggestions; never recursively invoke this skill.
4. For edits, run Markdown lint with a fresh cache and check changed links and explicit anchors.
   Follow [final verification](../../../docs/development/validation.md) for the integrated change.
   Report pages changed, examples tested, findings resolved and limitations. Leave changes uncommitted.
