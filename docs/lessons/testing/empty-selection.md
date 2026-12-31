# 73. A filter that silently matches nothing is load-bearing

**Lesson:** Before fixing a predicate or pattern that silently matched
nothing, enumerate every consumer of the shared mechanism and ask what
each consumer's behaviour *becomes* once the match starts working — the
answer may be a design decision to surface, not a mechanical fix. When
tests fail after such a fix, bisect against the pre-fix binary before
blaming the environment, and treat "this test only passed because of the
bug" as an expected finding.

The surrounding system equilibrates around the bug. Other consumers, the
test suite, and even the project's own config come to depend on the
non-matching, so fixing it un-masks all of them at once and the fallout
presents as unrelated failures far from the changed line.

**The bare-relative glob fix changed explicit-file-seed semantics**
(#726, `1a2c5f29`). `mk_globset` compiles one globset consumed by two
sites: the directory-walk filter (matching `./`-anchored paths) and the
explicit-file-seed filter (matching the seed as spelled). Stripping the
leading `./` so `dir/**` finally worked for walks also made the repo's
own `.bcaignore` (`./**/tests/**`) match the absolute fixture path
`cli_smoke` names via `--paths` — seven tests went red with "0 files
matched". Those tests had passed only because the bug kept `./`-anchored
patterns from matching anything, and the fix forced a genuine design
decision the bug had been hiding: explicit file seeds now bypass the
exclude deny-set, following the ripgrep/fd convention.

**Two overlapping causes made the failures look environmental** (#726).
The first failure in the fresh worktree *was* environmental —
uninitialized submodules. After `git submodule update --init`, the same
seven tests still failed, now with "0 files matched": a second, distinct
cause behind the same test names. The misattribution broke only by
bisecting against the pre-fix binary — stash the fix, rebuild, re-run the
exact failing command, restore. The clean binary analyzed the file; the
fixed one refused.
