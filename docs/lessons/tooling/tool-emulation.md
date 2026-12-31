# 98. An emulated tool's specification is its source, not its manual

**Lesson:** When a metric reproduces another tool's reading of the
source — which comments a documentation generator publishes, which
blocks it attaches, which statements it descends into — derive the rule
from that tool's implementation: the source itself, not a summary or an
excerpt of it, along the path the tool actually runs from its entry
point. Then confirm the result by running the tool. Use the manual to
find where to look, not as the rule. Name the tool that
really reads the language (tsc for TypeScript, not JSDoc), cite the
function or file the rule came from beside the code, and treat "as
<tool> does" in a comment or doc as a claim to re-verify whenever the
rule changes.

A manual documents the common case and the features its authors chose
to explain, and a summary of the source keeps the same parts. The edges
a metric has to get right — an empty block, a construct the tool
silently skips, a file shape it refuses — are stated in another section
or only in the code. An emulation built from either agrees with the tool
on every case it was told about, so its tests pass and review reads it
as faithful, until someone reads the code in full or runs the tool.

**One section of a manual, reversed by another** (#1597, PR #1609).
C-family `dloc` dropped in-body doc comments on the strength of
Doxygen's "documentation at other places" section, which excepts the
body of a function. The same manual defines an *in-body description*
that Doxygen appends to the function's documentation by default
(`HIDE_IN_BODY_DOCS = NO`), so the rule was backwards for C, C++,
Objective-C and MozCpp. TypeScript made the neighbouring mistake: it
followed JSDoc's "more than 3 stars will be ignored", but tsc reads
TypeScript's doc comments, and its `isJSDocLikeText` accepts `/***`.

**A summary of the source has the manual's gaps** (#1597, PR #1609).
Lua's rule was built from excerpts of LDoc's `parse.lua` and `lang.lua`,
cited both, and passed its tests. Read in full by the next review, it
diverged five ways. LDoc:

- discards a block with no text;
- matches tags only at a line's start;
- reads nothing from a file whose first token is code (without a
  `module()` call);
- documents a named table field, which the rewrite had just stopped
  counting;
- skips a `#!` line before the module block.

The rule also took `comment_contains_tags` for the tag test: an `@`
followed by a letter or digit, anywhere. It is a coarse gate on any `@`;
the tags themselves are parsed line by line with `^%s*@(%w+)`. An
earlier reading of the shebang case went to the lexer, which tokenizes
`#!`, but `parse.lua` skips the shebang to the first comment before
those tokens matter. Ruby's rule had the manual's gap instead. The book
said YARD reads a `when` body, but YARD's processor descends only into
constructs a handler names, so nothing in a `case`, `begin` or loop body
is read. RDoc's metaprogramming marker, meanwhile, is exactly `##`, not
any `##…` run.

**A plan read from the source still had premises the tool refuted**
(#1613). The attachment rule for fourteen languages was planned from
each tool's source before any tool ran. Running them reversed premises
the plan stated as settled: rustc attaches *every* outer doc comment
above an item, not only the last, and attaches one above `use`;
JSDoc's `@license` does not stand alone, and `/** d */ foo();`
produces no doclet while `x = 1` does; Doxygen reads past `#include`
and documents a file-scope `FOO(bar);` as a function. The Doxygen ones
could not have surfaced from the corpus, whose C++ doc blocks are all
attached, so "no snapshot moved" was consistent with every wrong
reading there. A source-only verification — Kotlin here, with no
`kotlinc` or Dokka to run — is a recorded deviation, not a confirmation.
