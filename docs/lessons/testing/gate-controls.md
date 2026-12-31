# 104. A gate that cannot go red is not a gate, and three ways to build one

**Lesson:** A scheduled job that nobody reads until it files an issue
has exactly one channel to the maintainer, and every defect between the
tool's exit code and that channel is a silent pass. Before trusting
such a job, perturb each link: feed the step a failing exit and watch
the job go red; feed the reporting step fixture results at the path the
tool *actually* writes and watch it file; feed the file filter a
selection and `--list` what it chose. A step whose exit status is a
pipeline's needs `set -o pipefail` on GitHub's default `bash -e` shell,
which does not set it; a reporting script that reads a result path
needs that path confirmed against the tool, not against its own
`--output` argument; and a glob that selects nothing selects nothing
quietly.

The job's conclusion is not evidence. A green quarterly run with a
138-byte artifact and a 68-second duration is a run that did nothing,
and both of those numbers were visible in the run list. This is lesson
80's rare-trigger gate and lesson 91's prove-it-goes-red rule applied
to the *reporting* path rather than the check itself. (cf. lessons 80,
91)

**The mutation-testing job reported success after doing no work**
(#1710). `cargo mutants … | tee target/mutants/mutants.log` under the
default `bash -e` shell took `tee`'s exit status, so the alias error
that killed cargo-mutants in 68 seconds reported success on the
2026-10-01 run. The step that files the issue read
`target/mutants/missed.txt`, a path cargo-mutants never writes — it
nests `mutants.out/` under `--output` — so no outcome of any run could
have reached the tracker. And `-f src/metrics/` matched no file,
because a `-f` glob containing `/` is matched against the whole path;
a run that reached selection would have mutated only `checker.rs` and
`getter.rs`, and none ever did. Three independent defects, and the
first two each hid the third: a run that never started, or whose
result nobody is told about, cannot show a selection that is too
small. `cargo mutants --list` with the workflow's exact arguments —
which nobody had run — showed it: 196 mutants, every one in those two
files. The repair's harness ran the two `run:` bodies under plain
`bash -e` with a stub `cargo` and `gh`, so deleting the `pipefail`
failed three of its cases. It was first kept outside the tree, beside
the captures, which is lesson 80's failure in miniature: a check that
never runs again. It is `utils/mutation-workflow-test.py` now, under
`make mutation-workflow-test`, with the pipefail perturbation built
into it. The layout question was
answered by a run with an unmatched `--examine-re`, which creates the
output directory and exits in seconds.

**The repaired gate then could not finish, and a timeout would have
filed nothing either** (#1726). The fixed glob selected 3812 mutants
for a serial run against a six-hour runner cap, and a cancelled step
is not a `failure()`, so the issue step's condition was false on the
one outcome that was now likely. The reviewers' first fix was a
report job that reverse-engineered each shard's fate from an uploaded
`target/mutants/` tree, and every review round found another state it
mis-read: the download action flattens a single matching artifact,
`sort | head` dies under `pipefail`, a cancelled job still uploads its
partial results. The design that survived joins the status to the
results *at the source*: the shard writes one summary after
cargo-mutants returns, refusing the one contradiction that would mean
a masked exit, and anything that stops it writing reads downstream as
"not complete" by construction rather than by enumeration. That half
lives in `utils/mutation-report.py` under `make mutation-report-test`,
which is lesson 80's rule applied to this very workflow.
