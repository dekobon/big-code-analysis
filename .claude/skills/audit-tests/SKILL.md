---
name: audit-tests
description: Inspect tests for false passes and weak assertions. Report only unless repair is requested.
---

# audit-tests

Use the [scope rules](../../../docs/development/agent-workflow.md#scope) for working, `staged`,
`branch`, test, file or directory. Resolve the target before loading extra material. For a named
test, inspect only that test and necessary harness, fixtures and callers. In a diff check changed
tests and lost coverage from deletions. Include inline and integration tests for path scopes.

State the behavior each test protects and identify a concrete defect it could miss. Check:

- **Stimulus:** Does the fixture exercise the claimed production path, grammar, error case and
  feature set? Check selector counts, no-op inputs and assertions made redundant by control flow.
- **Observation:** Can an empty result or missing replacement pass? Inspect actual values and error
  variants, structured fields, exit status and output. Check both sides of a filter or redaction.
- **Independence:** Derive expectations outside the implementation, including snapshot anchors.
  Check for tautologies, ambiguous alternatives and normalization that hides the defect.
- **Isolation:** Require ordering, wording and formatting only when contractual. Check for host
  assumptions, tools, network, shared files, globals and environment races across readers and writers.

Consult the [testing guide](../../../docs/development/testing.md) for specific harness or fixture
questions. When permitted, run selected tests against a matching build and confirm they ran.
Classify unexecuted hypotheses as suggestions. For explicitly requested mutation verification only,
use a disposable isolated copy of the candidate. Never perturb the user's checkout. Compare baseline,
mutant and restored results; distinguish build errors from assertion failures. Preserve interrupted
work for inspection. Report evidence and suggested fixes. Only repair tests when requested; keep
production fixes separate. Re-run affected tests and follow [verification](../../../docs/development/validation.md)
after repairs.

Follow [audit reporting](../../../docs/development/agent-workflow.md#audit). Cite test lines, the
defect missed and a focused repair. Group false passes, weak assertions, wrong targets and
incidental coupling by cause.
