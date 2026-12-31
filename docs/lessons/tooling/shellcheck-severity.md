# 16. shellcheck's default severity is `style`, not `warning`

**Lesson:** Re-run `shellcheck` against the actual file set *before*
trusting an issue body's category list — the body may have been authored
at a non-default severity or simply missed style-tier findings. As an
issue author, paste the raw output rather than a hand-curated list. As a
fix agent, run the tool at default severity on each target file and
reconcile; divergent extras are in scope and belong in the same commit,
or `make shellcheck` will not exit clean afterwards.

`shellcheck` defaults to `--severity style`, looser than its formal
`[warning]` tier, so `make shellcheck` fails on `SC2006` (legacy
backticks) and similar style-only findings — not just the SC2086 /
SC2164 family people associate with shell lint.

**Issue #165 enumerated SC2164 / SC1083 / SC2086 only**, but the actual
failures included SC2006 backticks in `generate-grammars/generate-mozcpp.sh`
and `generate-mozjs.sh`. The fix landed all four categories in one commit
(`532a6d0`); the conversions were mechanical, but a fix agent treating
the issue body as authoritative would have missed them.
