# 119. A named extra passes every "first named child" selector

**Lesson:** Before writing `children().find(|c| c.is_named() && c.kind_id()
!= Comment)` — or trusting one that exists — read the grammar's `extras`
list. An extra is placed anywhere the parser is between tokens, and when
it is *named* it is indistinguishable from a value to a selector that
only excludes comments. Define the grammar's extras once as a predicate
(`not_extra`), route every "first real child" and "next real sibling"
read through it, and `rg` for the inline spelling so a new site cannot
reintroduce the gap. Do not reason about where the extra "can" appear:
dump the shape that places it where the selector looks — a `\` joining
a comment-only row lands as a *statement* sibling, where a `\` that
continues code never does (cf. lesson 95).

The failure is silent because the selector returns a node of the wrong
kind and every consumer downstream has a sane answer for "not the kind I
wanted": `None`, `false`, the catch-all arm. Nothing panics, the metric
moves by a line or two, and only a fixture that holds the extra in that
position shows it.

**A `\` run before a parenthesised docstring hid the string** (#1830,
PR #1862). tree-sitter-python lists `line_continuation` in `extras` as
a named node. `unparenthesized_once` took the first named non-comment
child of the `parenthesized_expression` and found the `\`, so the
statement was no bare string: its parentheses read as code and billed
`()` as a Halstead operator, `(4, 3, 2, 0)` for a four-row docstring
whose every row is a comment. The issue named two sites; the fix found
a third (`first_parameter_name`, which lost the receiver of a
`def __init__( \` and so the DLOC of its attribute docstrings) and the
planning claim that the two statement-sibling scans were safe was
refuted by one dump; `python_documentation_string_run`'s look-ahead
was pinned by no test until a mutation sweep found it. `not_extra`
serves the four AST sites; the LOC-local copy of the selector was
replaced by the AST helper it duplicated.
