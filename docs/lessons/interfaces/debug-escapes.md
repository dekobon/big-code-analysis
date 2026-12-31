# 44. Rust's `{:?}` Debug format escapes non-printables as `\u{N}`, which Python's parser rejects

**Lesson:** Any hand-written `__repr__` / `__str__` on a `#[pyclass]`
handling string fields must delegate the per-field escape to Python's
own `repr()`, not Rust's `{:?}`. Test the round-trip explicitly with
non-printable, non-ASCII, and non-BMP inputs — a single control
character is enough to expose the failure. The cost is one
`py.import("builtins")` and a `repr_fn.call1((&field,))?.extract()?` per
field; the gain is the `eval(repr(x))` contract the docstring almost
always promises.

Rust's `Debug` for `str` escapes outside printable ASCII as `\u{N}` —
curly braces, variable width. Python's source parser accepts `\xNN`,
`\uNNNN`, and `\UNNNNNNNN`, none with braces. So a repr looks correct,
passes every ASCII-fixture test, and breaks `eval(repr(x))` on exactly
the weird data a debugger is most useful for.

**`PyAnalysisError.__repr__` broke on control-char paths**
(`big-code-analysis-py/src/batch.rs`; `96fe3ab`, corrected in
`515e840`). The docstring promised `eval(repr(x))` would reconstruct an
equivalent object. A follow-up Python test caught it:
`bca.AnalysisError("/tmp/\x01中.py", "boom ሴ", "IoError")` produced
`path="/tmp/\u{1}中.py"` under `{:?}`, and `eval` raised `SyntaxError` on
the `\u{1}` token.
