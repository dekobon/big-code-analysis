# 8. Integration snapshot drift hides in the submodule, not the parent

**Lesson:** `AGENTS.md` carries the four-step submodule discipline as
policy — clean `cargo test` from a fresh tree, accepts committed *inside*
the submodule, those commits pushed to its remote, and the parent
recording the new SHA in the **same commit** as the fix. The incident
below is why step four is not a follow-up and why re-running integration
tests after any rebase is not paranoia.

**`ed8adb6` lost 4 of its 69 cognitive snapshot accepts.** The sibling
boolean-sequence fix landed on parent `main` with a submodule pointer
bump to `4c2a17c2`, which contained all 69 accepts. Later,
`dekobon/big-code-analysis-output` was force-pushed onto a chain that
rebased away the cognitive accepts and kept only the Halstead NaN/Inf
ones (`8bb237d`). The parent still referenced `4c2a17c2`, which no
longer existed on the remote — submodule fetch failed outright on a
fresh clone. After repointing, four correctly-accepted snapshots were
missing: `farcreate.cc`, `farcompilestrings.cc`, `viewer.js`, and
`build.rs`. The fix itself was never broken; the snapshots proving it
were stranded by history rewrites.
