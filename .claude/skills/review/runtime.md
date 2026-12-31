# Runtime checks

## Performance

11. What is the time complexity of the changed code path? Is it appropriate
    for expected input sizes (large source files, whole repositories, deep
    ASTs)? Flag O(n²) or worse when O(n) or O(n log n) is feasible.
12. Are there unnecessary allocations in hot paths? Look for: repeated
    `String::from` / `.to_string()` / `.clone()` inside loops, `collect()`
    into intermediate `Vec` that is immediately iterated again, `format!()`
    for static strings.
13. Are data structures appropriate? Examples: linear scan of a `Vec` where a
    `HashSet`/`HashMap` lookup would be O(1); a `BTreeMap` where insertion
    order does not matter and `HashMap` suffices; a `Vec` used as a set with
    `contains()` checks.
14. Is there repeated work that should be cached, memoized, or hoisted out of
    a loop? Watch for tree-sitter cursor reuse and per-node recomputation.
15. Are there I/O calls (file reads, process spawns, network) inside a loop
    that could be batched or moved outside?
16. Does the change introduce or worsen any O(n) growth in memory? Could
    large inputs (multi-MB source files) cause OOM?
17. For string processing: are there repeated scans of the same string, or
    patterns where `&str` borrowing would avoid allocation?
18. If the change adds a new collection, is its initial capacity reasonable?
    (`Vec::with_capacity`, `HashMap::with_capacity` for known sizes.)

## Security

19. Can malicious or pathological input cause stack overflow, infinite loop,
    unbounded memory growth, or CPU exhaustion? (Especially relevant for
    parser/AST code that consumes untrusted source.)
20. Is there path traversal risk in any file-loading, directory-walking, or
    path-construction logic?
21. Are symlinks handled safely, or could they be exploited to read/write
    outside the expected directory?
22. Does the change use `to_string_lossy()` on paths used as identifiers
    (map keys, JSON fields, error correlation)? This silently corrupts
    non-UTF-8 paths. Use `to_str()` with error handling instead.
23. Does any new feature allow user-supplied content to execute arbitrary
    code, shell commands, or make network calls?
24. Are there hardcoded secrets, tokens, or environment-specific paths?
25. Does the change introduce any injection risk (command injection, format
    string injection)?
