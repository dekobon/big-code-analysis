# 83. A categorical proxy for a positional property is wrong in both directions

**Lesson:** Ask what property the computation actually depends on and
read *that*, even when a category is already in hand and agrees on every
input you have. When replacing a proxy, check **both directions** before
sizing the fix: a one-line `debug_assert` probe in the shared path, run
over the whole suite
(`cargo test --workspace --no-fail-fast 2>&1 | rg -o "PROBE \w+"`, since
a firing probe fails its target and cargo stops at the first one that
fails), enumerates which grammars really reach a
supposedly-unreachable branch, once a direct test has shown the probe
can fire ([`testing.md`](../../development/testing.md), "Prove a
reachability probe can fire"). Treat "this per-part value exceeds the
whole" as a hard invariant worth asserting outright.

Both failures are silent, because the value stays a plausible number,
and they have **opposite sign** — so an aggregate over mixed input can
look untroubled while individual entries are wrong.

**`Sloc` keyed its row count on `is_unit` instead of the span's end
column** (#1067). The unit branch computed `end - start` and every other
span `end - start + 1`; both are proxies for "does the end position sit
at column 0, so the final row contributes no characters?". The unit
branch was correct only because a trailing newline pushes tree-sitter's
root onto a phantom extra row — so source stopping mid-line lost its last
row, a one-line unterminated file reported `sloc == 0`,
`mi::inputs_are_empty` short-circuited all three MI formulas to `0.0` for
a real file, and `cloc + ploc > sloc` for input as ordinary as
`b"fn f(){}\n/// x"`. The other direction was already in the repository
and had never been questioned: tree-sitter-perl's `function_definition`
swallows the newline after the closing brace of a file's last `sub`, so
the unconditional `+ 1` credited a row that sub does not occupy. **Two
accepted snapshots recorded a per-function `sloc` larger than the whole
file's** — an impossible value, checked in and passing.
tree-sitter-bash reaches the same shape.

The input class was unreachable from every in-tree harness, which is why
it survived — see the normalisation map in
[`testing.md`](../../development/testing.md). The documented rustdoc
example at `src/spaces.rs` was itself demonstrating the bug in the
published docs.

**The same proxy, one file over** (#1163): `FuncSpace::new` and
`Ops::new` branched the end-row `+ 1` on `SpaceKind::Unit`, which is a
statement about *nodes ending at column 0* — true of the root, and also
true of a Perl `sub` that is the last item in its file. That sub
reported a span ending a line past its own parent unit and past EOF, the
class of past-EOF span arithmetic behind the release `usize` underflow
in #1051. Keying on the end column deletes the branch outright.
