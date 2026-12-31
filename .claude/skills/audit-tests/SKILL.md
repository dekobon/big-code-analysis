---
name: audit-tests
description: Inspect tests for false passes and weak assertions. Report only unless repair is requested.
---

# audit-tests

Use the [scope rules](../../../docs/development/agent-workflow.md#scope) for working, `staged`,
`branch`, file or directory. In a diff inspect changed tests and lost coverage from deletions. Include
inline and integration tests for path scopes. Follow the [audit procedure](../../../docs/development/agent-workflow.md#audit).

State the behavior each test protects and identify a concrete defect it could miss. Use the
[testing guide](../../../docs/development/testing.md) for the relevant fixture or harness. Verify by
running selected tests against a matching build when permitted. Check the selected test actually ran.
Classify unexecuted hypotheses as suggestions. For explicitly requested mutation verification only,
use a disposable isolated copy of the candidate. Never perturb the user's checkout. Compare baseline,
mutant and restored results; distinguish build errors from assertion failures. Preserve interrupted
work for inspection. Report evidence and suggested fixes. Only repair tests when requested; keep
production fixes separate. Re-run affected tests and follow [verification](../../../docs/development/validation.md)
after repairs.

## Audit checklist

Apply every applicable question to every test in scope. Record each finding:

```
FINDING: <short title>
FILE: <path>:<line range>
CHECKLIST: <question number(s)>
EVIDENCE: <what is wrong and why, with code snippet or manual execution output>
SEVERITY: false-pass | weak-assertion | wrong-target | incidental-coupling
EFFORT: trivial | small | medium
```

## Trivially passing tests

These tests pass without exercising the behavior they claim to test.

1. **No-op test inputs**: Does the test use input that does not exercise the
   code path under test? Example: testing a "skip comments" flag with source
   that has no comments — the flag has nothing to suppress, so the test is
   identical to one without the flag.
2. **Tautological assertions**: Does the test assert something that is always
   true regardless of the code's behavior? Example: asserting `.is_ok()` on a
   function that never returns `Err` for the given input.
3. **Vacuously true negative assertions**: Does the test assert something is
   absent from output that was never going to be there? Example: asserting a
   metric field is not in JSON output when the analyzer never includes that
   field for the language under test.
4. **Dead assertions**: Is there an assertion that cannot fail because an
   earlier assertion or control flow already guarantees it?

## Weak assertions

These tests exercise the right code path but don't check enough to catch a
real regression.

5. **Missing positive assertion after negative**: Does the test assert an
   original value is absent (redacted, filtered, removed) without asserting
   the replacement is present? If the code deleted the value instead of
   replacing it, the test would still pass.
6. **Empty collection accepted**: Does the test assert a collection is of the
   right type (`.is_array()`, `.is_object()`, `Vec::new()`) without checking
   it is non-empty? An empty result where data is expected is often a bug —
   especially common in metric-output tests.
7. **Substring match on structured data**: Does the test use
   `contains("field_name")` on JSON / TOML / YAML output instead of parsing
   and checking structure? Substring matches can false-match on values,
   comments, or unrelated fields.
8. **Disjunctive assertions**: Does the test use `||` to accept multiple
   different outputs? This masks which code path actually ran. Each branch of
   an OR assertion should be its own test with deterministic setup.
9. **Exit code without output check**: Does the test assert only the exit code
   without checking stdout/stderr content? Many different failures produce
   the same exit code.
10. **Output check without exit code**: Does the test assert output content
    without checking the exit code? The output could come from an error path.
11. **`is_ok()` / `is_err()` without value inspection**: Does the test
    `.unwrap()` or `assert!(result.is_ok())` without further asserting on the
    `Ok` payload — or assert `is_err()` without checking the error variant?
    Many bugs change the value or variant inside `Result`, not the wrapper.
12. **Insta snapshot accepted without inspection**: Does the test use `insta`
    snapshot assertions where the snapshot was accepted without anyone
    checking the captured value is correct? An obviously-wrong snapshot that
    was rubber-stamped passes forever.

## Wrong target

These tests verify something different from what their name implies.

13. **Name-body mismatch**: Does the test name describe a scenario that the
    test body does not actually set up or verify?
14. **Testing the framework, not the code**: Does the test primarily exercise
    the test helper or framework rather than the production code? Example: a
    test that verifies `write_config()` creates a file, not that the analyzer
    processes it correctly.
15. **Testing the happy path as error handling**: Does a test named for
    error handling only verify the happy path with valid input that happens
    not to trigger the error?
16. **Wrong language tested**: Does a test named for one language (e.g.,
    `test_python_function_count`) actually parse a different language's
    source? Easy to introduce when tests are copy-pasted across the
    `big-code-analysis-ast/src/languages/` modules.

## Incidental coupling

These tests couple to properties the code does not depend on.

17. **Assertion depends on ordering that the code does not guarantee**: Does
    the test index into a collection (e.g., `violations[0]`, `errors.first()`)
    when the production code does not guarantee order? A future change that
    reorders results breaks the test without introducing a bug.
18. **Assertion coupled to exact formatting**: Does the test assert on the
    exact string representation (whitespace, punctuation, capitalization)
    when the contract is semantic, not lexical?
19. **Assertion coupled to implementation detail**: Does the test assert on
    an internal detail (specific error message wording, internal field name,
    intermediate computation) rather than the observable contract?
20. **Coupling to host environment**: Does the test encode `cfg(target_arch)`,
    `std::env::consts::ARCH`, hardcoded directory layouts, or filename
    structure that the production code does not actually branch on?

## Test isolation

21. **Host-dependent test**: Does the test depend on host state (installed
    software, running processes, config files, network) without isolating
    itself? Will it pass on CI and fail locally (or vice versa)?
22. **Shared mutable state**: Do tests share a temp directory, file, env
    variable, or global without isolation? Can parallel test execution cause
    flaky failures? (Example: tests that mutate `std::env` must serialize via
    a `Mutex` and acquire it across all readers as well, not just writers.)
