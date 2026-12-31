# Isolating agent work in worktrees

How a skill that fans work out to child agents keeps each one in its own
checkout, verifies it got there, and cleans up. It is for the
orchestrating skills under `.claude/skills/` (`batch-fix`,
`improve-crate`, `cleanup-crate`, the audits) and for anyone running
them from OpenCode or Claude Code. The shared rules in
[`AGENTS.md`](../../AGENTS.md) ("Working boundaries") apply to every agent; this
document is the protocol those skills follow to honour them.

## Three modes

- **Worktree mode**: each mutating child gets its own
  [git worktree](https://git-scm.com/docs/git-worktree) and branch, so
  children can run in parallel. Choose it when the runtime can start a
  child in a directory the orchestrator names or allocates.
- **Branch mode**: mutating children share the orchestrator's working
  directory and therefore run strictly one at a time, each on a
  feature branch. Choose it when a child cannot be started elsewhere.
- **Shared read-only mode**: children that write nothing (the audit and
  scan skills) may run in parallel in one checkout. No child switches
  branches, cleans or resets while a reader is running, and the
  orchestrator compares status and contents before and after review.
  Preserve any existing edits. Freeze the candidate while readers work.

The orchestrator decides the mode and tells each child which one it is
in. A child never infers it from its path.

## Worktree mode protocol

1. **Allocate.** Either the orchestrator creates the worktree and
   branch at the revision the child should start from
   (`git worktree add -b <branch> <path> <base>`, or OpenCode's
   worktree facility) and records the absolute path, branch and base
   commit; or the runtime allocates one at launch (in Claude Code,
   `isolation: worktree` on the Agent call, or a subagent definition
   carrying it). Never both: a preallocated path handed to a launch
   that allocates its own produces two worktrees and a child that
   cannot match its prompt.
2. **Hand over.** With orchestrator allocation, put the absolute path,
   the branch and the base commit in the child's prompt and start the
   child there (move its session into the worktree, or require absolute
   paths on every file tool). With runtime allocation, the prompt names
   the base commit and the branch pattern only; the child reports its
   `git rev-parse --show-toplevel`, `--abbrev-ref HEAD` and
   `rev-parse HEAD` before writing anything, and proceeds only if the
   orchestrator's instructions already cover what it reports (the base
   commit matches, the branch is not `main` / `master` / detached, the
   root is not the orchestrator's directory).
3. **Verify before writing.** Check root, branch, full `HEAD` and clean status.
   Whichever allocation was used, the child
   aborts without editing anything unless its root and branch are the
   ones it was told or was told to expect. `main`, `master` and a
   detached `HEAD` are always disallowed.
4. **Stay put.** The child does not switch branches, `cd` to another
   checkout, or write outside its worktree. Every file-tool call takes
   an absolute path under the verified root: a relative path resolves
   against the session's directory, which may be the orchestrator's.
5. **Bootstrap once.** A fresh worktree has neither the integration
   corpora nor the Python venv; `make worktree-setup` is idempotent and
   runs before the first `make pre-commit`.
6. **Include earlier work.** The coordinator starts each dependent group
   at the current verified integration tip and supplies its full revision.
7. **Leave cleanup to the user.** A child never removes or prunes
   worktrees. `git worktree remove` is denied to agents by this repository's
   permission rules (a deny, not an ask, so no per-run approval exists),
   so the orchestrator lists the worktrees it created, with path, branch
   and merged / unmerged / dirty state, in its final summary and the
   user removes them. A runtime-allocated worktree is the runtime's to
   remove; report any it leaves behind. A worktree the
   orchestrator did not create is left alone.

Start with at most two concurrent writers. Check disk space, build capacity and file ownership
before increasing concurrency. Never exceed six worktree children. Without authorized integration
and isolation, keep edits with one writer in the assigned checkout.

## Branch mode protocol

1. The orchestrator verifies a clean tree (`git status --porcelain` is
   empty) before starting each child. Stop on unexpected state. Never discard changes.
2. It creates the child's feature branch from the integration branch's
   current tip and names it in the prompt. Allocate a fresh name on collision.
3. The child verifies its branch exactly as in worktree mode, and never
   runs `git checkout`, `git switch`, `git clean` or `git reset` itself.
4. Mutating children run one at a time. Launching two against one
   directory corrupts both.

## Merging a child's branch

Merge only after every child in a wave has returned and only into a
clean integration checkout. If another worktree holds that branch, stop and verify ownership.
A worktree can outlive its worker. Check for unrelated changes even after a successful merge.
