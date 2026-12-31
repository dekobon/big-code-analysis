# 121. A commit on the current tip can revert the tip, and ancestry will not say so

**Lesson:** A commit whose parent is the current tip can carry, as its
own edit, the old contents of files the tip's recent commits changed:
its diff silently reverts whatever landed between the branch's fork
point and the tip, and `git log` shows an intact chain. The fix's
commits stay ancestors of `main`; only their *effect* is gone.
Ancestry proves nothing about preservation; the diff does. Before
merging a PR whose branch was re-pointed at a tip that moved, compare
`git diff --name-only <base> <head>` against the files the PR is about
and account for every file outside its stated scope; a one-commit PR
that touches 169 files for a documentation restructure is the shape.
Treat a submodule checkout that disagrees with HEAD after a `pull` as
a symptom, not noise: the gitlink moved under a working copy that did
not. A squash *merge* is not the explanation: a squash merges, it does
not overwrite, and the reversal was already inside the PR's own diff,
which is also where it was visible.

**PR #1844 undid PR #1843 under a documentation title** (#1828
reopened). The docs restructure was cut from the commit before the
`nargs` fix; its one commit named the fix's tip as its parent, was
created 40 s after that tip merged, and landed 17 minutes later as a
169-file change whose diff against that parent restored the older
contents of every file #1843 had touched: the role tables, checkers,
getters, metrics and their tests (614 deletions across five sampled
files alone), the CHANGELOG and book entries, lesson 117 of the time,
and the corpus gitlink. How the stale contents reached that commit is
not in the record; what is in the record is that the PR's own diff
listed the files. Found the next day while planning unrelated work,
from a working copy whose submodule checkout disagreed with HEAD. The
repair re-applied the fix's diff with a three-way `git apply` and
resolved two prose conflicts; nothing needed recovering, only
re-applying.
