# 66. A control-flow construct with no dedicated grammar kind escapes every kind-based dispatcher

**Lesson:** Audit command-dispatched languages (Tcl, iRules, shell-like
grammars) for builtins that are control flow, recognise them out-of-band
by their leading word, and locate sub-parts by **structural position**
rather than a fixed index so detection survives optional option/flag
prefixes. Add a fixture scoring above the base and test-via-revert that
the arm fires, and add it in every layout the grammar splits
differently — a construct with no node of its own has no fixed shape
either, so the same source can reach the recogniser as one command or
as several depending on where the newlines fall. See
[`grammar-dispatch.md` §9](../../development/grammar_dispatch.md).

The gap is not a missing enum arm — the *kind* the dispatcher would need
does not exist for that construct in that grammar at all. Cousin of
lesson 61, where the semantic role transfers but the node kind does not.

**Tcl `switch` contributed zero complexity** (#467, `867d9753`). The Tcl
cognitive and cyclomatic impls dispatch on dedicated kinds
(`If`/`Elseif`/`While`/`Foreach`/`Catch`), but Tcl's `switch` is a
generic `command` whose first word happens to be `switch` — so a
three-arm `switch` scored cognitive `0.0` and cyclomatic `1.0` against
the equivalent C `switch`'s `1.0` / `3.0`. The fix detects it by the
command's `name` field and counts non-`default` arms. Crucially the arm
list is located by structural position — the sole trailing `braced_word`
argument — not a fixed child index, because the optional `-exact` /
`-glob` / `--` options and the matched value precede it; a positional
index would have broken on every option-form switch (lesson 53's failure
mode).

**The same `switch` arms scored differently by line layout** (#1318).
The Tcl grammar breaks the arm list into `command` nodes at newlines, so
`pattern body pattern body` on one line is one command carrying three
arguments and written one arm per line is two commands carrying one
each. The #1318 rescue that keeps an arm command's braced *body* a
script read every argument of that command as a body, which billed a
`{}` around the second pattern of a one-line `switch -regexp` and
nothing around the same pattern on its own line. Tcl pairs the list
positionally with no marker on either half, so an argument's role is its
index parity — a place §3's "never by index" inverts, because the
index is the grammar's only encoding of the role. The multi-line fixture
alone had passed throughout.
