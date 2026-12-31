# Run verification on a disposable copy

**Accepted.** Contributors and agents need to check working changes without overwriting files.
Python binding tests replace the native extension and install into an environment. Compilation can
update dependency locks. Failed snapshot tests can leave pending files. Restoring files after a
check could discard work made during the run.

`make verify` runs the local `make ci` stages in a temporary directory outside the checkout.
Platform matrices and workflow-only jobs still run separately on
[GitHub Actions](https://docs.github.com/en/actions). Set
`TMPDIR` to a filesystem with room for a cold build. Initialize the top-level corpus submodules
beforehand. The copy uses a private [Git](https://git-scm.com/docs) index and detached `HEAD`,
with the original object stores as read-only inputs. It copies working files independently of the
index, including local edits, non-ignored untracked files and ignored `man/*.1` pages. Initialized
nested submodules follow the same procedure. Unresolved index conflicts and links outside the
checkout block verification.

The gate creates a fresh environment from `uv.lock` and disables snapshot updates. The checks can
populate shared tool caches and download dependencies. The temporary tree holds final outputs and
the editable Python extension. The gate checks the copied candidate before execution and compares
both trees with the initial state on success. A source, revision or index change invalidates the
result. A failed run leaves the original work in place. On interruption the verifier stops the
active process group before cleanup. If it cannot confirm termination it retains the directory.
Confirm ownership and that its processes have stopped before manual cleanup.

This verifies the working tree of a trusted project. It provides no sandbox for arbitrary commands
or absolute paths. Local ignored configuration and installed build outputs are excluded. Use
inspection alone when running tests is prohibited. Keep `make pre-commit` for in-place checks
and explicit `cargo xtask` for man-page regeneration.

## Reuse intermediate builds

Repeated cold verification spends most of its time compiling dependencies. To opt in, create a
private, empty scratch directory as shown in [CONTRIBUTING.md](../../CONTRIBUTING.md). Supply its
absolute path in `BCA_VERIFY_CACHE`. Use a trusted local filesystem, a separate directory per
checkout and a separate directory for each simultaneous run. Keep it outside the repository.

The marker binds the directory to the checkout. Creating `candidate/` exclusively reserves the
cache for the run. If that directory exists, stop: an earlier verifier may still be running.
Use a new cache when ownership or completion is unclear. Never share build artifacts across trust
boundaries. A cache is disposable; a cold run is the control when investigating stale output.

[Cargo's build directory](https://doc.rust-lang.org/cargo/reference/config.html#buildbuild-dir)
stores intermediates in `build/`, partitioned by workspace path hash. The temporary source tree has
a stable path but fresh file timestamps so a same-size edit with a restored timestamp triggers a
rebuild. Source copies, the index, final target directory and Python environment are recreated on
each run. The gate never reuses a verdict. Compare elapsed time and compilation counts on the same
revision with identical checks. Use `make verify-test` to exercise cache ownership and stale inputs.
