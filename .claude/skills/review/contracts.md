# Correctness and contract checks

## Correctness

1. Does the change actually solve the stated problem, or only mask a symptom?
2. Are there off-by-one errors in ranges, indexes, slices, or boundary checks?
3. Are there match arms, if-else branches, or rule bodies that are unreachable
   or logically dead after this change?
4. Are error cases handled, or silently swallowed (`continue`, `_ => {}`,
   `Err(_)` discarded, `unwrap()` in non-test code)?
5. Can this change produce false positives on valid inputs or false negatives
   on invalid inputs?
6. Are edge cases handled: empty input, single-element input, maximum-size
   input, `None`/`null`, non-UTF-8 paths, missing files, concurrent access?
7. Does the change preserve existing invariants? Check callers — will any
   caller now receive different behavior without being updated?
8. If the change touches serialization or deserialization (JSON/YAML/TOML
   metric output, language enums, AST output), does the output still conform
   to the expected schema/format?
9. Is recursion bounded? Tree-sitter walks and AST traversals must not blow
   the stack on pathological inputs.
10. Are generated artifacts (e.g., the `enums/` crate output, language tables)
    still consistent with their generator logic after this change?

## Error handling and robustness

26. Does the change propagate errors correctly, or does it convert a specific
    error into a generic one, losing diagnostic information?
27. Are new error messages actionable? Do they include the relevant context
    (file path, line number, input value) that a user needs to diagnose the
    problem?
28. Is `unwrap()` or `expect()` used outside of test code? If `expect()` is
    used, is the invariant truly guaranteed and documented?
29. Are there new `todo!()`, `unimplemented!()`, or `unreachable!()` calls
    that could be reached at runtime?

## API design and contracts

30. Are public function signatures clear? Do parameter types, return types,
    and names communicate the contract without needing to read the body?
31. If the change adds or modifies a public API, is it the minimal sufficient
    interface? Does it expose implementation details that should be private?
32. Are new types/structs using appropriate visibility (`pub`, `pub(crate)`,
    private)?
33. Does the change maintain backward compatibility where required, or is the
    break intentional and documented? (`big-code-analysis` is published as a
    library on crates.io — public API breaks affect downstream users.)
