# Test and design checks

## Tests

34. Does every new code path have a corresponding test?
35. Do existing tests still cover their intended scenarios after this change,
    or has the change shifted behavior out from under them?
36. Are test assertions specific enough? Tests that assert `is_ok()` or
    `!is_empty()` without checking the actual value are weak.
37. Are there missing negative tests (invalid input, error paths, boundary
    conditions)?
38. Are test names descriptive of the scenario and expected outcome?
39. If the change fixes a bug, is there a regression test that would catch
    the exact bug if reintroduced?
40. For language-specific changes: are tests added for **every** language
    affected, not just one?

## Code quality

41. Is this the simplest implementation that solves the problem? No
    over-engineering, premature abstraction, or speculative generality.
42. Are there duplicated logic blocks that should share a helper or macro?
    (Per-language modules in `big-code-analysis-ast/src/languages/` deliberately use macros for
    shared structure — extend them rather than copy-pasting.)
43. Are there functions longer than ~50 lines of logic that should be
    decomposed?
44. Are variable and function names accurate and descriptive after this
    change?
45. Are there stale comments, doc-comments, or TODO markers that this change
    should have updated or removed?
46. Are there unnecessary `clone()`, `to_owned()`, or `collect()` calls where
    borrowing or iterating directly would suffice?
47. Are imports clean? No unused imports, no wildcard imports that pull in
    excess names.
