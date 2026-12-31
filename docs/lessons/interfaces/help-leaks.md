# 77. Issue references in a `///` doc comment leak into `--help` and the man pages

**Lesson:** `AGENTS.md` carries this as an editing principle: issue and
PR references go in `//` maintainer comments, never in a `///` doc
comment on a clap type, and any edit to a clap help/about/value doc must
be followed by `cargo xtask` with the regenerated `man/` pages in the
same commit.

A `///` on a CLI type is user-facing **twice**: clap derives every help
string from it, and the checked-in man pages are generated from the same
definitions.

**A doc-accuracy fix leaked `(since #661)` into `bca metrics --help`**
(#841). Rewording the `///` on `MetricsFormat::Text` to correct a stale
claim kept an issue reference in the doc text. clap surfaced it in `bca
metrics --help` *and* `bca ops --help` (which share the format enum), and
both man pages drifted. The leak survived several waves of a batch fix:
the two gates that catch it — the
`help_text_carries_no_issue_references` test and the man-page drift check
— were both masked by an unrelated tooling mistake that suppressed the
gate's real exit status.
