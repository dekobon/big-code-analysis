# 43. `to_string_lossy()` on a path field promoted into `Hash` / `PartialEq` keys silently collapses dedup

**Lesson:** Audit every struct field participating in
`#[derive(Hash, PartialEq, Eq)]` or `#[pyclass(eq, hash)]` for lossy
rendering. If a string field can be built from non-UTF-8 bytes via
`to_string_lossy()`, `from_utf8_lossy()`, or any other lossy projection,
distinct inputs collapse to equal hashes — even when the field is
documented "for display only". Three fixes, in preference order: render
via a byte-preserving projection (`format!("{:?}", path)`, whose `OsStr`
Debug uses `\xNN` escapes); exclude the lossy field from the derive; or
carry the raw bytes in a separate field that participates in the hash.
Default to the first — it preserves the visual cue and is the smallest
change.

`AGENTS.md` already forbids `to_string_lossy()` on identifier paths. The
non-obvious second-order hazard: a field participating in a derived
`Hash` **is** an identifier the moment a consumer puts the struct in a
`HashSet` or dict key, whatever its docstring says.

**`PyAnalysisError.path` collapsed distinct non-UTF-8 paths under `set`
dedup** (`big-code-analysis-py/src/batch.rs`; `96fe3ab`, corrected in
`515e840`). The docstring described the lossy fallback as "diagnostic
only", but `#[pyclass(eq, hash)]` promoted `path` into the key and the
documented `set(results)` pattern dedups on `(path, error, error_kind)`.
Two distinct paths (`b"/a\xff"` and `b"/a\xfe"`) both rendered to `/a` +
U+FFFD, compared equal, hashed identically, and silently merged —
exactly the contract `__hash__` was advertised to serve.
