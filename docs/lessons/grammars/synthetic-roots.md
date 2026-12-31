# 9. The grammar's root may not be `Unit` — push a synthetic wrapper

**Lesson:** Never trust the root node's `kind()` to be the language's
canonical translation-unit kind. When adding or auditing a language,
verify the file-level `FuncSpace` is anchored to the parser's **full
input range** and carries the language's `Unit` kind, not the kind of
whatever the parser happened to return. Assert `blank ≥ 0` for every
fixture in the corpus — the invariant is cheap and catches this whole
class plus arithmetic errors in the LOC computation itself.

Grammars normally return `translation_unit` / `source_file` / `program`
at the root. When input contains constructs the grammar cannot parse,
the parser can return an `ERROR` root or promote an inner declaration
instead. Code adopting the root's span as the file's `FuncSpace` then
reports that inner declaration's span as the file's LOC while child
traversal still aggregates `ploc` from the whole file, violating
`blank = sloc − ploc − only_comment_lines ≥ 0`.

**`tree-sitter-mozcpp` promotes inner declarations on partially
unparseable C/C++** (#80, `dc09eb3`). Four DeepSpeech files reported
nonsense: `model.hh` gave `kind=namespace, sloc=1, ploc=55, blank=−109`,
and both Cython-generated `pywrapfst.cc` files gave a `struct` or
`function` root with `blank` in the tens of thousands negative — frozen
into snapshots long enough to read as background noise.
`getopt_win.h` had been quietly *excluded* from the snapshot test for
the same root cause; the fix re-includes it. The fix pushes a synthetic
`Unit` space at the bottom of the state stack whenever the root kind is
not `Unit`, anchored to the parser's full input range.
