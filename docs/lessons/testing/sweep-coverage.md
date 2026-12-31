# 94. A sweep that finds nothing only rules out what its predicate can express

**Lesson:** When a measurement reports no violations, state the
*predicate* it evaluated, not the conclusion it suggests. "No file
breaches `ploc <= sloc`" is not "no file is miscounted", and the gap
between them is invisible because the sweep's own output looks
exhaustive — a big denominator reads as thoroughness regardless of what
was asked. Before trusting a negative result to size a fix, write down
the defect's expected signature and check the predicate can represent
it: a defect that moves two quantities by the same amount in opposite
directions cannot violate an inequality between them, and one confined
to a language the corpus does not cover cannot appear at any denominator
at all. Where the predicate cannot express the signature, say what was
measured and what it therefore does not cover.

A negative result is load-bearing in a way a positive one is not. It
sets the test bar, the snapshot expectation, the changelog wording and
whether the change is scheduled at all, and each of those decisions
inherits the unstated scope. Nothing rechecks it later: the sweep is
usually run once, during triage, and the number is quoted from the issue
body from then on.

**234,791 spaces, and the wrong question** (#1423). The C-family
`PreprocArg` arm credited a macro body's rows by the raw end row rather
than by `Node::end_line`, over-crediting one row whenever the body ends
at column 0. The issue was filed "not currently observable", on a sweep
finding 0 of 234,791 spaces across 14,450 files violating `ploc <= sloc`
or `cloc <= sloc`. Both inequalities are blind to this defect by
construction: it moves one row from `blank` into `ploc`, so their sum is
unchanged and neither bound can be violated. The first run of the fix moved
a DeepSpeech snapshot — `left_test.cc`, `ploc 344 → 343` — which the
"latent, not live" framing had said to expect none of.

The second way a sweep's scope goes unstated is a corpus that cannot
contain the subject: the sibling fix predicted snapshot churn "for any
Bash corpus file with a heredoc", and not one of the submodule's 1,610
snapshots is shell-derived (#1412, and lesson 74 for the mechanism).

A gate is a sweep too. `check-test-lang-gates` printed `OK` while a test
helper was gated out of a build its Go-only caller compiled in. It asked
only whether a helper is ever compiled *without* a language it needs,
never whether it is compiled wherever a caller is, though the derivation
already listed `go` among the helper's needs (#1528).

**A perturbation sweep whose anchor stopped matching perturbs nothing**
(#1401). Four `CONST.replace(old, new)` anchors fell out of step with a
rustfmt re-indent, so the sweep ran the unperturbed code and reported
`0 -> []` for arms that had each failed a test an hour earlier. The
predicate it answered was "does *this file* fail a test", and the file
was the original; `docs/development/testing.md` now asks for `old != new`.
A dump read for the parent you came looking for answers an equally
narrow question: #1706's `catch (var e)` showed its parent only once
dumped alone, and #1720's fourth `for` parent, `abstract_type`, only in
the review's one-line dump (`docs/development/grammar_dispatch.md` §6).

**"No helper was over the raised limit" measured who offends, not who
is no longer guarded** (#1747). A path-scoped `cyclomatic = 40` over
`src/metrics/{abc,cognitive,cyclomatic,loc}/*.rs`, priced with
`--explain-threshold`, showed 0 new offenders. Every helper sharing
those files had moved from 15 / 50k to 40 / 150k, the nearest at 46.5k
effort and free to triple before anything fires. *Offenders at the new
limit* cannot express *headroom surrendered*; the pricing that answers
it takes the offender set at the **old** limits with the raised
population released, which the comment now reports.

**A relation whose right side contains its left cannot be false**
(#1700). The derived relation `DocComment ⊆ Comment ∪ DocComment`
replaced the Checker-level `is_doc_comment ⇒ is_comment` and passed
every table and node by the definition of the union. Perturbing
`is_comment` failed the separate Checker-against-rows comparison and
not the relation; the relation was removed and the Checker implication
restored as a forward.
