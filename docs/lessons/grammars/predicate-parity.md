# 35. Two predicates classifying the same node must agree

**Lesson:** When refactoring or extending a per-language classification
predicate, walk the *other* predicates that classify the same nodes. The
minimum cross-walk is in
[`grammar-dispatch.md` §7](../../development/grammar_dispatch.md). The
reusable diagnostic is a parsed fixture asserting **both** predicates
agree: parse a source containing the node, locate every occurrence by
kind_id, and assert each predicate's verdict per occurrence.

`Checker::is_string`, `Getter::get_op_type`, `Checker::is_call`,
`Checker::is_func_space`, and the per-metric body walkers all classify
the same nodes through parallel `matches!()`. When two that should agree
disagree, output drifts silently — `find string` reports a node Halstead
calls `Unknown`, or the reverse. Neither predicate looks wrong read in
isolation; the disagreement surfaces only by walking the cross-product
of (node kind, predicates that classify it).

**TypeScript `String2` agrees with `is_string`, disagrees with
`get_op_type`** (#313, surfaced during #299 review).
`impl_js_family_is_string!(Typescript)` matches `String`, `String2`, and
`TemplateString`, so a `String2` node — the `string` type-keyword alias
— is counted by `find string` and contributes to Halstead string-operand
totals. But the TS `impl_js_family_get_op_type!` invocation's
`operand_extras` omits `String2`, so the same node is `TokenRole::
Unknown` to the Halstead walker. JS, MozJS, and TSX all include it; only
TS does not. The drift predates #299 — the four pre-refactor impls had
the same asymmetry — but the macro consolidation made the parity table
legible enough for a reviewer to spot it.

That paragraph describes the state at #313, and both languages later
resolved the disagreement the *other* way: #1261 dropped the type keyword
from TS's `is_string` (and TSX's `String3`) rather than adding it to
`operand_extras`, and #1474 did the same for PHP's `String2`. A keyword
is not a literal in either predicate, which is the resolution to reach
for when the cross-walk turns one of these up.

**A token arm narrowed without its slot predicate** (#1540). The first
draft of the fix narrowed Perl ABC's `=~` arm so that a bound
substitution (`$x =~ s///`) no longer scored as a test by use. Because
`perl_condition_scores_itself` still listed `=~` as scoring itself, the
slot paid nothing, and `if ($x =~ s///)` fell from 1 to 0. The fix that
shipped gates both on one shared predicate. A perturbation of each side
fails a different subset of tests.
