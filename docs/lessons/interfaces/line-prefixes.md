# 69. A line-prefix parser must disambiguate structural markers from body content

**Lesson:** Enumerate the content that can masquerade as each structural
marker and disambiguate by **parser state** (position in the grammar),
never by the prefix in isolation. And a regression test for a prefix
collision is only real if its fixture actually produces the colliding
prefix — verify by revert, because a fixture one character short passes
against the bug and guards nothing.

**The unified-diff scorer dropped deletions and corrupted paths on
`--`/`++` content** (#580; shipped in `dc03417d`, fixed in `4f9f293e`).
`bca vcs jit --diff` parses by line prefix: `+++`/`---` followed by a
space are file headers, and inside a hunk `+`/`-` are body lines. Under
git's single-char prefix, a *deleted* line whose content starts with `--`
and a space (SQL/Lua/Haskell/Ada comments) renders as
`--- this is a comment`, and an *added* line whose content starts with
`++` and a space renders as `+++ foo`. The header arms were checked first and were **not** gated
on "before the first hunk", so the deletion was silently dropped and the
`+++` line silently rewrote the file's path — corrupting both the size
feature and the diffusion path key, the very metrics the feature
computes, on entirely realistic input. The fix gates the header arms on
`!saw_hunk`, which the parser already tracked.

**The first regression fixture was too weak to trigger the bug it
guarded.** The collision needs the *three*-character marker plus a space,
which a body line produces only when its content begins with `--`/`++`
and a space. The remediation's first fixture used content starting with
just `--` (no following space), producing only a two-dash run after the
diff's leading `-` — so it passed against the *unfixed* code.
Test-via-revert exposed it.
