# 95. Error recovery inserts tokens that `is_missing()` does not flag

**Lesson:** A guard meant to skip what the parser invented rather than
what the author wrote must key on **width** (`start_byte() ==
end_byte()`), not on `Node::is_missing()`. Prove it with one malformed
fixture per grammar the guard covers. Do not assume the trap needs
invalid input: grammars cannot parse every valid program, and they
recover from the gap the same way. The inverse trap is a *real* token
that recovery wraps in an `ERROR` it marks as an extra: a sibling helper
written to step over comments steps over the token too. Skip
`is_extra() && !is_error()` only, and prove it with a fixture whose
recovery puts an `ERROR` between the subject and the token the helper
looks for.

When tree-sitter recovers from a parse error, it can insert a token the
source lacks, such as a `;`, a `)` or an identifier. The inserted token
has zero width. Most are flagged MISSING. Some grammars' recovery also
builds zero-width identifiers *without* that flag. A classifier treats
either kind as an ordinary leaf, so the result is a plausible count,
not an error. Fixtures written from code the grammar handles never
contain one.

**An operand spelled `""` in every language** (#1546).

- Every getter that classified identifiers billed an inserted identifier
  as an empty-text operand. An inserted `;` or `)` became a second
  operator.
- Most instances were *valid* C++ that tree-sitter-cpp 0.23.4 cannot
  parse, such as a `typename` functional cast used as a statement, or the
  templated destructor call `dfs_state->~DfsState<FST>()`. There were
  roughly 9,900 inserted `;` across DeepSpeech.
- The obvious fix, skipping `is_missing()` nodes, cleared C++ but left C#
  and Elixir billing `""`, because their recovery builds the identifier
  unflagged. A sweep with one malformed fixture per grammar showed it.
  `compute_halstead` now skips any zero-width node, since a zero-width
  node spells no token.
- Width answers "was a token written", not "is the input malformed":
  valid trees contain zero-width nodes too, such as an empty Bash heredoc
  body.

**A stray `,` before `=>` hid a real token inside an extra** (#1572).
`(name, => 1)` is valid Perl — consecutive commas are legal, and `=>`
quotes only the word immediately to its left, so `name` is a call — but
the grammar recovers by wrapping the `,` in an `ERROR` flagged
`is_extra()`. The key-position predicate's `next_non_extra`, written to
look past comments, skipped it and quoted `name` as a hash key. The
fix's review caught it; the helper now passes over comments only, as
the rule `perl_not_is_key` beside it already did.
