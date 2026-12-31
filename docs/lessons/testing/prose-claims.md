# 84. A factual claim in prose is untested code

**Lesson:** Treat any sentence stating a checkable fact about the code
as an assertion you owe evidence for, and get it as you would for a
test: read the parameter type, run the measurement both ways, enumerate
the call sites with `rg`, verify the panic panics. Each instance below
took under five minutes to settle. Be most suspicious of prose in a
change that is *itself* fixing a wrong claim, of counts ("four call
sites", "13 languages"), which rot silently, and of a comment saying a
fix is *already in place*, which ends the search that would have found
the gap. A comment that **declines** to claim ("probably X, but nothing
enforces it") is the same failure worn as honesty: it reads as a gap
someone already logged, so nobody measures it. When a claim cannot be
pinned, write what was measured and under which conditions.

No gate checks any of it. `cargo test` does not read prose, clippy does
not evaluate it, and a reviewer's eye slides over a plausible sentence —
especially a *rationale*, where the reader checks that the guard exists
rather than that its stated reason is possible.

**Eight wrong claims in one batch, and the cost is a wrong decision**
(#1059, #1066, #1067, #1084). `node_text`'s safety comment described a
UTF-8 char-boundary panic its `&[u8]` parameter cannot raise, and the
fix shipped two *new* false claims of the same kind. `bca.toml`'s
`exclude_tests` comment said the option does not lower `loc.sloc`; it
measured 779 with the manifest against 845 with `--no-config` (#722 had
made it do exactly that), and the file carries the `loc.sloc` cap that
gates the build, so anyone budgeting from the comment got it wrong. The
rest were a test's exclusion rationale, a changelog's two scope claims
and a benchmarking doc's count. Later instances: a Go ABC test citing
"the Rust/Java rule" for a number backwards in all three languages
(#1278), three docs-sweep issues each prescribing a fix that was wrong
by the time it ran (#1711, #1712, #1713), and a review finding that a
`sealed` class may write `public constructor` — a fixture pinned that
invalid program until the compiler source said `private` or
`protected` only (#1828).

**A hedge survived two reviews because it admitted uncertainty**
(#1417). One of the three sets `Stats::settle_excluded_rows` subtracts
was documented as "very probably a subset of `ploc.lines` … but nothing
enforces that". Deleting that subtraction failed **0 of 3,390** lib
tests, where dropping either sibling fails 3 and 1. The remedy was a
`debug_assert_eq!` on the walk, not a fixture.

**A stated reason ages independently of its conclusion** (#1316, #1450
and #1451). Three alterator arms had said since #699 that `CharLiteral`
is an operand, flattened, and absent from `Checker::is_string`, and Go's
rune-literal test cited that as precedent: the exclusion was true, the
operand half had never been implemented, and the comment ended every
audit that reached it. The fix pinned the true half
(`c_family_char_literal_is_not_a_string`) and made the other true.
Paired C# FIXMEs justified a `goto case` over-count by the parity
`conditions == cyclomatic() - 1`; gating either side alone breaks
**zero** tests, because that parity is opt-in fixture policy.
`AGENTS.md`'s rule to re-verify a deferred issue's premises covers
in-source FIXMEs, which are trusted *more* for sitting beside the code.

**A probe's verdict is scoped to the environment it ran on** (#1349
and #1771). A batch note called the Python bindings' directory probe
dead, "verified by probe": on ext4 a directory's `st_size` is 4096, so
the reader gets `EISDIR` unaided, while on btrfs an empty one is 0, on
ZFS 2, and on NTFS all are 0. The guard stayed, and
`analyze_path_raises_is_a_directory_for_an_empty_directory` fails with
`None` on those filesystems once it goes. "`git init` runs the hook on
git 2.55" was true from 2.46 and false on the host's 2.34.1, where an
init-then-pin hostile-config test would have passed against the unfixed
helper. The tests PR #1788 landed discriminate through a `user.name`
sentinel no git version can make vacuous.

**A signature constraint that only the callee honours** (#1748). A doc
said a future grandparent read would have to change a core's signature
"which both public forms call, so neither can grow it alone"; either
form could call `parent.parent()` before calling the core. A signature
bounds what the callee reads, not what callers read on the way in, and
no test can see a read that changes no answer.
