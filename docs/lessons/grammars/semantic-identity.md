# 57. A structural AST shape is not a semantic identity check

**Lesson:** When a metric's correctness hinges on *identity* — which
object, which name, which symbol — and the source text is available,
compare the bytes with `code.get(start..end)`. Reserve structural
pattern-matching for structural questions ("is this an attribute
access"). A shape-only proxy passes every test whose fixtures happen to
use the expected identity and silently mis-handles every other receiver;
if you must approximate, document it as an under-approximation and prove
the boundary with a fixture using a *foreign* receiver. Do not reach for
`to_string_lossy()` here (lesson 43). When a grammar folds a reserved
word into the name kind, gate by text in every position the word can
occupy and exclude only the positions the language specification allows
it as a name — not the one kind the issue happens to name.

"An `Attribute` whose first child is an `Identifier`" *looks* like
`self.x`, but it is equally `db.x` and `logger.x`. The shape answers "is
this an attribute access", never "whose attribute is it" — and when the
source bytes are already threaded through the metric, the proxy is not
even cheaper.

**Python NPA counted every `obj.x = …` as a class attribute** (#412,
`a06a07fa`). `python_lhs_is_self_attribute` classified an assignment LHS
purely structurally and never read the receiver, though `code` was in
scope. A `Service.__init__` wiring `self.name` alongside `db.connection`
and `logger.level` reported three class attributes instead of one —
dependency-injection wiring, the most common shape of `__init__`,
inflated NPA directly. The fix matches receiver bytes against
`PYTHON_SELF_RECEIVERS`, borrowing from `code` so the slice doubles as
the dedup key, and separates `self.f.g = 1` (an attribute on `self.f`)
from `self.g = 1` — a distinction the structural proxy could never make.

**Groovy billed its primitive types as operands** (#1568). The grammar
has no primitive node: `int` is a `type_identifier` in a declaration but
a plain `identifier` in `int.class` and in an uninitialised `int t`, so
the issue's proposed `type_identifier`-only gate would have left half
the shapes diverging from Java. The fix classifies the nine spellings by
text wherever they appear and excludes the name positions the Groovy
spec permits — after a member-access operator (`x.int`, `x?.int`,
`x*.int`, `x::int`) and as a map or named-argument label (`[int: 1]`,
`f(int: 1)`) — pinned by a Java-twin test on shared declarations and by
the class-literal rows in one shared expectation table.

**A lexical path lookup chose a file's own history over the bytes it
analysed** (#1764, PR #1788). `HistoryIndex::get_for_path` strips the canonical
work tree lexically, so a lexical-first lookup that canonicalized only
on a miss returned the wrong history: a tracked
`a.py` replaced in the work tree by a symlink to `b.py` *is a key*, so
the lexical hit returned `a.py`'s one commit where the bytes under
analysis were `b.py`'s two. A lexical index hit does not establish
which file supplied the bytes; a final-component `lstat` can detect
the symlink, but resolving its target is the `canonicalize` the lookup
was trying to skip. The per-file call stayed, profiled at under one
percent of the wall, and
`file_level_block_follows_the_path_the_bytes_came_from` pins the case.
