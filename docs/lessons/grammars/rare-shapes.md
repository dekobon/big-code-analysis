# 68. A branch that looks unreachable may need a non-obvious grammar shape

**Lesson:** When a defensive mirror fix's guarded branch seems
unreachable, do not skip the test — instrument the predicate (a
temporary `eprintln!` at the call site) and sweep candidate grammar
shapes empirically until one fires. **Childless and zero-width leaves are
the usual culprits**, and they appear in positions the source text does
not advertise: command substitutions, heredocs, interpolation wrappers.
If after a genuine sweep nothing reaches the branch, document that
analysis at the call site rather than shipping a vacuous test — but
treat "unreachable" as a hypothesis to disprove, not a default.

**The Bash `Loc` leaf arm omitted `check_comment_ends_on_code_line`**
(#547, `492b86d6`). Every other `Loc` impl — Elixir most directly,
sharing the exact `child_count() == 0` leaf-gating shape — calls the
reclassification helper before inserting a row into `ploc.lines`; Bash
did not, so a row carrying both a comment and code was double-credited
and `blank` undercounted. The fix is one line, but proving it looked
impossible: an ordinary `# comment` runs to end-of-line and routes
through the `is_comment_after_code_line` path, never the leaf arm.
Sweeping ~20 candidate Bash shapes with the predicate instrumented
surfaced the trigger — `echo "$(\n  # c\n)"`, where tree-sitter-bash
emits a **zero-width `word` leaf on the same physical row** as the
comment inside the command substitution. With that input the test fails
on revert and passes with the fix.

This is the find-the-trigger counterpart to lesson 52, where an arm that
*looks* live is dead because of pre-order ordering.
