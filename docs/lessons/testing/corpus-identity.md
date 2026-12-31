# 97. A before/after on a rebuilt corpus measures the corpus

**Lesson:** When re-deriving a calibrated default after a metric
definition changes, measure the rebuilt corpus with the previous release
binary as well as the new one, and attribute each row's movement to the
metric or to the sample before touching a limit or a published table.
Record the corpus — repositories, commit SHAs, exclusion globs — in the
repository, so the next re-derivation has an identical sample to run
both binaries against instead of a comparable one.

A percentile of a sampled corpus moves with the sample. A metric change
and a sample change present identically — the per-language rows moved —
and the issue that asks for the re-derivation presupposes the first
cause, because the metric change is what prompted it. Without the
old-binary run on the same files there is nothing to separate the two,
and the stale-looking rows read as drift to correct.

**The `halstead.effort` default survived a re-derivation that looked
like a 5× drift** (#1569). #1140's 43-repository corpus had never been
recorded, so a comparable 41-repository one was rebuilt. Against the
book's rows it moved 2–5× (C# 4.6×), and the issue's own evidence called
Java's rationale "off by about 5×". Run with the v2.3.0 binary on the
identical rebuilt files, the vocabulary changes moved p97.5 by at most
47% (Python) and the median-language flag rate from 2.23% to 2.20%:
almost all of the movement was the change of repositories. The default
stayed at 50,000, the book's column was regenerated from the new
corpus, and the corpus is recorded in
`docs/development/threshold_corpus.md`.

**A walk timed against `main` credited nineteen commits to one**
(#1761, PR #1788). The platform-reuse fix was measured base-against-head, where
base was `main` and head carried every earlier commit of the batch,
700 lines of them in `src/vcs/`; the "4.7% faster non-bare" it reported
could not be attributed to platform reuse. Against the isolated
control — the same tree with only the `_with_cache` call reverted —
non-bare timings were unchanged within noise (the per-commit rebuild
there is one `statx` from page cache), while bare elapsed time fell
from 3.97 to 3.43 seconds, about 14% (1.16× speedup). The syscall
counts, measured with the same revert, were already isolated.
