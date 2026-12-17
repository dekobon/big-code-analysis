// Per-language metric and AST modules deliberately consume the macro-
// generated tree-sitter token enums via `use crate::*` and `use Foo::*`
// inside match expressions — explicit imports would list dozens of
// variants per arm and obscure the per-language token sets that are the
// point of these files. Allowed at the module level rather than per
// function so the per-language impl blocks stay readable.
#![allow(
    clippy::enum_glob_use,
    clippy::match_same_arms,
    clippy::struct_field_names,
    clippy::wildcard_imports
)]
// Metric counts (token, function, branch, argument, etc.) are stored as
// `usize` and crossed with `f64` averages, ratios, and Halstead scores
// across the cyclomatic / MI / Halstead computations. The `usize as f64`
// and `f64 as usize` casts are intentional and snapshot-anchored — every
// site is bounded by the count it came from. Allowing the lints at the
// module level keeps the metric arithmetic legible.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
// `Loc` is the one metric that computes on tree-sitter *span
// coordinates* rather than on its own accumulators, and a row index
// arriving from a parse is attacker-controlled through the source
// layout. #1051 was a `usize` underflow of exactly this shape — a Rust
// doc comment at EOF drove `end - 1` below zero, panicking in debug and
// wrapping to `usize::MAX` in release, from an input as small as
// `/// x`. Warning here forces every span adjustment to be explicitly
// saturating, checked, or annotated, rather than relying on a bound
// that holds only until a grammar changes shape.
//
// Deliberately scoped to `loc` rather than to `src/metrics/`: the other
// metrics contribute 244 hits, all of them `+=` on their own counters,
// which is not this bug class and would bury it (#1152).
#![warn(clippy::arithmetic_side_effects)]

use crate::checker::Checker;
use crate::lang_helpers::python::python_is_block;
use std::fmt;

use crate::macros::implement_metric_trait;
use crate::*;

// Collapse the `usize::MAX` sentinel that `*_min` fields are
// initialised to on `Default` into `0`, so a never-observed space
// serializes to a meaningful number rather than `18446744073709551615`.
// Mirrors `tokens::Stats::tokens_min`'s guard.
#[inline]
fn min_or_zero(v: usize) -> u64 {
    if v == usize::MAX { 0 } else { v as u64 }
}

/// Number of physical source rows covered by a span running from the
/// 0-based `start_row` to the 1-based inclusive `end_line`.
///
/// The subtlety is not here — it is in which row counts as the last
/// one, and that rule lives once, in [`Node::end_line`]: a span whose
/// end position sits at column 0 stops *before* that row contributes a
/// single character, so the row belongs to whatever follows. Both
/// callers take `end_line` straight from the node, so this is plain
/// subtraction rather than a second copy of the rule.
///
/// Keying on the end column rather than on "is this the unit?" is what
/// fixed issue #1067 here and #1163 in `Node`: the unit/non-unit split
/// assumed the unit always ends at column 0 (false for un-newline-
/// terminated input, which then lost a row) and that nothing else ever
/// does (false for Perl, whose last `sub` gained one).
///
/// Requires `end_line >= start_row`, which tree-sitter guarantees for a
/// single node's own span. The `debug_assert` pins that in tests; the
/// `saturating_sub` decides what release does if it is ever violated
/// anyway. Zero is the right answer there — an inverted span covers no
/// rows. Note what this does *not* buy: `sloc()` already clamps with
/// `saturating_sub`, so a wrapped value could not have escaped as
/// `usize::MAX` either. It would have escaped as `sloc: 0` for a
/// non-empty file, and on into MI's SLOC term — a wrong number surfacing
/// far from its cause, which is how #1051 was reported.
#[inline]
fn span_rows(start_row: usize, end_line: usize) -> usize {
    debug_assert!(
        end_line >= start_row,
        "span_rows: end_line {end_line} < start_row {start_row}"
    );
    end_line.saturating_sub(start_row)
}

mod dloc;
mod line_set;

#[cfg(test)]
mod documentation_tests;

use dloc::Dloc;
use line_set::LineSet;

/// The `SLoc` metric suite.
#[derive(Debug, Clone, PartialEq)]
pub struct Sloc {
    start: usize,
    // 1-based inclusive last line of the span, from `Node::end_line`.
    // Storing the resolved line rather than the raw end row plus its
    // column keeps the "does the final row count" rule in one place.
    end_line: usize,
    // Physical rows removed from this space's span by `exclude_tests`
    // pruning. `sloc` is the lone loc sub-metric computed by span
    // subtraction rather than node-by-node accumulation, so a pruned
    // subtree (which a `continue` in the walk suppresses for every
    // accumulated metric) leaves the span untouched. We record each
    // pruned subtree's rows here and subtract the cardinality in
    // `sloc()` so SLOC drops in step with `ploc`/`cloc`/`lloc`
    // (issue #722).
    //
    // A set rather than the counter this was until #1417, because rows
    // shared with retained code have to be identifiable and removed
    // before the subtraction — see `Stats::settle_excluded_rows`. It is
    // the single source of truth; there is no cached count to fall out
    // of step with it, matching what `ploc`/`cloc` already gave up
    // when they became bitsets (#1109).
    excluded_rows: LineSet,
    sloc_min: usize,
    sloc_max: usize,
}

impl Default for Sloc {
    fn default() -> Self {
        Self {
            start: 0,
            end_line: 0,
            excluded_rows: LineSet::default(),
            sloc_min: usize::MAX,
            sloc_max: 0,
        }
    }
}

impl Sloc {
    /// The `SLOC` metric value for this space (source lines, including blanks and comments).
    #[inline]
    #[must_use]
    pub fn sloc(&self) -> u64 {
        // This metric counts the number of physical lines this space
        // occupies, including blanks and comments.
        let span = span_rows(self.start, self.end_line);
        // Subtract the rows belonging to `exclude_tests`-pruned subtrees
        // (issue #722). `saturating_sub` is defensive: the set is
        // clamped to the span and its rows are a subset of it, but a
        // future caller that records a row outside the span must not
        // wrap to `u64::MAX`.
        span.saturating_sub(self.excluded_rows.len()) as u64
    }

    /// Records the rows of a pruned (`exclude_tests`) subtree so that
    /// `sloc()` drops in step with the node-accumulated loc sub-metrics.
    /// The arguments are the pruned node's own start row and
    /// `Node::end_line`, so the rows recorded follow the same rule the
    /// enclosing span was measured with.
    ///
    /// A *set* rather than the running count this kept until #1417. A
    /// pruned item can share its first or last physical row with a
    /// retained sibling — `fn a() {} #[cfg(test)] mod t { … }` is one
    /// row, of which nothing is removed — and a count cannot tell that
    /// row from one the prune really took, so `sloc()` fell below
    /// `ploc()`. The set also makes two pruned siblings on one row
    /// subtract that row once instead of twice.
    ///
    /// The rows recorded here are the pruned node's *whole* span;
    /// [`Stats::settle_excluded_rows`] is what takes the shared ones
    /// back out, once the retained sets for this space are complete.
    #[inline]
    pub(crate) fn exclude_span(&mut self, start_row: usize, end_line: usize) {
        // `end_line` is the 1-based inclusive last row, so the last
        // 0-based row is `end_line - 1`. Guarding here rather than
        // leaning on `insert_range`'s inverted-span return, which would
        // need `end_line - 1` computed first: at `end_line == 0` that
        // saturates to row 0 and records a row the node does not
        // occupy, and an empty span is not an inverted one.
        if end_line <= start_row {
            debug_assert!(
                end_line == start_row,
                "exclude_span: end_line {end_line} < start_row {start_row}"
            );
            return;
        }
        // Exact under the guard — `end_line > start_row >= 0` gives
        // `end_line >= 1` — and saturating for the module's
        // `arithmetic_side_effects` warning, which cannot see that.
        // The row count inserted is `span_rows(start_row, end_line)`,
        // byte-identical to the count this used to add.
        self.excluded_rows
            .insert_range(start_row, end_line.saturating_sub(1));
    }

    /// The `Sloc` metric minimum value. See `min_or_zero` for the
    /// `usize::MAX` sentinel guard.
    #[inline]
    #[must_use]
    pub fn sloc_min(&self) -> u64 {
        min_or_zero(self.sloc_min)
    }

    /// The `Sloc` metric maximum value.
    #[inline]
    #[must_use]
    pub fn sloc_max(&self) -> u64 {
        self.sloc_max as u64
    }

    /// Folds `other` into `self`, updating the min/max accumulators and
    /// unioning the child's `exclude_tests`-pruned rows.
    #[inline]
    pub fn merge(&mut self, other: &Sloc) {
        // Fold the child's own min/max (not its aggregate `sloc()`), so the
        // granularity of deeply nested function spaces propagates to the
        // root. This matches every sibling metric (cyclomatic, cognitive,
        // exit, nargs, nom, tokens, abc) and fixed issue #437.
        self.sloc_min = self.sloc_min.min(other.sloc_min);
        self.sloc_max = self.sloc_max.max(other.sloc_max);

        // Propagate the child's pruned rows upward so an ancestor's
        // span-based `sloc()` drops by the same rows, mirroring how `Ploc`
        // unions its line-set upward (`Ploc::merge`). The prune hook records
        // each pruned subtree's span only on its innermost enclosing
        // func-space; without this fold a `#[test] fn` inside a retained
        // `impl`/`trait`/closure would shrink only that space's `sloc`,
        // leaving every enclosing space (including the unit, which feeds
        // MI's SLOC term) inflated (issue #741, #722 follow-up). Each
        // ancestor's span already includes the pruned rows exactly once, so
        // subtracting them once per level cannot double-count: pruned
        // subtrees never descend, so a nested pruned item is recorded on a
        // single space and folded up one altitude at a time.
        //
        // Union rather than the `saturating_add` this was until #1417.
        // Addition double-counted two pruned siblings sharing one
        // physical row, and — the reason the fold is safe to leave
        // exactly as it is — the child arrives here already settled
        // against its own retained rows, which the parent's later
        // `settle_excluded_rows` can only narrow further:
        // `child_retained ⊆ parent_retained`, so
        // `(X \ child_retained) \ parent_retained == X \ parent_retained`.
        // The order the two settle in therefore does not matter.
        self.excluded_rows.union_with(&other.excluded_rows);
    }

    #[inline]
    pub(crate) fn compute_minmax(&mut self) {
        // Fold this space's own span unconditionally so containers (Unit,
        // classes) participate in min/max, matching the sibling metrics'
        // convention. Each space runs this before being merged upward, so
        // the guarded form previously here dropped nested leaves (#437).
        self.sloc_min = self.sloc_min.min(self.sloc() as usize);
        self.sloc_max = self.sloc_max.max(self.sloc() as usize);
    }
}

/// The `PLoc` metric suite.
#[derive(Debug, Clone, PartialEq)]
pub struct Ploc {
    lines: LineSet,
    ploc_min: usize,
    ploc_max: usize,
}

impl Default for Ploc {
    fn default() -> Self {
        Self {
            lines: LineSet::default(),
            ploc_min: usize::MAX,
            ploc_max: 0,
        }
    }
}

impl Ploc {
    /// The `PLOC` metric value for this space (physical lines of code, excluding blanks and comments).
    #[inline]
    #[must_use]
    pub fn ploc(&self) -> u64 {
        // This metric counts the number of instruction lines in a code
        // https://en.wikipedia.org/wiki/Source_lines_of_code
        self.lines.len() as u64
    }

    /// The `Ploc` metric minimum value. See `min_or_zero` for the
    /// `usize::MAX` sentinel guard.
    #[inline]
    #[must_use]
    pub fn ploc_min(&self) -> u64 {
        min_or_zero(self.ploc_min)
    }

    /// The `Ploc` metric maximum value.
    #[inline]
    #[must_use]
    pub fn ploc_max(&self) -> u64 {
        self.ploc_max as u64
    }

    /// Folds `other` into `self`, unioning the line set and updating min/max.
    #[inline]
    pub fn merge(&mut self, other: &Ploc) {
        // Union the child's physical lines in, so a line shared with a
        // sibling space is counted once. A word-wise OR rather than an
        // insert per row: a line inside D nested spaces is folded upward
        // D times (#1109).
        self.lines.union_with(&other.lines);

        // Fold the child's own min/max so nested spaces propagate (#437).
        self.ploc_min = self.ploc_min.min(other.ploc_min);
        self.ploc_max = self.ploc_max.max(other.ploc_max);
    }

    #[inline]
    pub(crate) fn compute_minmax(&mut self) {
        // Fold this space's own value unconditionally so containers
        // participate, matching the sibling metrics' convention (#437).
        // Bound once: `ploc()` is a popcount over the whole word array
        // since #1109, not the O(1) `HashSet::len` it used to be.
        let ploc = self.ploc() as usize;
        self.ploc_min = self.ploc_min.min(ploc);
        self.ploc_max = self.ploc_max.max(ploc);
    }
}

/// The `CLoc` metric suite.
#[derive(Debug, Clone, PartialEq)]
pub struct Cloc {
    // Physical lines that are comment-only (no code). Feeds both
    // `cloc()` and the `blank` metric (`sloc - ploc - only.len()`).
    // A set rather than a counter so two standalone block comments on
    // one physical line (`/*a*/ /*b*/`) contribute a single comment
    // line, not one per node (issue #461 follow-up). Each spanned row
    // of a genuine multi-line block comment is a distinct key, so it
    // still counts once per line.
    only_comment_line_starts: LineSet,
    // Physical lines carrying both code and comment (`int x; /*c*/`).
    // A line with several inline block comments (`f(int /*a*/, int
    // /*b*/)`) must contribute a single comment line, not one per
    // node, otherwise cloc can exceed sloc/ploc and push the MI
    // comment ratio above 1 (issue #461). Mirrors `Ploc`'s
    // per-line de-dup via `Ploc::lines`; disjoint from
    // `only_comment_line_starts` by construction.
    code_comment_line_starts: LineSet,
    comment_line_end: Option<usize>,
    cloc_min: usize,
    cloc_max: usize,
}

impl Default for Cloc {
    fn default() -> Self {
        Self {
            only_comment_line_starts: LineSet::default(),
            code_comment_line_starts: LineSet::default(),
            comment_line_end: Option::default(),
            cloc_min: usize::MAX,
            cloc_max: 0,
        }
    }
}

impl Cloc {
    /// The `CLOC` metric value for this space (comment lines, standalone + trailing).
    #[inline]
    #[must_use]
    pub fn cloc(&self) -> u64 {
        // Comments are counted regardless of their placement
        // https://en.wikipedia.org/wiki/Source_lines_of_code
        //
        // Derive from the per-physical-line sets rather than summed
        // counters so co-located comments (standalone or inline) count
        // their shared line once and a comment line shared across
        // merged spaces is not double-counted (issue #461). The two
        // sets are disjoint by construction, but a union is used
        // defensively so a stray overlap cannot inflate the count.
        self.only_comment_line_starts
            .union_len(&self.code_comment_line_starts) as u64
    }

    /// The `Cloc` metric minimum value. See `min_or_zero` for the
    /// `usize::MAX` sentinel guard.
    #[inline]
    #[must_use]
    pub fn cloc_min(&self) -> u64 {
        min_or_zero(self.cloc_min)
    }

    /// The `Cloc` metric maximum value.
    #[inline]
    #[must_use]
    pub fn cloc_max(&self) -> u64 {
        self.cloc_max as u64
    }

    /// Folds `other` into `self`, summing comment counts and updating min/max.
    #[inline]
    pub fn merge(&mut self, other: &Cloc) {
        // Union both per-line sets so a comment line shared across
        // merged spaces is counted once (mirrors `Ploc`'s line union).
        self.only_comment_line_starts
            .union_with(&other.only_comment_line_starts);
        self.code_comment_line_starts
            .union_with(&other.code_comment_line_starts);

        // Fold the child's own min/max so nested spaces propagate (#437).
        self.cloc_min = self.cloc_min.min(other.cloc_min);
        self.cloc_max = self.cloc_max.max(other.cloc_max);
    }

    #[inline]
    pub(crate) fn compute_minmax(&mut self) {
        // Fold this space's own value unconditionally so containers
        // participate, matching the sibling metrics' convention (#437).
        // Bound once: `cloc()` is a `union_len` over both word arrays
        // since #1109, so calling it twice is six array scans per space.
        let cloc = self.cloc() as usize;
        self.cloc_min = self.cloc_min.min(cloc);
        self.cloc_max = self.cloc_max.max(cloc);
    }
}

/// The `LLoc` metric suite.
#[derive(Debug, Clone, PartialEq)]
pub struct Lloc {
    logical_lines: usize,
    lloc_min: usize,
    lloc_max: usize,
}

impl Default for Lloc {
    fn default() -> Self {
        Self {
            logical_lines: 0,
            lloc_min: usize::MAX,
            lloc_max: 0,
        }
    }
}

impl Lloc {
    /// The `LLOC` metric value for this space (logical statements).
    #[inline]
    #[must_use]
    pub fn lloc(&self) -> u64 {
        // This metric counts the number of statements in a code
        // https://en.wikipedia.org/wiki/Source_lines_of_code
        self.logical_lines as u64
    }

    /// The `Lloc` metric minimum value. See `min_or_zero` for the
    /// `usize::MAX` sentinel guard.
    #[inline]
    #[must_use]
    pub fn lloc_min(&self) -> u64 {
        min_or_zero(self.lloc_min)
    }

    /// The `Lloc` metric maximum value.
    #[inline]
    #[must_use]
    pub fn lloc_max(&self) -> u64 {
        self.lloc_max as u64
    }

    /// Records one logical statement.
    ///
    /// Exists so the 23 per-language `Loc` impls name the operation
    /// instead of each reaching into a private field, which also keeps
    /// the module's `arithmetic_side_effects` carve-out to this one
    /// line rather than 36 of them (#1152). Saturating is unreachable —
    /// the count is bounded by the AST's node count — and is the right
    /// answer if it ever were: a pinned `usize::MAX` is a visibly broken
    /// LLOC, where a wrap to 0 reads as a legitimately empty space.
    #[inline]
    fn count_logical_line(&mut self) {
        self.logical_lines = self.logical_lines.saturating_add(1);
    }

    /// Folds `other` into `self`, summing statement counts and updating min/max.
    #[inline]
    pub fn merge(&mut self, other: &Lloc) {
        // Merge lloc lines
        self.logical_lines = self.logical_lines.saturating_add(other.logical_lines);
        // Fold the child's own min/max so nested spaces propagate (#437).
        self.lloc_min = self.lloc_min.min(other.lloc_min);
        self.lloc_max = self.lloc_max.max(other.lloc_max);
    }

    #[inline]
    pub(crate) fn compute_minmax(&mut self) {
        // Fold this space's own value unconditionally so containers
        // participate, matching the sibling metrics' convention (#437).
        self.lloc_min = self.lloc_min.min(self.lloc() as usize);
        self.lloc_max = self.lloc_max.max(self.lloc() as usize);
    }
}

/// The `Loc` metric suite.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Stats {
    sloc: Sloc,
    ploc: Ploc,
    cloc: Cloc,
    lloc: Lloc,
    dloc: Dloc,
    space_count: usize,
    blank_min: usize,
    blank_max: usize,
    /// Whether the file may hold a bare `\`-continuation row, as
    /// [`may_hold_bare_rows`] over the whole source answers: a per-file
    /// hint the walk copies into every space it opens (#1821), `true` by
    /// default. Since #1818 the walk reads the hint once, before its
    /// first node, to decide whether to build the bare-row credit at
    /// all, so nothing reads this copy. It stays for the compute-side
    /// `PartialEq` it is in on purpose (`STABILITY.md`, "Per-metric
    /// `Stats`"; #1821): two spaces of one file always agree, and a walk
    /// with LOC unselected never writes it, so the unselected-metric
    /// contract (`MetricsOptions::with_only`) holds by typed `==` too. Not an output: `Display`, the wire shape
    /// and every accessor ignore it; only `PartialEq` (and `Debug`) see
    /// it, so two spaces with identical rows from files that differ on
    /// this hint compare unequal (pinned by
    /// `loc_stats_partial_eq_sees_the_bare_row_hint_the_wire_form_omits`).
    bare_rows_possible: bool,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            sloc: Sloc::default(),
            ploc: Ploc::default(),
            cloc: Cloc::default(),
            lloc: Lloc::default(),
            dloc: Dloc::default(),
            space_count: 1,
            blank_min: usize::MAX,
            blank_max: 0,
            bare_rows_possible: true,
        }
    }
}

impl fmt::Display for Stats {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "sloc: {}, ploc: {}, lloc: {}, cloc: {}, blank: {}, dloc: {}, sloc_average: {}, ploc_average: {}, lloc_average: {}, cloc_average: {}, blank_average: {}, dloc_average: {}, sloc_min: {}, sloc_max: {}, cloc_min: {}, cloc_max: {}, ploc_min: {}, ploc_max: {}, lloc_min: {}, lloc_max: {}, blank_min: {}, blank_max: {}, dloc_min: {}, dloc_max: {}",
            self.sloc(),
            self.ploc(),
            self.lloc(),
            self.cloc(),
            self.blank(),
            self.dloc(),
            self.sloc_average(),
            self.ploc_average(),
            self.lloc_average(),
            self.cloc_average(),
            self.blank_average(),
            self.dloc_average(),
            self.sloc_min(),
            self.sloc_max(),
            self.cloc_min(),
            self.cloc_max(),
            self.ploc_min(),
            self.ploc_max(),
            self.lloc_min(),
            self.lloc_max(),
            self.blank_min(),
            self.blank_max(),
            self.dloc_min(),
            self.dloc_max(),
        )
    }
}

impl Stats {
    /// Test-only constructor that forces a degenerate `cloc`/`sloc`
    /// pair (here `cloc > sloc`) so callers in other metric modules can
    /// exercise downstream clamps without depending on the parsing
    /// pipeline. `cloc <= sloc` always holds for parsed input after
    /// issue #461, so this state is unreachable through normal use.
    #[cfg(test)]
    pub(crate) fn with_cloc_sloc(code_comment_lines: usize, sloc_end_row: usize) -> Self {
        let mut stats = Stats::default();
        stats.sloc.start = 0;
        // `end_row + 1`: the synthetic span models a real one ending
        // mid-line, so the final row counts and `sloc == sloc_end_row + 1`.
        stats.sloc.end_line = sloc_end_row.saturating_add(1);
        // Inject `code_comment_lines` distinct synthetic code-comment
        // rows. An offset past `sloc_end_row` keeps them disjoint from
        // any real span row, so `cloc()` (the set's cardinality) equals
        // the requested count without colliding with sloc attribution.
        if code_comment_lines > 0 {
            let synthetic_base = sloc_end_row.saturating_add(1);
            // Explicit rather than leaning on `insert_range`'s inverted-span
            // guard: that guard exists to survive a bug, not to serve as a
            // caller's empty case. The `- 1` is exact under the `> 0` test
            // above, which is also what makes the inclusive end well-formed.
            let synthetic_end = synthetic_base
                .saturating_add(code_comment_lines)
                .saturating_sub(1);
            stats
                .cloc
                .code_comment_line_starts
                .insert_range(synthetic_base, synthetic_end);
        }
        stats
    }

    /// Merges a second `Loc` metric suite into the first one
    pub fn merge(&mut self, other: &Stats) {
        self.sloc.merge(&other.sloc);
        self.ploc.merge(&other.ploc);
        self.cloc.merge(&other.cloc);
        self.lloc.merge(&other.lloc);
        self.dloc.merge(&other.dloc);

        // Count spaces
        self.space_count = self.space_count.saturating_add(other.space_count);

        // Fold the child's own min/max so nested spaces propagate (#437).
        self.blank_min = self.blank_min.min(other.blank_min);
        self.blank_max = self.blank_max.max(other.blank_max);
        // `bare_rows_possible` is the walk's per-file hint, the same in
        // every space, so there is nothing to fold.
    }

    /// Seeds the bare-row hint from the walk; see the field's doc.
    #[inline]
    pub(crate) fn set_bare_rows_possible(&mut self, possible: bool) {
        self.bare_rows_possible = possible;
    }

    /// Records an `exclude_tests`-pruned subtree's span so this space's
    /// `sloc()` excludes those physical lines, matching the
    /// node-accumulated loc sub-metrics that the pruning already drops
    /// (issue #722). Called from the walker for the space enclosing each
    /// skipped subtree.
    #[inline]
    pub(crate) fn exclude_test_span(&mut self, start_row: usize, end_line: usize) {
        self.sloc.exclude_span(start_row, end_line);
    }

    /// The `Sloc` metric.
    ///
    /// Counts the number of lines in a scope
    #[inline]
    #[must_use]
    pub fn sloc(&self) -> u64 {
        self.sloc.sloc()
    }

    /// The `Ploc` metric.
    ///
    /// Counts the number of instruction lines in a scope
    #[inline]
    #[must_use]
    pub fn ploc(&self) -> u64 {
        self.ploc.ploc()
    }

    /// The `Lloc` metric.
    ///
    /// Counts the number of statements in a scope
    #[inline]
    #[must_use]
    pub fn lloc(&self) -> u64 {
        self.lloc.lloc()
    }

    /// The `Cloc` metric.
    ///
    /// Counts the number of comments in a scope
    #[inline]
    #[must_use]
    pub fn cloc(&self) -> u64 {
        self.cloc.cloc()
    }

    /// The `Dloc` metric: Documentation Lines Of Code.
    ///
    /// Counts the rows a language treats as documentation — a doc
    /// comment its own tool recognises (`Checker::is_doc_comment`), a
    /// Python docstring, a Perl POD block. Those rows are also comment
    /// lines, so `dloc() <= cloc()`; a language without a documentation
    /// syntax reports `0` (#1597).
    #[inline]
    #[must_use]
    pub fn dloc(&self) -> u64 {
        self.dloc.dloc()
    }

    /// Documentation rows that carry no code: `dloc()` less the rows
    /// `ploc` also holds. A docstring that opens on its `def` row, or
    /// whose closing quote is followed by a statement, shares that row
    /// with code, and the denominator of `mi.sei`'s comment ratio must
    /// keep counting it (#1597).
    #[inline]
    #[must_use]
    pub(crate) fn dloc_without_code(&self) -> u64 {
        let shared = self.dloc.lines.intersection_len(&self.ploc.lines);
        self.dloc.lines.len().saturating_sub(shared) as u64
    }

    /// The `Blank` metric.
    ///
    /// Counts the number of blank lines in a scope
    #[inline]
    #[must_use]
    pub fn blank(&self) -> u64 {
        // `sloc - ploc - only_comment_lines` can go negative when a space's
        // physical and comment line attribution overlaps the span row count
        // (e.g. single-line bodies). `saturating_sub` clamps at 0 (matching
        // the prior `.max(0.0)` on the f64 form) so the serialized value is
        // never negative (#437).
        self.sloc()
            .saturating_sub(self.ploc())
            .saturating_sub(self.cloc.only_comment_line_starts.len() as u64)
    }

    /// The `Sloc` metric average value.
    ///
    /// This value is computed dividing the `Sloc` value for the number of spaces
    #[inline]
    #[must_use]
    pub fn sloc_average(&self) -> f64 {
        crate::metrics::average(self.sloc() as f64, self.space_count)
    }

    /// The `Ploc` metric average value.
    ///
    /// This value is computed dividing the `Ploc` value for the number of spaces
    #[inline]
    #[must_use]
    pub fn ploc_average(&self) -> f64 {
        crate::metrics::average(self.ploc() as f64, self.space_count)
    }

    /// The `Lloc` metric average value.
    ///
    /// This value is computed dividing the `Lloc` value for the number of spaces
    #[inline]
    #[must_use]
    pub fn lloc_average(&self) -> f64 {
        crate::metrics::average(self.lloc() as f64, self.space_count)
    }

    /// The `Cloc` metric average value.
    ///
    /// This value is computed dividing the `Cloc` value for the number of spaces
    #[inline]
    #[must_use]
    pub fn cloc_average(&self) -> f64 {
        crate::metrics::average(self.cloc() as f64, self.space_count)
    }

    /// The `Dloc` metric average value.
    ///
    /// This value is computed dividing the `Dloc` value for the number of spaces
    #[inline]
    #[must_use]
    pub fn dloc_average(&self) -> f64 {
        crate::metrics::average(self.dloc() as f64, self.space_count)
    }

    /// The `Blank` metric average value.
    ///
    /// This value is computed dividing the `Blank` value for the number of spaces
    #[inline]
    #[must_use]
    pub fn blank_average(&self) -> f64 {
        crate::metrics::average(self.blank() as f64, self.space_count)
    }

    /// The `Sloc` metric minimum value.
    #[inline]
    #[must_use]
    pub fn sloc_min(&self) -> u64 {
        self.sloc.sloc_min()
    }

    /// The `Sloc` metric maximum value.
    #[inline]
    #[must_use]
    pub fn sloc_max(&self) -> u64 {
        self.sloc.sloc_max()
    }

    /// The `Cloc` metric minimum value.
    #[inline]
    #[must_use]
    pub fn cloc_min(&self) -> u64 {
        self.cloc.cloc_min()
    }

    /// The `Cloc` metric maximum value.
    #[inline]
    #[must_use]
    pub fn cloc_max(&self) -> u64 {
        self.cloc.cloc_max()
    }

    /// The `Dloc` metric minimum value.
    #[inline]
    #[must_use]
    pub fn dloc_min(&self) -> u64 {
        self.dloc.dloc_min()
    }

    /// The `Dloc` metric maximum value.
    #[inline]
    #[must_use]
    pub fn dloc_max(&self) -> u64 {
        self.dloc.dloc_max()
    }

    /// The `Ploc` metric minimum value.
    #[inline]
    #[must_use]
    pub fn ploc_min(&self) -> u64 {
        self.ploc.ploc_min()
    }

    /// The `Ploc` metric maximum value.
    #[inline]
    #[must_use]
    pub fn ploc_max(&self) -> u64 {
        self.ploc.ploc_max()
    }

    /// The `Lloc` metric minimum value.
    #[inline]
    #[must_use]
    pub fn lloc_min(&self) -> u64 {
        self.lloc.lloc_min()
    }

    /// The `Lloc` metric maximum value.
    #[inline]
    #[must_use]
    pub fn lloc_max(&self) -> u64 {
        self.lloc.lloc_max()
    }

    /// The `Blank` metric minimum value. See `min_or_zero` for the
    /// `usize::MAX` sentinel guard.
    #[inline]
    #[must_use]
    pub fn blank_min(&self) -> u64 {
        min_or_zero(self.blank_min)
    }

    /// The `Blank` metric maximum value.
    #[inline]
    #[must_use]
    pub fn blank_max(&self) -> u64 {
        self.blank_max as u64
    }

    #[inline]
    pub(crate) fn compute_minmax(&mut self) {
        self.sloc.compute_minmax();
        self.ploc.compute_minmax();
        self.cloc.compute_minmax();
        self.lloc.compute_minmax();
        self.dloc.compute_minmax();

        // Fold this space's own blank value unconditionally so containers
        // participate, matching the sibling metrics' convention (#437).
        // `blank()` returns a `u64` already clamped at 0 by `saturating_sub`,
        // so the widening `as usize` cast is lossless (64-bit) and cannot
        // introduce a spurious value here. Bound once: `blank()` popcounts
        // two word arrays since #1109.
        let blank = self.blank() as usize;
        self.blank_min = self.blank_min.min(blank);
        self.blank_max = self.blank_max.max(blank);
    }

    pub(crate) fn init_unit_span(&mut self, start: usize, end_line: usize) {
        self.sloc.start = start;
        self.sloc.end_line = end_line;
    }

    /// Drops every recorded PLOC / CLOC row that lies outside this
    /// space's own `sloc` row span.
    ///
    /// That bounds `ploc` and `cloc` by the span, which is what the
    /// `debug_assert!` below states. It is *not* the same as pinning
    /// the public `ploc() <= sloc()`: `sloc()` subtracts
    /// `exclude_tests`-pruned rows, and can still come out below `ploc`
    /// — see the assertion's comment and #1417.
    ///
    /// A grammar's error recovery synthesises **zero-width tokens one
    /// row past the last row the file has**: an unterminated Bash
    /// heredoc gets a `heredoc_end` at `(3, 1)..(3, 1)` in a two-row
    /// file, an unterminated Elixir / Lua / Groovy string gets its
    /// closing quote the same way. Those tokens are childless, so they
    /// reach the leaf branch of a language's catch-all arm, which
    /// inserts a raw `start` row — and here that `start` *is* the
    /// phantom row. [`Node::end_line`] already encodes "a node whose
    /// end column is 0 does not occupy the row it ends on"; nothing
    /// encoded the same rule for a node that *begins* past the span, nor
    /// applied it to the raw end row `init` hands the comment arms — so a
    /// comment ending at column 0 of the row past the last one (Perl POD
    /// running to end-of-file without `=cut`) counted that row as a
    /// comment. The clamp removes both.
    ///
    /// `ploc > sloc` is a contract violation rather than a rounding
    /// artifact: [`Stats::blank`] saturates at 0, so the clamp there
    /// hides it while a consumer computing `ploc / sloc` gets a ratio
    /// above 1. Ten of the twenty-odd languages reproduced it on
    /// truncated input before #1398 — a per-arm skip would have been
    /// ten edits that still could not cover a grammar whose recovery
    /// shape nobody sampled, so the rule lives once, here, keyed on the
    /// span every language already reports.
    ///
    /// **Input whose tree stays inside the file's rows is untouched, and
    /// a clean parse does not guarantee that**: Perl POD at end of file
    /// and Ruby's unterminated `<<~` heredoc both parse without an error
    /// node and still move. Over the `pdf.js`, `DeepSpeech` and
    /// `serde` corpora exactly one of 1,876 files moves, and it is a
    /// real bug fixed rather than a real row lost:
    /// `DeepSpeech/parse_valgrind_suppressions.sh` leaves a MISSING `}`
    /// at `(58, 1)` of a 57-row file, so its `ploc` drops 36 → 35 and
    /// `blank` rises 6 → 7. No snapshot covers it — `snapshots/` holds
    /// only the C-family files — so the integration suite is silent
    /// about the one case that proves the fix reaches ordinary trees.
    /// Do not read a green snapshot run as evidence of no effect.
    ///
    /// The clamp's one latent hazard is the mirror image: a unit whose
    /// span is *shorter* than the file. That happens today for a file
    /// ending in a blank row (`"package m\n\n"` reports `unit 1..1`),
    /// and is harmless only because a trailing blank row reaches
    /// neither line set. Nothing pins `unit.end_line >= line_count` —
    /// `tests/parity/space_span_containment.rs` asserts
    /// `unit == (1, line_count)`, but none of its fixtures ends in a
    /// blank row — so a grammar that ever credited such a row to PLOC
    /// would have it deleted here silently.
    pub(crate) fn clamp_line_sets_to_span(&mut self) {
        let start = self.sloc.start;
        let span = span_rows(start, self.sloc.end_line);
        // `end_line` is the 1-based inclusive last row of the span, so
        // the last 0-based row it covers is `end_line - 1` — exact
        // wherever the span is non-empty, which is what `span == 0`
        // selects against. `(1, 0)` is the inverted range
        // `LineSet::retain_range` reads as "keep nothing", and it is
        // what the empty file's `0..0` needs: retaining `0..=0` there
        // would keep a row the file does not have.
        //
        // That last branch is defensive rather than live. The three
        // walks that reach `span == 0` (an empty file, and the two
        // whitespace-only root contracts) all arrive with both line
        // sets already empty, so `(0, 0)` here is byte-identical over
        // every corpus input — measured. `a_zero_span_keeps_no_row`
        // below is therefore a direct `Stats` test rather than a
        // fixture, per `docs/development/testing.md`: it is the only shape
        // that can tell the two spellings apart.
        //
        // The corpus measurement is the weaker half of that claim, and
        // `line_set`'s module header retracts one of exactly this shape
        // as having been wrong *and* load-bearing (#1398). The stronger
        // half is structural: `span == 0` needs a space opened on a
        // genuinely zero-width node at column 0, and every language's
        // `is_func_space` matches compound productions — never a raw
        // token, never `is_error` / `is_missing` — while a MISSING node
        // is always a single terminal.
        //
        // Either way the absence is not what should hold the branch,
        // because `retain_range(1, 0)` *clears* both line sets: whatever
        // arrived is gone, and the parent never recovers it, since a
        // child is clamped before `Ploc::merge` lifts it. That clear is
        // also what makes the two assertions at the end of this function
        // vacuous here — they compare against `span`, so both read
        // `0 <= 0` no matter what was destroyed. Assert before the
        // clear, where the question can still be answered.
        let (first, last) = if span == 0 {
            debug_assert!(
                self.ploc() == 0 && self.cloc() == 0,
                "zero-span space reached the clamp holding {} ploc / {} cloc \
                 row(s); clearing them here would lose them silently",
                self.ploc(),
                self.cloc()
            );
            (1, 0)
        } else {
            (start, self.sloc.end_line.saturating_sub(1))
        };
        self.ploc.lines.retain_range(first, last);
        self.cloc.only_comment_line_starts.retain_range(first, last);
        self.cloc.code_comment_line_starts.retain_range(first, last);
        // Retained with the two cloc sets it is a subset of.
        self.dloc.lines.retain_range(first, last);
        // The last set is the `exclude_tests`-pruned rows, and it is
        // clamped for the same reason as the other four rather than
        // because anything is known to put a row outside the span
        // there: a pruned node lies inside the space that recorded it,
        // so this is expected to be a no-op. What it buys is the
        // premise `X ⊆ span` that makes `settle_excluded_rows`'s
        // `ploc() <= sloc()` a theorem rather than an observation —
        // without it a stray row would turn `sloc()` negative-by-
        // saturation and fire an assertion in the wrong pass (#1417).
        self.sloc.excluded_rows.retain_range(first, last);

        // The invariant the clamp establishes, asserted on the path
        // every walk takes for every space rather than only on the
        // fixtures the regression tests name — 821 of the workspace's
        // tests reach it.
        //
        // Against the span, deliberately, and kept that way now that
        // [`Stats::settle_excluded_rows`] asserts the stronger
        // `ploc() <= sloc()` form (#1417). The two say different
        // things: this pair localises a failure to the clamp itself,
        // where `sloc()`'s subtrahend is not yet settled and could not
        // be blamed.
        //
        // `ploc()` and `cloc()` popcount their word arrays (#1109):
        // O(words) per space, the same order as the `compute_minmax` that
        // follows, where per node it would be the quadratic shape #1122
        // removed. The message repeats the call, but an assertion's
        // message arguments are evaluated only on the failing branch.
        debug_assert!(
            self.ploc() <= span as u64,
            "ploc {} exceeds the {span} row span it was clamped to",
            self.ploc()
        );
        debug_assert!(
            self.cloc() <= span as u64,
            "cloc {} exceeds the {span} row span it was clamped to",
            self.cloc()
        );
    }

    /// Removes from the `exclude_tests`-pruned row set every row that
    /// retained code or comments also occupy, so `sloc()` subtracts only
    /// the rows the prune genuinely took (#1417).
    ///
    /// `Sloc::exclude_span` records a pruned subtree's whole span, and
    /// its first or last physical row can carry a retained sibling —
    /// `fn a() {} #[cfg(test)] mod t { … }` is one row that stays. The
    /// walk cannot know that when it prunes, because the retained rows
    /// of the enclosing space are still arriving; this pass runs once
    /// per space at finalization, when they are all in.
    ///
    /// All three retained sets are subtracted, but only two of them can
    /// move the answer, and that is worth stating rather than hedging:
    /// `code_comment_line_starts` is a subset of `ploc.lines` by
    /// construction. Its only writers are the two `add_cloc_lines` arms,
    /// both gated on `ploc.lines.contains(start)` already being true,
    /// and `check_comment_ends_on_code_line`, whose per-language call
    /// sites every one insert that same row into `ploc.lines` on the
    /// next statement. `Stats::merge` unions both sets and
    /// [`Stats::clamp_line_sets_to_span`] retains both over one range,
    /// so no later pass can separate them. Deleting the third
    /// subtraction therefore fails no test and *cannot* — measured at 0
    /// of 3,390 lib tests, where dropping either of the other two fails
    /// 3 and 1. It stays as defence against a future call site that
    /// forgets the PLOC insert, and the `debug_assert_eq!` opening the
    /// body is what keeps that defence honest: without it the line is
    /// unreachable weight whose loss nothing would ever notice.
    ///
    /// Ordered after [`Stats::clamp_line_sets_to_span`], which
    /// establishes the premise: with `P`, `O`, `C` and the pruned set
    /// `X` all inside the span `S`, the residual `X' = X \ (P ∪ O ∪ C)`
    /// is disjoint from `P ∪ O ∪ C`, so `|X'| + |P ∪ O ∪ C| <= |S|` and
    /// `sloc() = |S| - |X'| >= max(ploc(), cloc())`. That is what the
    /// assertions below pin — on every space of every walk, so they are
    /// the real evidence the fix holds across all twenty languages
    /// rather than only on the fixtures the regression tests name.
    ///
    /// [`Stats::blank`] keeps its `saturating_sub`: `P` and `O ∪ C` may
    /// overlap on a code-and-comment row, so no lower bound on
    /// `sloc - ploc - |O|` follows from the above.
    pub(crate) fn settle_excluded_rows(&mut self) {
        // The premise that makes the third subtraction below redundant,
        // pinned on every space of every walk because it is a property
        // of all the `check_comment_ends_on_code_line` call sites at
        // once and no single fixture can reach them.
        debug_assert_eq!(
            self.ploc
                .lines
                .union_len(&self.cloc.code_comment_line_starts),
            self.ploc.lines.len(),
            "a row carrying both code and a comment must also be a code row"
        );

        // Disjoint field paths, so the shorthand borrows cleanly.
        let excluded = &mut self.sloc.excluded_rows;
        excluded.subtract(&self.ploc.lines);
        excluded.subtract(&self.cloc.only_comment_line_starts);
        excluded.subtract(&self.cloc.code_comment_line_starts);

        debug_assert!(
            self.ploc() <= self.sloc(),
            "ploc {} exceeds sloc {} after settling",
            self.ploc(),
            self.sloc()
        );
        let cloc = self.cloc();
        debug_assert!(
            cloc <= self.sloc(),
            "cloc {} exceeds sloc {} after settling",
            cloc,
            self.sloc()
        );
        // Every documentation row is a cloc row (#1597) — `add_comment_rows`
        // bills both, `add_positional_comment` re-bills billed comment rows —
        // and MI's subtractions rely on it. Compared as sets, not counts: a
        // stray row would grow the union while leaving `dloc() <= cloc()`.
        #[cfg(debug_assertions)]
        {
            let mut comment_rows = self.cloc.only_comment_line_starts.clone();
            comment_rows.union_with(&self.cloc.code_comment_line_starts);
            debug_assert_eq!(
                comment_rows.union_len(&self.dloc.lines),
                comment_rows.len(),
                "a dloc row outside the cloc sets after settling (dloc {}, cloc {})",
                self.dloc(),
                cloc
            );
        }
    }
}

#[doc(hidden)]
/// Per-language computation of the lines-of-code metrics.
pub(crate) trait Loc
where
    Self: Checker,
{
    /// Walk `node` and update `stats` with this metric for the language
    /// implementing the trait.
    /// `code` is the source, for the arms that classify a node by its
    /// bytes — a doc comment is told from a plain one by its opening
    /// marker in most grammars (#1597). `ancestors` is the chain the
    /// walker descended through: the C-family and JVM-family arms read
    /// it to tell a declaration in a loop header from one in the loop
    /// body (#1084).
    fn compute<'a>(
        node: &Node<'a>,
        code: &[u8],
        ancestors: Ancestors<'a, '_>,
        stats: &mut Stats,
        is_func_space: bool,
    );

    /// How a bare `\`-continuation row in padding is credited for this
    /// language, or `None` where the grammar keeps the row inside a
    /// node (Python's `line_continuation`, which its arm bills) or has
    /// no such row. The walk reads this once, before the first node,
    /// and runs the credit for every node ahead of [`compute`](Self::compute):
    /// the nine languages that splice `\` + newline away in the lexer
    /// name their comment kinds here rather than each calling the scan.
    fn bare_rows() -> Option<BareRowPolicy> {
        None
    }
}

mod continuation;
mod shared;
pub(crate) use shared::*;

// Real defaults — Loc counts on these "languages" would conflate
// comments / preproc directives with executable code; treating them
// as 0 is the documented behaviour. Audited in #188.
implement_metric_trait!(Loc, PreprocCode, CcommentCode);

mod bash;
mod c;
mod cpp;
mod csharp;
mod elixir;
mod go;
mod groovy;
mod irules;
mod java;
mod javascript;
mod kotlin;
mod lua;
mod mozcpp;
mod mozjs;
mod objc;
mod perl;
mod php;
mod python;
mod ruby;
mod rust;
mod tcl;
mod tsx;
mod typescript;

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::similar_names,
    clippy::doc_markdown,
    clippy::needless_raw_string_hashes,
    clippy::too_many_lines
)]
mod tests {
    use crate::test_support::{check_metrics_only_shim, metrics_verbatim, space_verbatim};

    use super::*;

    check_metrics_only_shim!(check_metrics, Loc);

    /// A `Stats::default()` that never sees an observation must not leak
    /// the `usize::MAX` sentinel for any of the LOC `_min` accumulators
    /// (`sloc_min`, `ploc_min`, `lloc_min`, `cloc_min`, `blank_min`,
    /// `dloc_min`).
    /// The getters collapse the sentinel to `0.0` so JSON never emits
    /// `1.8446744e19`.
    #[test]
    fn loc_empty_file_min_is_zero() {
        let stats = Stats::default();
        assert_eq!(stats.sloc_min(), 0);
        assert_eq!(stats.ploc_min(), 0);
        assert_eq!(stats.lloc_min(), 0);
        assert_eq!(stats.cloc_min(), 0);
        assert_eq!(stats.blank_min(), 0);
        assert_eq!(stats.dloc_min(), 0);
    }

    /// `Display` writes every accessor under its own label, in this
    /// order, comma-separated. The table restates the pairing; the two
    /// literal fragments anchor it to counts read off the fixture.
    #[cfg(feature = "python")]
    #[test]
    fn stats_display_labels_every_accessor() {
        check_metrics::<PythonParser>("# note\ndef f():\n\n    return 1\n", "foo.py", |metric| {
            let s = &metric.loc;
            let rendered = s.to_string();
            // expected: four physical lines; the `def` and the `return`
            // are code, the first line a comment and the third blank.
            assert!(rendered.starts_with("sloc: 4, ploc: 2, "), "{rendered}");
            assert!(rendered.contains(", cloc: 1, blank: 1, "), "{rendered}");

            let fields = [
                ("sloc", s.sloc().to_string()),
                ("ploc", s.ploc().to_string()),
                ("lloc", s.lloc().to_string()),
                ("cloc", s.cloc().to_string()),
                ("blank", s.blank().to_string()),
                ("dloc", s.dloc().to_string()),
                ("sloc_average", s.sloc_average().to_string()),
                ("ploc_average", s.ploc_average().to_string()),
                ("lloc_average", s.lloc_average().to_string()),
                ("cloc_average", s.cloc_average().to_string()),
                ("blank_average", s.blank_average().to_string()),
                ("dloc_average", s.dloc_average().to_string()),
                ("sloc_min", s.sloc_min().to_string()),
                ("sloc_max", s.sloc_max().to_string()),
                ("cloc_min", s.cloc_min().to_string()),
                ("cloc_max", s.cloc_max().to_string()),
                ("ploc_min", s.ploc_min().to_string()),
                ("ploc_max", s.ploc_max().to_string()),
                ("lloc_min", s.lloc_min().to_string()),
                ("lloc_max", s.lloc_max().to_string()),
                ("blank_min", s.blank_min().to_string()),
                ("blank_max", s.blank_max().to_string()),
                ("dloc_min", s.dloc_min().to_string()),
                ("dloc_max", s.dloc_max().to_string()),
            ];
            let expected = fields
                .iter()
                .map(|(label, value)| format!("{label}: {value}"))
                .collect::<Vec<_>>()
                .join(", ");
            assert_eq!(rendered, expected);
        });
    }

    /// Parses `source` with `PerlParser` and asserts the resulting tree has
    /// no `ERROR` nodes. Use alongside metric assertions whose expected
    /// values would happen to match what an error tree produces — a parse
    /// regression in tree-sitter-perl could otherwise leave such tests
    /// silently green.
    #[cfg(feature = "perl")]
    #[cfg(test)]
    fn assert_perl_parses_cleanly(source: &str) {
        use crate::traits::ParserTrait;
        // Mirror the trailing-newline normalisation `check_func_space` does
        // before handing input to the parser, so this helper sees the same
        // bytes the metric tests do.
        let path = std::path::PathBuf::from("foo.pl");
        let mut bytes = source.trim_end_matches('\n').as_bytes().to_vec();
        bytes.push(b'\n');
        let parser = PerlParser::new(bytes, &path, None);
        assert!(
            !parser.root().has_error(),
            "tree-sitter-perl returned an error tree for snippet:\n{source}"
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_sloc() {
        check_metrics::<PythonParser>(
            "

            a = 42

            ",
            "foo.py",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 1,
                  "ploc": 1,
                  "lloc": 1,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 1.0,
                  "ploc_average": 1.0,
                  "lloc_average": 1.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 1,
                  "sloc_max": 1,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 1,
                  "ploc_max": 1,
                  "lloc_min": 1,
                  "lloc_max": 1,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_blank() {
        check_metrics::<PythonParser>(
            "
            a = 42

            b = 43

            ",
            "foo.py",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 2,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 2.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 1.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_blank() {
        check_metrics::<RustParser>(
            "

            let a = 42;

            let b = 43;

            ",
            "foo.rs",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 2,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 2.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 1.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );

        check_metrics::<RustParser>("fn func() { /* comment */ }", "foo.rs", |metric| {
            // Spaces: 2
            insta::assert_json_snapshot!(
                metric.loc,
                @r#"
            {
              "sloc": 1,
              "ploc": 1,
              "lloc": 0,
              "cloc": 1,
              "blank": 0,
              "dloc": 0,
              "sloc_average": 0.5,
              "ploc_average": 0.5,
              "lloc_average": 0.0,
              "cloc_average": 0.5,
              "blank_average": 0.0,
              "dloc_average": 0.0,
              "sloc_min": 1,
              "sloc_max": 1,
              "cloc_min": 1,
              "cloc_max": 1,
              "ploc_min": 1,
              "ploc_max": 1,
              "lloc_min": 0,
              "lloc_max": 0,
              "blank_min": 0,
              "blank_max": 0,
              "dloc_min": 0,
              "dloc_max": 0
            }
            "#
            );
        });
    }

    #[cfg(feature = "c")]
    #[test]
    fn c_blank() {
        check_metrics::<CParser>(
            "

            int a = 42;

            int b = 43;

            ",
            "foo.c",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 2,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 2.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 1.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_no_zero_blank() {
        // Checks that the blank metric is not equal to 0 when there are some
        // comments next to code lines.
        check_metrics::<PythonParser>(
            "def ConnectToUpdateServer():
                 pool = 4

                 updateServer = -42
                 isConnected = False
                 currTry = 0
                 numRetries = 10 # Number of IPC connection retries before
                                 # giving up.
                 numTries = 20 # Number of IPC connection tries before
                               # giving up.",
            "foo.py",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 10,
                  "ploc": 7,
                  "lloc": 6,
                  "cloc": 4,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 5.0,
                  "ploc_average": 3.5,
                  "lloc_average": 3.0,
                  "cloc_average": 2.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 10,
                  "sloc_max": 10,
                  "cloc_min": 4,
                  "cloc_max": 4,
                  "ploc_min": 7,
                  "ploc_max": 7,
                  "lloc_min": 6,
                  "lloc_max": 6,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_no_blank() {
        // Checks that the blank metric is equal to 0 when there are no blank
        // lines and there are comments next to code lines.
        check_metrics::<PythonParser>(
            "def ConnectToUpdateServer():
                 pool = 4
                 updateServer = -42
                 isConnected = False
                 currTry = 0
                 numRetries = 10 # Number of IPC connection retries before
                                 # giving up.
                 numTries = 20 # Number of IPC connection tries before
                               # giving up.",
            "foo.py",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 9,
                  "ploc": 7,
                  "lloc": 6,
                  "cloc": 4,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 4.5,
                  "ploc_average": 3.5,
                  "lloc_average": 3.0,
                  "cloc_average": 2.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 9,
                  "sloc_max": 9,
                  "cloc_min": 4,
                  "cloc_max": 4,
                  "ploc_min": 7,
                  "ploc_max": 7,
                  "lloc_min": 6,
                  "lloc_max": 6,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_no_zero_blank_more_comments() {
        // Checks that the blank metric is not equal to 0 when there are more
        // comments next to code lines compared to the previous tests.
        check_metrics::<PythonParser>(
            "def ConnectToUpdateServer():
                 pool = 4

                 updateServer = -42
                 isConnected = False
                 currTry = 0 # Set this variable to 0
                 numRetries = 10 # Number of IPC connection retries before
                                 # giving up.
                 numTries = 20 # Number of IPC connection tries before
                               # giving up.",
            "foo.py",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 10,
                  "ploc": 7,
                  "lloc": 6,
                  "cloc": 5,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 5.0,
                  "ploc_average": 3.5,
                  "lloc_average": 3.0,
                  "cloc_average": 2.5,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 10,
                  "sloc_max": 10,
                  "cloc_min": 5,
                  "cloc_max": 5,
                  "ploc_min": 7,
                  "ploc_max": 7,
                  "lloc_min": 6,
                  "lloc_max": 6,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_no_zero_blank() {
        // Checks that the blank metric is not equal to 0 when there are some
        // comments next to code lines.
        check_metrics::<RustParser>(
            "fn ConnectToUpdateServer() {
              let pool = 0;

              let updateServer = -42;
              let isConnected = false;
              let currTry = 0;
              let numRetries = 10;  // Number of IPC connection retries before
                                    // giving up.
              let numTries = 20;    // Number of IPC connection tries before
                                    // giving up.
            }",
            "foo.rs",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 11,
                  "ploc": 8,
                  "lloc": 6,
                  "cloc": 4,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 5.5,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 2.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 11,
                  "sloc_max": 11,
                  "cloc_min": 4,
                  "cloc_max": 4,
                  "ploc_min": 8,
                  "ploc_max": 8,
                  "lloc_min": 6,
                  "lloc_max": 6,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "javascript")]
    #[test]
    fn javascript_no_zero_blank() {
        // Checks that the blank metric is not equal to 0 when there are some
        // comments next to code lines.
        check_metrics::<JavascriptParser>(
            "function ConnectToUpdateServer() {
              var pool = 0;

              var updateServer = -42;
              var isConnected = false;
              var currTry = 0;
              var numRetries = 10;  // Number of IPC connection retries before
                                    // giving up.
              var numTries = 20;    // Number of IPC connection tries before
                                    // giving up.
            }",
            "foo.js",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 11,
                  "ploc": 8,
                  "lloc": 6,
                  "cloc": 4,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 5.5,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 2.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 11,
                  "sloc_max": 11,
                  "cloc_min": 4,
                  "cloc_max": 4,
                  "ploc_min": 8,
                  "ploc_max": 8,
                  "lloc_min": 6,
                  "lloc_max": 6,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_no_zero_blank() {
        // Checks that the blank metric is not equal to 0 when there are some
        // comments next to code lines.
        check_metrics::<CppParser>(
            "void ConnectToUpdateServer() {
              int pool;

              int updateServer = -42;
              bool isConnected = false;
              int currTry = 0;
              const int numRetries = 10; // Number of IPC connection retries before
                                         // giving up.
              const int numTries = 20; // Number of IPC connection tries before
                                       // giving up.
            }",
            "foo.cpp",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 11,
                  "ploc": 8,
                  "lloc": 6,
                  "cloc": 4,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 5.5,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 2.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 11,
                  "sloc_max": 11,
                  "cloc_min": 4,
                  "cloc_max": 4,
                  "ploc_min": 8,
                  "ploc_max": 8,
                  "lloc_min": 6,
                  "lloc_max": 6,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_code_line_start_block_blank() {
        // Checks that the blank metric is equal to 1 when there are
        // block comments starting next to code lines.
        check_metrics::<CppParser>(
            "void ConnectToUpdateServer() {
              int pool;

              int updateServer = -42;
              bool isConnected = false;
              int currTry = 0;
              const int numRetries = 10; /* Number of IPC connection retries
              before
              giving up. */
              const int numTries = 20; // Number of IPC connection tries before
                                       // giving up.
            }",
            "foo.cpp",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 12,
                  "ploc": 8,
                  "lloc": 6,
                  "cloc": 5,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 6.0,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 2.5,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 12,
                  "sloc_max": 12,
                  "cloc_min": 5,
                  "cloc_max": 5,
                  "ploc_min": 8,
                  "ploc_max": 8,
                  "lloc_min": 6,
                  "lloc_max": 6,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_block_comment_blank() {
        // Checks that the blank metric is equal to 1 when there are
        // block comments on independent lines.
        check_metrics::<CppParser>(
            "void ConnectToUpdateServer() {
              int pool;

              int updateServer = -42;
              bool isConnected = false;
              int currTry = 0;
              /* Number of IPC connection retries
              before
              giving up. */
              const int numRetries = 10;
              const int numTries = 20; // Number of IPC connection tries before
                                       // giving up.
            }",
            "foo.cpp",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 13,
                  "ploc": 8,
                  "lloc": 6,
                  "cloc": 5,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 6.5,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 2.5,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 13,
                  "sloc_max": 13,
                  "cloc_min": 5,
                  "cloc_max": 5,
                  "ploc_min": 8,
                  "ploc_max": 8,
                  "lloc_min": 6,
                  "lloc_max": 6,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_code_line_block_one_line_blank() {
        // Checks that the blank metric is equal to 1 when there are
        // block comments before the same code line.
        check_metrics::<CppParser>(
            "void ConnectToUpdateServer() {
              int pool;

              int updateServer = -42;
              bool isConnected = false;
              int currTry = 0;
              /* Number of IPC connection retries before giving up. */ const int numRetries = 10;
              const int numTries = 20; // Number of IPC connection tries before
                                       // giving up.
            }",
            "foo.cpp",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 10,
                  "ploc": 8,
                  "lloc": 6,
                  "cloc": 3,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 5.0,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 1.5,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 10,
                  "sloc_max": 10,
                  "cloc_min": 3,
                  "cloc_max": 3,
                  "ploc_min": 8,
                  "ploc_max": 8,
                  "lloc_min": 6,
                  "lloc_max": 6,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_code_line_end_block_blank() {
        // Checks that the blank metric is equal to 1 when there are
        // block comments ending next to code lines.
        check_metrics::<CppParser>(
            "void ConnectToUpdateServer() {
              int pool;

              int updateServer = -42;
              bool isConnected = false;
              int currTry = 0;
              /* Number of IPC connection retries
              before
              giving up. */ const int numRetries = 10;
              const int numTries = 20; // Number of IPC connection tries before
                                       // giving up.
            }",
            "foo.cpp",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 12,
                  "ploc": 8,
                  "lloc": 6,
                  "cloc": 5,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 6.0,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 2.5,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 12,
                  "sloc_max": 12,
                  "cloc_min": 5,
                  "cloc_max": 5,
                  "ploc_min": 8,
                  "ploc_max": 8,
                  "lloc_min": 6,
                  "lloc_max": 6,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_cloc() {
        check_metrics::<PythonParser>(
            "\"\"\"Block comment
            Block comment
            \"\"\"
            # Line Comment
            a = 42 # Line Comment",
            "foo.py",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 5,
                  "ploc": 1,
                  "lloc": 2,
                  "cloc": 5,
                  "blank": 0,
                  "dloc": 3,
                  "sloc_average": 5.0,
                  "ploc_average": 1.0,
                  "lloc_average": 2.0,
                  "cloc_average": 5.0,
                  "blank_average": 0.0,
                  "dloc_average": 3.0,
                  "sloc_min": 5,
                  "sloc_max": 5,
                  "cloc_min": 5,
                  "cloc_max": 5,
                  "ploc_min": 1,
                  "ploc_max": 1,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 3,
                  "dloc_max": 3
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_cloc() {
        check_metrics::<RustParser>(
            "/*Block comment
            Block Comment*/
            //Line Comment
            /*Block Comment*/ let a = 42; // Line Comment",
            "foo.rs",
            |metric| {
                // Spaces: 1
                // expected: cloc = 4 — the 2-line block (lines 1-2) and
                // the standalone `//Line Comment` (line 3) give 3
                // only-comment lines; line 4 carries a leading block
                // comment AND a trailing line comment but is one
                // physical code line, so it adds a single code-comment
                // line, not two (issue #461). Pre-fix this reported 5,
                // violating cloc <= sloc (sloc = 4).
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 4,
                  "ploc": 1,
                  "lloc": 1,
                  "cloc": 4,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 4.0,
                  "ploc_average": 1.0,
                  "lloc_average": 1.0,
                  "cloc_average": 4.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 4,
                  "sloc_max": 4,
                  "cloc_min": 4,
                  "cloc_max": 4,
                  "ploc_min": 1,
                  "ploc_max": 1,
                  "lloc_min": 1,
                  "lloc_max": 1,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "c")]
    #[test]
    fn c_cloc() {
        check_metrics::<CParser>(
            "/*Block comment
            Block Comment*/
            //Line Comment
            /*Block Comment*/ int a = 42; // Line Comment",
            "foo.c",
            |metric| {
                // Spaces: 1
                // expected: cloc = 4 — see `rust_cloc`; line 4's leading
                // block comment and trailing line comment share one
                // physical code line and add a single code-comment line
                // (issue #461). Pre-fix reported 5 (cloc > sloc = 4).
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 4,
                  "ploc": 1,
                  "lloc": 1,
                  "cloc": 4,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 4.0,
                  "ploc_average": 1.0,
                  "lloc_average": 1.0,
                  "cloc_average": 4.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 4,
                  "sloc_max": 4,
                  "cloc_min": 4,
                  "cloc_max": 4,
                  "ploc_min": 1,
                  "ploc_max": 1,
                  "lloc_min": 1,
                  "lloc_max": 1,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_lloc() {
        check_metrics::<PythonParser>(
            "for x in range(0,42):
                if x % 2 == 0:
                    print(x)",
            "foo.py",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 3.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_lloc() {
        check_metrics::<RustParser>(
            "for x in 0..42 {
                if x % 2 == 0 {
                    println!(\"{}\", x);
                }
             }",
            "foo.rs",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 5,
                  "ploc": 5,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 5.0,
                  "ploc_average": 5.0,
                  "lloc_average": 3.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 5,
                  "sloc_max": 5,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 5,
                  "ploc_max": 5,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );

        // LLOC returns three because there is an empty Rust statement
        check_metrics::<RustParser>(
            "let a = 42;
             if true {
                42
             } else {
                43
             };",
            "foo.rs",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 6,
                  "ploc": 6,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 6.0,
                  "ploc_average": 6.0,
                  "lloc_average": 3.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 6,
                  "sloc_max": 6,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 6,
                  "ploc_max": 6,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "c")]
    #[test]
    fn c_lloc() {
        check_metrics::<CParser>(
            "for (;;)
                break;",
            "foo.c",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 2,
                  "ploc": 2,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 2.0,
                  "ploc_average": 2.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 2,
                  "sloc_max": 2,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_lloc() {
        check_metrics::<CppParser>(
            "nsTArray<xpcGCCallback> callbacks(extraGCCallbacks.Clone());
             for (uint32_t i = 0; i < callbacks.Length(); ++i) {
                 callbacks[i](status);
             }",
            "foo.cpp",
            |metric| {
                // Spaces: 1
                // lloc: nsTArray, for, callbacks
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 4,
                  "ploc": 4,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 4.0,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 4,
                  "sloc_max": 4,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 4,
                  "ploc_max": 4,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_return_lloc() {
        check_metrics::<CppParser>(
            "uint8_t* pixel_data = frame.GetFrameDataAtPos(DesktopVector(x, y));
             return RgbaColor(pixel_data) == blank_pixel_;",
            "foo.cpp",
            |metric| {
                // Spaces: 1
                // lloc: pixel_data, return
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 2,
                  "ploc": 2,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 2.0,
                  "ploc_average": 2.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 2,
                  "sloc_max": 2,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_for_lloc() {
        check_metrics::<CppParser>(
            "for (; start != end; ++start) {
                 const unsigned char idx = *start;
                 if (idx > 127 || !kValidTokenMap[idx]) return false;
             }",
            "foo.cpp",
            |metric| {
                // Spaces: 1
                // lloc: for, idx, if, return
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 4,
                  "ploc": 4,
                  "lloc": 4,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 4.0,
                  "ploc_average": 4.0,
                  "lloc_average": 4.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 4,
                  "sloc_max": 4,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 4,
                  "ploc_max": 4,
                  "lloc_min": 4,
                  "lloc_max": 4,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    /// Mozcpp's copy of the C-family for-header gate, which no fixture
    /// reached: Mozcpp owns no file extension, so the C++ tests never
    /// route to it (mirrors `objc_no_declaration_in_for_header_lloc`).
    /// The `int i = 0` declaration in the header is part of the `for`
    /// statement's logical line; `int x = i;` in the body is a line of
    /// its own, because the `compound_statement` between it and the
    /// `for` ends the header.
    #[cfg(feature = "mozcpp")]
    #[test]
    fn mozcpp_no_declaration_in_for_header_lloc() {
        check_metrics::<MozcppParser>(
            "void f() {
                 for (int i = 0; i < 10; ++i) {
                     int x = i;
                 }
             }",
            "foo.cpp",
            |metric| {
                // expected: for-statement (1) + body declaration
                // `int x = i;` (1) = 2. Without the gate the header
                // declaration counts too, 3; a gate that stopped at no
                // `compound_statement` would drop the body's, 1.
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_while_lloc() {
        check_metrics::<CppParser>(
            "while (sHeapAtoms) {
                 HttpHeapAtom* next = sHeapAtoms->next;
                 free(sHeapAtoms);
            }",
            "foo.cpp",
            |metric| {
                // Spaces: 1
                // lloc: while, next, free
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 4,
                  "ploc": 4,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 4.0,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 4,
                  "sloc_max": 4,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 4,
                  "ploc_max": 4,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_string_on_new_line() {
        // More lines of the same instruction were counted as blank lines
        check_metrics::<PythonParser>(
            "capabilities[\"goog:chromeOptions\"][\"androidPackage\"] = \\
                \"org.chromium.weblayer.shell\"",
            "foo.py",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 2,
                  "ploc": 2,
                  "lloc": 1,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 2.0,
                  "ploc_average": 2.0,
                  "lloc_average": 1.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 2,
                  "sloc_max": 2,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 1,
                  "lloc_max": 1,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_multiline_string_assignment_ploc() {
        // Regression test for issue #415: interior rows of a multi-line,
        // non-docstring string literal were mis-counted as blank lines.
        check_metrics::<PythonParser>(
            "QUERY = \"\"\"
SELECT id, name
FROM users
WHERE active = 1
ORDER BY name
\"\"\"",
            "foo.py",
            |metric| {
                // Spaces: 1. Six physical lines, all code, no blanks. An
                // assigned literal is not a docstring, so its rows reach
                // neither `cloc` nor `dloc`.
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.dloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 6,
                  "ploc": 6,
                  "lloc": 1,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 6.0,
                  "ploc_average": 6.0,
                  "lloc_average": 1.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 6,
                  "sloc_max": 6,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 6,
                  "ploc_max": 6,
                  "lloc_min": 1,
                  "lloc_max": 1,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_multiline_string_argument_ploc() {
        // Regression test for issue #415: a multi-line string passed as a call
        // argument must have all its rows counted as code, not blank.
        check_metrics::<PythonParser>(
            "print(\"\"\"
line one
line two
\"\"\")",
            "foo.py",
            |metric| {
                // Spaces: 1. Four physical lines, all code, no blanks.
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_single_line_string_assignment_ploc() {
        // Single-line, non-docstring string: behaviour must be unchanged by
        // the issue #415 fix (start == end means no extra rows are inserted).
        check_metrics::<PythonParser>("QUERY = \"SELECT 1\"", "foo.py", |metric| {
            // Spaces: 1.
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_multiline_docstring_still_cloc() {
        // The fix for issue #415 must leave docstring classification unchanged:
        // a bare triple-quoted string statement is still counted as comments.
        check_metrics::<PythonParser>(
            "def f():
    \"\"\"Docstring line one
    Docstring line two
    \"\"\"
    return 1",
            "foo.py",
            |metric| {
                // Spaces: 2 (module + function). The three docstring rows are
                // comment lines, not code or blank lines — and since #1597
                // they are also reported as `dloc`, so a consumer can
                // read CLOC either way.
                assert_eq!(metric.loc.cloc(), 3);
                assert_eq!(metric.loc.dloc(), 3);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_single_line_docstring_is_one_docstring_row() {
        // expected: 3 rows — `def`, the docstring, `return`. The docstring
        // row is a comment row and a docstring row; neither code nor blank.
        check_metrics::<PythonParser>(
            "def f():\n    \"\"\"One line.\"\"\"\n    return 1",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.cloc(), 1);
                assert_eq!(metric.loc.dloc(), 1);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_docstring_sharing_the_def_row_counts_that_row() {
        // A docstring on the `def` row is a code-and-comment row for CLOC
        // (`add_cloc_lines`'s first branch), and the `dloc` set records
        // the same row: `dloc <= cloc` must hold on this shape too.
        // expected: 1 row that is code, comment and docstring at once.
        check_metrics::<PythonParser>("def f(): \"\"\"x\"\"\"", "foo.py", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.cloc(), 1);
            assert_eq!(metric.loc.dloc(), 1);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_docstring_is_a_subset_of_cloc() {
        // Anchors the subset on a second axis (`docs/development/testing.md`):
        // the comment row is in `cloc` and not in `dloc`, so trimming
        // either construct out of the fixture fails a different assertion.
        // expected: 5 rows — `def`, two docstring rows, `# a comment`,
        // `return`; cloc 3 = 2 docstring + 1 comment.
        check_metrics::<PythonParser>(
            "def f():\n    \"\"\"Doc one.\n    Doc two.\"\"\"\n    # a comment\n    return 1",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.cloc(), 3);
                assert_eq!(metric.loc.dloc(), 2);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_bare_string_out_of_docstring_position_is_a_comment_not_documentation() {
        // Any bare string statement is a comment row (#415), but only one in
        // a PEP 257 docstring or attribute-docstring position is
        // documentation (#1597). A string after `x = 1` inside a function is
        // neither: only a class's `__init__` has attribute docstrings, and
        // only after an assignment to `self.<name>`.
        // expected: 4 rows — `def`, `x = 1`, the bare string, `return`.
        check_metrics::<PythonParser>(
            "def f():\n    x = 1\n    \"\"\"Not first, still bare.\"\"\"\n    return x",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.cloc(), 1);
                assert_eq!(metric.loc.dloc(), 0);
            },
        );
    }

    /// Each position the PEP 257 rule accepts or rejects (#1597). Every
    /// fixture's bare string is one row, so `cloc` counts the bare strings
    /// and `dloc` the ones in a documentation position.
    #[cfg(feature = "python")]
    #[test]
    fn python_documentation_positions_follow_pep_257() {
        let cases: &[(&str, &[u8], u64, u64)] = &[
            // (name, source, cloc, dloc)
            ("module docstring", b"\"\"\"M.\"\"\"\nx = 1\n", 1, 1),
            ("module docstring after a comment", b"# c\n\"\"\"M.\"\"\"\nx = 1\n", 2, 1),
            ("class docstring", b"class C:\n    \"\"\"C.\"\"\"\n    x = 1\n", 1, 1),
            ("function docstring", b"def f():\n    \"\"\"F.\"\"\"\n    return 1\n", 1, 1),
            ("additional docstring", b"def f():\n    \"\"\"F.\"\"\"\n    \"\"\"More.\"\"\"\n    return 1\n", 2, 2),
            ("successive additional docstrings", b"def f():\n    \"\"\"F.\"\"\"\n    \"\"\"More.\"\"\"\n    \"\"\"Still more.\"\"\"\n    return 1\n", 3, 3),
            ("additional attribute docstring", b"x = 1\n\"\"\"X.\"\"\"\n\"\"\"More.\"\"\"\n", 2, 2),
            ("additional class attribute docstring", b"class C:\n    x = 1\n    \"\"\"X.\"\"\"\n    # comment\n    \"\"\"More.\"\"\"\n", 3, 2),
            ("successive strings after a call", b"print(1)\n\"\"\"No.\"\"\"\n\"\"\"Still no.\"\"\"\n", 2, 0),
            // The statement a run follows is found past the comments
            // before the run's first string, not just inside the run.
            ("attribute docstring run after comments", b"x = 1\n# a\n\"\"\"X.\"\"\"\n# b\n\"\"\"More.\"\"\"\n", 4, 2),
            ("string run after comments after a call", b"print(1)\n# a\n\"\"\"No.\"\"\"\n# b\n\"\"\"Still no.\"\"\"\n", 4, 0),
            ("module attribute docstring", b"x = 1\n\"\"\"X.\"\"\"\n", 1, 1),
            ("annotated attribute docstring", b"x: int = 1\n\"\"\"X.\"\"\"\n", 1, 1),
            ("class attribute docstring", b"class C:\n    x = 1\n    \"\"\"X.\"\"\"\n", 1, 1),
            ("after an assignment in a function", b"def f():\n    x = 1\n    \"\"\"No.\"\"\"\n", 1, 0),
            ("after a call at module level", b"print(1)\n\"\"\"No.\"\"\"\n", 1, 0),
            ("after the imports", b"import os\n\"\"\"No.\"\"\"\n", 1, 0),
            ("inside an if body", b"if True:\n    \"\"\"No.\"\"\"\n", 1, 0),
            ("concatenated docstring", b"def f():\n    \"\"\"F.\"\"\" \"more\"\n    return 1\n", 1, 1),
            // PEP 257's third place for attribute docstrings, PEP 258's
            // instance attribute: `self.<name>` at the top level of a class's
            // `__init__`, as Sphinx records it.
            ("attribute docstring in __init__", b"class C:\n    def __init__(self):\n        self.x = 1\n        \"\"\"X.\"\"\"\n", 1, 1),
            ("additional attribute docstring in __init__", b"class C:\n    def __init__(self):\n        self.x = 1\n        \"\"\"X.\"\"\"\n        \"\"\"More.\"\"\"\n", 2, 2),
            ("annotated attribute in __init__", b"class C:\n    def __init__(self):\n        self.x: int = 1\n        \"\"\"X.\"\"\"\n", 1, 1),
            ("decorated __init__", b"class C:\n    @wraps\n    def __init__(self):\n        self.x = 1\n        \"\"\"X.\"\"\"\n", 1, 1),
            ("receiver named otherwise", b"class C:\n    def __init__(this):\n        this.x = 1\n        \"\"\"X.\"\"\"\n", 1, 1),
            ("local in __init__", b"class C:\n    def __init__(self):\n        x = 1\n        \"\"\"No.\"\"\"\n", 1, 0),
            ("other object in __init__", b"class C:\n    def __init__(self, o):\n        o.x = 1\n        \"\"\"No.\"\"\"\n", 1, 0),
            ("self attribute in another method", b"class C:\n    def m(self):\n        self.x = 1\n        \"\"\"No.\"\"\"\n", 1, 0),
            ("__init__ outside a class", b"def __init__(self):\n    self.x = 1\n    \"\"\"No.\"\"\"\n", 1, 0),
            // A `\` after the `(` is a named extra inside `parameters`,
            // read past like a comment there, so the receiver is still
            // `self` (#1830; measured dloc 0 before). The commented
            // signature is the control: the comment was skipped already.
            ("__init__ with a continued signature", b"class C:\n    def __init__( \\\n      self):\n        self.x = 1\n        \"\"\"X.\"\"\"\n", 1, 1),
            ("__init__ with a commented signature", b"class C:\n    def __init__(  # noqa\n      self):\n        self.x = 1\n        \"\"\"X.\"\"\"\n", 2, 1),
            // No receiver at all, so no `self.<name>` can be an instance
            // attribute: the `\` is the only thing inside the parentheses
            // and skipping it leaves no parameter to name.
            ("__init__ with no parameter past a continuation", b"class C:\n    def __init__( \\\n      ):\n        self.x = 1\n        \"\"\"X.\"\"\"\n", 1, 0),
            // A bare `\` row joining a comment between two statements is
            // a `line_continuation` sibling of both, skipped like the
            // comment when reading "directly after" (#1830; the `\` ended
            // the scan before, so each measured dloc 0 — the last 1, its
            // first docstring alone).
            ("attribute docstring after a continued comment", b"x = 1\n\\\n# c\n\"\"\"X.\"\"\"\n", 3, 1),
            ("class attribute docstring after a continued comment", b"class C:\n    x = 1\n    \\\n    # c\n    \"\"\"X.\"\"\"\n", 3, 1),
            ("module docstring after a continued comment", b"\\\n# c\n\"\"\"M.\"\"\"\nx = 1\n", 3, 1),
            ("additional docstrings across continued comments", b"x = 1\n\"\"\"X.\"\"\"\n\\\n# c\n\"\"\"More.\"\"\"\n\\\n# d\n\"\"\"Still.\"\"\"\n", 7, 3),
            // A module or class attribute docstring follows a name, or a
            // tuple holding one; Sphinx records none after a subscript or
            // another object's attribute.
            ("tuple target", b"a, b = 1, 2\n\"\"\"Pair.\"\"\"\n", 1, 1),
            ("subscript target", b"x = {}\nx[\"k\"] = 1\n\"\"\"No.\"\"\"\n", 1, 0),
            ("attribute target", b"import os\nos.sep = \"/\"\n\"\"\"No.\"\"\"\n", 1, 0),
            ("class-level attribute target", b"class C:\n    Foo.x = 1\n    \"\"\"No.\"\"\"\n", 1, 0),
            // Only a `str` literal is stored as `__doc__`.
            ("f-string docstring", b"def f():\n    f\"\"\"F.\"\"\"\n    return 1\n", 1, 0),
            ("bytes docstring", b"def f():\n    b\"\"\"B.\"\"\"\n    return 1\n", 1, 0),
            ("raw docstring", b"def f():\n    r\"\"\"R.\"\"\"\n    return 1\n", 1, 1),
            ("f-string fragment", b"def f():\n    \"\"\"a\"\"\" f\"b\"\n    return 1\n", 1, 0),
            ("string after an f-string", b"def f():\n    f\"\"\"x\"\"\"\n    \"\"\"No.\"\"\"\n    return 1\n", 2, 0),
        ];
        for (name, source, cloc, dloc) in cases {
            let loc = metrics_verbatim(crate::LANG::Python, source, MetricsOptions::default()).loc;
            assert_eq!((loc.cloc(), loc.dloc()), (*cloc, *dloc), "Python: {name}");
        }
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_docstring_with_an_escape_sequence_is_not_a_code_row() {
        // `escape_sequence` is a leaf under `string_content`; left to the
        // catch-all it credited the docstring's row to PLOC, so the row
        // read as both code and docstring (#1597). expected: 3 rows —
        // `def`, the docstring, `return`; the docstring row is a comment
        // row only.
        check_metrics::<PythonParser>(
            "def f():\n    \"\"\"Has a \\n escape.\"\"\"\n    return 1",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.cloc(), 1);
                assert_eq!(metric.loc.dloc(), 1);
                assert_eq!(metric.loc.dloc_without_code(), 1);
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_concatenated_docstring_counts_its_rows() {
        // `"""Doc.""" "more"` is one docstring to CPython (adjacent
        // literals join at compile time) and to Halstead (#695); the LOC
        // walk shares that predicate, so the whole `concatenated_string`
        // is billed as docstring rows and its fragments add no code row.
        // expected: 4 rows — `def`, two docstring rows, `return`.
        check_metrics::<PythonParser>(
            "def f():\n    \"\"\"Doc one.\n    Two.\"\"\" \"and more.\"\n    return 1",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.dloc(), 2);
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_concatenated_string_value_stays_code() {
        // The other branch of the `ConcatenatedString` arm: a concatenated
        // value keeps the catch-all's PLOC credit for its opening row.
        // expected: 3 rows, all code.
        check_metrics::<PythonParser>(
            "def f():\n    x = \"a\" \"b\"\n    return x",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.dloc(), 0);
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_bare_tuple_of_strings_is_not_a_docstring() {
        // A bare `"a", "b"` statement has two expression children, so it
        // is a discarded tuple, not a docstring — the `child_count == 1`
        // gate Halstead has applied since #695 and the LOC walk now
        // shares. expected: 3 rows, all code.
        check_metrics::<PythonParser>(
            "def f():\n    \"a\", \"b\"\n    return 1",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.dloc(), 0);
            },
        );
        // A multi-row leading element: its opening row has no other token,
        // so the literal must credit it — no row of the statement is blank.
        // expected: 4 rows, all code.
        check_metrics::<PythonParser>(
            "def f():\n    \"\"\"first\n    second\"\"\", None\n    return 1",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// CPython drops the parentheses around an expression, so a
    /// parenthesized string statement is the same docstring, or the same
    /// discarded string, as the bare one (#1610): the parentheses' rows
    /// are its rows, and a comment inside them stays a comment row only.
    #[cfg(feature = "python")]
    #[test]
    fn python_parenthesized_docstring_counts_as_the_bare_one() {
        let cases: &[(&str, &[u8], [u64; 5])] = &[
            // (name, source, [sloc, ploc, cloc, dloc, blank])
            (
                "function docstring",
                b"def f():\n    (\"\"\"F doc.\"\"\")\n    return 1\n",
                [3, 2, 1, 1, 0],
            ),
            (
                "module docstring",
                b"(\"\"\"Module doc.\"\"\")\nx = 1\n",
                [2, 1, 1, 1, 0],
            ),
            (
                "nested parentheses",
                b"def f():\n    ((\"doc\"))\n    return 1\n",
                [3, 2, 1, 1, 0],
            ),
            (
                "concatenation",
                b"def f():\n    (\"a\" \"b\")\n    return 1\n",
                [3, 2, 1, 1, 0],
            ),
            // A tuple, not a parenthesized string: code.
            (
                "tuple of strings",
                b"def f():\n    (\"a\", \"b\")\n    return 1\n",
                [3, 3, 0, 0, 0],
            ),
            // A tuple whose first element is a parenthesized string: code.
            (
                "tuple led by a parenthesized string",
                b"def f():\n    (\n        \"a\"\n    ), \"b\"\n    return 1\n",
                [5, 5, 0, 0, 0],
            ),
            // expected: the same rows as the plain two-row docstring,
            // `def f():\n    """doc\n    more"""\n    return 1`.
            (
                "two-row docstring",
                b"def f():\n    (\"\"\"doc\n    more\"\"\")\n    return 1\n",
                [4, 2, 2, 2, 0],
            ),
            // expected: `(` and `)` rows are docstring rows beside the
            // string's; nothing in the statement is code.
            (
                "parentheses on their own rows",
                b"def f():\n    (\n        \"\"\"doc\n        more\"\"\"\n    )\n    return 1\n",
                [6, 2, 4, 4, 0],
            ),
            // expected: the comment row is a comment, not documentation.
            (
                "comment inside the parentheses",
                b"def f():\n    (\n        # c\n        \"\"\"doc\"\"\"\n    )\n    return 1\n",
                [6, 2, 4, 3, 0],
            ),
            // An f-string is no docstring, parenthesized or not; bare, it
            // is a comment row (#415), as `f"x"` alone is.
            (
                "parenthesized f-string",
                b"def f():\n    (f\"x\")\n    return 1\n",
                [3, 2, 1, 0, 0],
            ),
            (
                "parenthesized additional docstring",
                b"def f():\n    \"\"\"F.\"\"\"\n    (\"\"\"More.\"\"\")\n    return 1\n",
                [4, 2, 2, 2, 0],
            ),
            (
                "attribute docstring",
                b"x = 1\n(\"\"\"X.\"\"\")\n",
                [2, 1, 1, 1, 0],
            ),
            // A parenthesized name is code, parentheses and all.
            (
                "parenthesized name",
                b"def f(x):\n    (\n        x\n    )\n    return 1\n",
                [5, 5, 0, 0, 0],
            ),
            // A parenthesized value is still a value.
            (
                "parenthesized assigned string",
                b"x = (\"\"\"a\nb\"\"\")\n",
                [2, 2, 0, 0, 0],
            ),
            // expected: as "comment inside the parentheses" — the `(`
            // and `)` rows and the string's are docstring rows; the
            // comment row and the bare `\` row (the string's logical
            // line, #1819) are comment rows only. The `\` nodes before
            // the string are named extras the value is read past
            // (#1830): measured [4, 3, 2, 0, 0] before, the parentheses
            // not the string's.
            (
                "continuation and comment before the string",
                b"( \\\n\\\n# c\n\"\"\"doc\"\"\" )\n",
                [4, 0, 4, 2, 0],
            ),
            (
                "continuation before the string in a function",
                b"def f():\n    ( \\\n    \\\n    # c\n    \"\"\"doc\"\"\" )\n    return 1\n",
                [6, 2, 4, 2, 0],
            ),
            // A bytes literal there is a bare string, no docstring.
            (
                "continuation before a bytes string",
                b"( \\\n\\\n# c\nb\"\"\"doc\"\"\" )\n",
                [4, 0, 4, 0, 0],
            ),
        ];
        let row = |source: &[u8]| {
            let loc = metrics_verbatim(crate::LANG::Python, source, MetricsOptions::default()).loc;
            [loc.sloc(), loc.ploc(), loc.cloc(), loc.dloc(), loc.blank()]
        };
        for (name, source, expected) in cases {
            assert_eq!(row(source), *expected, "Python: {name}");
        }
        // CPython rejects a 201st nested parenthesis, so the string at 200
        // is a docstring and the one at 201 is code, every parenthesis of it.
        for (depth, expected) in [(200, [3, 2, 1, 1, 0]), (201, [3, 3, 0, 0, 0])] {
            let source = format!(
                "def f():\n    {}\"doc\"{}\n    return 1\n",
                "(".repeat(depth),
                ")".repeat(depth)
            );
            assert_eq!(
                row(source.as_bytes()),
                expected,
                "Python: {depth} parentheses"
            );
        }
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_docstring_sharing_a_code_row_is_not_without_code() {
        // `dloc_without_code` is what MI subtracts from the comment
        // ratio's denominator: a def-row docstring is a docstring row and
        // a code row, so nothing leaves it; a two-row docstring whose
        // closing quote is followed by a statement gives up only its
        // first row.
        check_metrics::<PythonParser>("def f(): \"\"\"x\"\"\"", "foo.py", |metric| {
            assert_eq!((metric.loc.dloc(), metric.loc.dloc_without_code()), (1, 0));
        });
        check_metrics::<PythonParser>(
            "def f():\n    \"\"\"Doc.\n    More.\"\"\"; y = 1\n    return y",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!((metric.loc.dloc(), metric.loc.dloc_without_code()), (2, 1));
            },
        );
    }

    /// Docstring sibling of `python_nested_min_max_propagates` (#437): the
    /// per-space minimum, maximum and average fold through unit -> class
    /// -> method exactly as the other five loc fields do.
    #[cfg(feature = "python")]
    #[test]
    fn python_docstring_min_max_propagate_through_nested_spaces() {
        // expected: Spaces are unit, `C`, `small`, `big`. Own docstring
        // rows: unit 2 (module docstring), `C` 1, `small` 0, `big` 3.
        // Merging unions upward, so the unit reports 6 and `C` reports 4;
        // `small` holds the minimum 0 and the unit's merged total is the
        // maximum, as `sloc_max == sloc()` in the sibling test. Average is
        // 6 / 4 spaces.
        check_metrics::<PythonParser>(
            "\"\"\"Module doc.\nMore.\"\"\"\nclass C:\n    \"\"\"Class doc.\"\"\"\n    def small(self):\n        x = 1\n    def big(self):\n        \"\"\"Big doc.\n        Second.\n        Third.\"\"\"\n        return 1\n",
            "c.py",
            |metric| {
                let loc = &metric.loc;
                assert_eq!(loc.dloc(), 6);
                assert_eq!(loc.cloc(), 6);
                assert_eq!(loc.dloc_min(), 0, "smallest leaf method has no docstring");
                assert_eq!(loc.dloc_max(), 6, "the unit's merged total is the maximum");
                assert_eq!(loc.dloc_average(), 1.5);
            },
        );
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_no_field_expression_lloc() {
        check_metrics::<RustParser>(
            "struct Foo {
                field: usize,
             }
             let foo = Foo { 42 };
             foo.field;",
            "foo.rs",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 5,
                  "ploc": 5,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 5.0,
                  "ploc_average": 5.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 5,
                  "sloc_max": 5,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 5,
                  "ploc_max": 5,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_no_parenthesized_expression_lloc() {
        check_metrics::<RustParser>("let a = (42 + 0);", "foo.rs", |metric| {
            // Spaces: 1
            insta::assert_json_snapshot!(
                metric.loc,
                @r#"
            {
              "sloc": 1,
              "ploc": 1,
              "lloc": 1,
              "cloc": 0,
              "blank": 0,
              "dloc": 0,
              "sloc_average": 1.0,
              "ploc_average": 1.0,
              "lloc_average": 1.0,
              "cloc_average": 0.0,
              "blank_average": 0.0,
              "dloc_average": 0.0,
              "sloc_min": 1,
              "sloc_max": 1,
              "cloc_min": 0,
              "cloc_max": 0,
              "ploc_min": 1,
              "ploc_max": 1,
              "lloc_min": 1,
              "lloc_max": 1,
              "blank_min": 0,
              "blank_max": 0,
              "dloc_min": 0,
              "dloc_max": 0
            }
            "#
            );
        });
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_no_array_expression_lloc() {
        check_metrics::<RustParser>("let a = [0; 42];", "foo.rs", |metric| {
            // Spaces: 1
            insta::assert_json_snapshot!(
                metric.loc,
                @r#"
            {
              "sloc": 1,
              "ploc": 1,
              "lloc": 1,
              "cloc": 0,
              "blank": 0,
              "dloc": 0,
              "sloc_average": 1.0,
              "ploc_average": 1.0,
              "lloc_average": 1.0,
              "cloc_average": 0.0,
              "blank_average": 0.0,
              "dloc_average": 0.0,
              "sloc_min": 1,
              "sloc_max": 1,
              "cloc_min": 0,
              "cloc_max": 0,
              "ploc_min": 1,
              "ploc_max": 1,
              "lloc_min": 1,
              "lloc_max": 1,
              "blank_min": 0,
              "blank_max": 0,
              "dloc_min": 0,
              "dloc_max": 0
            }
            "#
            );
        });
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_no_tuple_expression_lloc() {
        check_metrics::<RustParser>("let a = (0, 42);", "foo.rs", |metric| {
            // Spaces: 1
            insta::assert_json_snapshot!(
                metric.loc,
                @r#"
            {
              "sloc": 1,
              "ploc": 1,
              "lloc": 1,
              "cloc": 0,
              "blank": 0,
              "dloc": 0,
              "sloc_average": 1.0,
              "ploc_average": 1.0,
              "lloc_average": 1.0,
              "cloc_average": 0.0,
              "blank_average": 0.0,
              "dloc_average": 0.0,
              "sloc_min": 1,
              "sloc_max": 1,
              "cloc_min": 0,
              "cloc_max": 0,
              "ploc_min": 1,
              "ploc_max": 1,
              "lloc_min": 1,
              "lloc_max": 1,
              "blank_min": 0,
              "blank_max": 0,
              "dloc_min": 0,
              "dloc_max": 0
            }
            "#
            );
        });
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_no_unit_expression_lloc() {
        check_metrics::<RustParser>("let a = ();", "foo.rs", |metric| {
            // Spaces: 1
            insta::assert_json_snapshot!(
                metric.loc,
                @r#"
            {
              "sloc": 1,
              "ploc": 1,
              "lloc": 1,
              "cloc": 0,
              "blank": 0,
              "dloc": 0,
              "sloc_average": 1.0,
              "ploc_average": 1.0,
              "lloc_average": 1.0,
              "cloc_average": 0.0,
              "blank_average": 0.0,
              "dloc_average": 0.0,
              "sloc_min": 1,
              "sloc_max": 1,
              "cloc_min": 0,
              "cloc_max": 0,
              "ploc_min": 1,
              "ploc_max": 1,
              "lloc_min": 1,
              "lloc_max": 1,
              "blank_min": 0,
              "blank_max": 0,
              "dloc_min": 0,
              "dloc_max": 0
            }
            "#
            );
        });
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_call_function_lloc() {
        check_metrics::<RustParser>(
            "let a = foo(); // +1
             foo(); // +1
             k!(foo()); // +1",
            "foo.rs",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 3,
                  "cloc": 3,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 3.0,
                  "cloc_average": 3.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 3,
                  "cloc_max": 3,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_macro_invocation_lloc() {
        check_metrics::<RustParser>(
            "let a = foo!(); // +1
             foo!(); // +1
             k(foo!()); // +1",
            "foo.rs",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 3,
                  "cloc": 3,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 3.0,
                  "cloc_average": 3.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 3,
                  "cloc_max": 3,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_function_in_loop_lloc() {
        check_metrics::<RustParser>(
            "for (a, b) in c.iter().enumerate() {} // +1
             while (a, b) in c.iter().enumerate() {} // +1
             while let Some(a) = c.strip_prefix(\"hi\") {} // +1",
            "foo.rs",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 3,
                  "cloc": 3,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 3.0,
                  "cloc_average": 3.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 3,
                  "cloc_max": 3,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_function_in_if_lloc() {
        check_metrics::<RustParser>(
            "if foo() {} // +1
             if let Some(a) = foo() {} // +1",
            "foo.rs",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 2,
                  "ploc": 2,
                  "lloc": 2,
                  "cloc": 2,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 2.0,
                  "ploc_average": 2.0,
                  "lloc_average": 2.0,
                  "cloc_average": 2.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 2,
                  "sloc_max": 2,
                  "cloc_min": 2,
                  "cloc_max": 2,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_function_in_return_lloc() {
        check_metrics::<RustParser>(
            "return foo();
             await foo();",
            "foo.rs",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 2,
                  "ploc": 2,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 2.0,
                  "ploc_average": 2.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 2,
                  "sloc_max": 2,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_closure_expression_lloc() {
        check_metrics::<RustParser>(
            "let a = |i: i32| -> i32 { i + 1 }; // +1
             a(42); // +1
             k(b.iter().map(|n| n.parse.ok().unwrap_or(42))); // +1",
            "foo.rs",
            |metric| {
                // Spaces: 3
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 3,
                  "cloc": 3,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 1.0,
                  "ploc_average": 1.0,
                  "lloc_average": 1.0,
                  "cloc_average": 1.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 1,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 3,
                  "ploc_min": 1,
                  "ploc_max": 3,
                  "lloc_min": 0,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_general_loc() {
        check_metrics::<PythonParser>(
            "def func(a,
                      b,
                      c):
                 print(a)
                 print(b)
                 print(c)",
            "foo.py",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 6,
                  "ploc": 6,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 1.5,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 6,
                  "sloc_max": 6,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 6,
                  "ploc_max": 6,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_real_loc() {
        check_metrics::<PythonParser>(
            "def web_socket_transfer_data(request):
                while True:
                    line = request.ws_stream.receive_message()
                    if line is None:
                        return
                    code, reason = line.split(' ', 1)
                    if code is None or reason is None:
                        return
                    request.ws_stream.close_connection(int(code), reason)
                    # close_connection() initiates closing handshake. It validates code
                    # and reason. If you want to send a broken close frame for a test,
                    # following code will be useful.
                    # > data = struct.pack('!H', int(code)) + reason.encode('UTF-8')
                    # > request.connection.write(stream.create_close_frame(data))
                    # > # Suppress to re-respond client responding close frame.
                    # > raise Exception(\"customized server initiated closing handshake\")",
            "foo.py",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 16,
                  "ploc": 9,
                  "lloc": 8,
                  "cloc": 7,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 8.0,
                  "ploc_average": 4.5,
                  "lloc_average": 4.0,
                  "cloc_average": 3.5,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 16,
                  "sloc_max": 16,
                  "cloc_min": 7,
                  "cloc_max": 7,
                  "ploc_min": 9,
                  "ploc_max": 9,
                  "lloc_min": 8,
                  "lloc_max": 8,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "javascript")]
    #[test]
    fn javascript_real_loc() {
        check_metrics::<JavascriptParser>(
            "assert.throws(Test262Error, function() {
               for (let { poisoned: x = ++initEvalCount } = poisonedProperty; ; ) {
                 return;
               }
             });",
            "foo.js",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 5,
                  "ploc": 5,
                  "lloc": 4,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 2.5,
                  "ploc_average": 2.5,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 5,
                  "sloc_max": 5,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 5,
                  "ploc_max": 5,
                  "lloc_min": 3,
                  "lloc_max": 4,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_real_loc() {
        check_metrics::<MozjsParser>(
            "assert.throws(Test262Error, function() {
               for (let { poisoned: x = ++initEvalCount } = poisonedProperty; ; ) {
                 return;
               }
             });",
            "foo.js",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 5,
                  "ploc": 5,
                  "lloc": 4,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 2.5,
                  "ploc_average": 2.5,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 5,
                  "sloc_max": 5,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 5,
                  "ploc_max": 5,
                  "lloc_min": 3,
                  "lloc_max": 4,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_blank_and_comment_loc() {
        check_metrics::<MozjsParser>(
            "// a comment
             function f() {

                 var x = 1;

             }",
            "foo.js",
            |metric| {
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 6,
                  "ploc": 3,
                  "lloc": 1,
                  "cloc": 1,
                  "blank": 2,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 1.5,
                  "lloc_average": 0.5,
                  "cloc_average": 0.5,
                  "blank_average": 1.0,
                  "dloc_average": 0.0,
                  "sloc_min": 5,
                  "sloc_max": 6,
                  "cloc_min": 0,
                  "cloc_max": 1,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 1,
                  "lloc_max": 1,
                  "blank_min": 2,
                  "blank_max": 2,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_namespace_loc() {
        check_metrics::<CppParser>(
            "namespace mozilla::dom::quota {} // namespace mozilla::dom::quota",
            "foo.cpp",
            |metric| {
                // Spaces: 2
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 1,
                  "ploc": 1,
                  "lloc": 0,
                  "cloc": 1,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 0.5,
                  "ploc_average": 0.5,
                  "lloc_average": 0.0,
                  "cloc_average": 0.5,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 1,
                  "sloc_max": 1,
                  "cloc_min": 0,
                  "cloc_max": 1,
                  "ploc_min": 1,
                  "ploc_max": 1,
                  "lloc_min": 0,
                  "lloc_max": 0,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_comments() {
        check_metrics::<JavaParser>(
            "for (int i = 0; i < 100; i++) { \
               // Print hello
               System.out.println(\"hello\"); \
               // Print world
               System.out.println(\"hello\"); \
             }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 3,
                  "cloc": 2,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 3.0,
                  "cloc_average": 2.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 2,
                  "cloc_max": 2,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_blank() {
        check_metrics::<JavaParser>(
            "int x = 1;


            int y = 2;",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 4,
                  "ploc": 2,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 2,
                  "dloc": 0,
                  "sloc_average": 4.0,
                  "ploc_average": 2.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 2.0,
                  "dloc_average": 0.0,
                  "sloc_min": 4,
                  "sloc_max": 4,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 2,
                  "blank_max": 2,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_sloc() {
        check_metrics::<JavaParser>(
            "for (int i = 0; i < 100; i++) {
               System.out.println(i);
             }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_module_sloc() {
        check_metrics::<JavaParser>(
            "module helloworld{
              exports com.test;
            }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 0,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 0.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 0,
                  "lloc_max": 0,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_single_ploc() {
        check_metrics::<JavaParser>("int x = 1;", "foo.java", |metric| {
            // Spaces: 1
            insta::assert_json_snapshot!(
                metric.loc,
                @r#"
            {
              "sloc": 1,
              "ploc": 1,
              "lloc": 1,
              "cloc": 0,
              "blank": 0,
              "dloc": 0,
              "sloc_average": 1.0,
              "ploc_average": 1.0,
              "lloc_average": 1.0,
              "cloc_average": 0.0,
              "blank_average": 0.0,
              "dloc_average": 0.0,
              "sloc_min": 1,
              "sloc_max": 1,
              "cloc_min": 0,
              "cloc_max": 0,
              "ploc_min": 1,
              "ploc_max": 1,
              "lloc_min": 1,
              "lloc_max": 1,
              "blank_min": 0,
              "blank_max": 0,
              "dloc_min": 0,
              "dloc_max": 0
            }
            "#
            );
        });
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_simple_ploc() {
        check_metrics::<JavaParser>(
            "for (int i = 0; i < 100; i = i++) {
               System.out.println(i);
             }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_multi_ploc() {
        check_metrics::<JavaParser>(
            "int x = 1;
            for (int i = 0; i < 100; i++) {
               System.out.println(i);
             }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 4,
                  "ploc": 4,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 4.0,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 4,
                  "sloc_max": 4,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 4,
                  "ploc_max": 4,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_single_statement_lloc() {
        check_metrics::<JavaParser>("int max = 10;", "foo.java", |metric| {
            // Spaces: 1
            insta::assert_json_snapshot!(
                metric.loc,
                @r#"
            {
              "sloc": 1,
              "ploc": 1,
              "lloc": 1,
              "cloc": 0,
              "blank": 0,
              "dloc": 0,
              "sloc_average": 1.0,
              "ploc_average": 1.0,
              "lloc_average": 1.0,
              "cloc_average": 0.0,
              "blank_average": 0.0,
              "dloc_average": 0.0,
              "sloc_min": 1,
              "sloc_max": 1,
              "cloc_min": 0,
              "cloc_max": 0,
              "ploc_min": 1,
              "ploc_max": 1,
              "lloc_min": 1,
              "lloc_max": 1,
              "blank_min": 0,
              "blank_max": 0,
              "dloc_min": 0,
              "dloc_max": 0
            }
            "#
            );
        });
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_for_lloc() {
        check_metrics::<JavaParser>(
            "for (int i = 0; i < 100; i++) { // + 1
               System.out.println(i); // + 1
             }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 2,
                  "cloc": 2,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 2.0,
                  "cloc_average": 2.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 2,
                  "cloc_max": 2,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    /// The declaration in a classic `for` header is part of the
    /// `for_statement`, which counts its own logical line, so it adds
    /// none: one declarator or two, it is the statement's `init` field.
    ///
    /// expected: `for` 1 = 1, for each spelling.
    #[cfg(feature = "java")]
    #[test]
    fn java_for_header_declaration_is_not_a_logical_line() {
        check_metrics::<JavaParser>(
            "class A { void f() { for (int i = 0; i < 2; i++) { } } }",
            "foo.java",
            |metric| assert_eq!(metric.loc.lloc(), 1),
        );
        check_metrics::<JavaParser>(
            "class A { void f() { for (int i = 0, j = 2; i < j; i++) { } } }",
            "foo.java",
            |metric| assert_eq!(metric.loc.lloc(), 1),
        );
    }

    /// A declaration in a `switch` group is a statement wherever the
    /// `switch` sits. As a brace-less `for` body the `switch` puts no
    /// `block` between the declaration and the `for_statement`, and a
    /// carve-out that asked for an enclosing `for_statement` took the
    /// declaration for the header's and dropped it (#1887: 3 where the
    /// braced spelling counts 4).
    ///
    /// expected: `for` 1 + `switch` 1 + `int y = 1;` 1 + `break;` 1 = 4,
    /// with or without braces around the `for` body.
    #[cfg(feature = "java")]
    #[test]
    fn java_braceless_for_body_declaration_counts() {
        check_metrics::<JavaParser>(
            "class A { void f() { for (int i = 0; i < 2; i++) switch (i) { case 0: int y = 1; break; } } }",
            "foo.java",
            |metric| assert_eq!(metric.loc.lloc(), 4),
        );
        check_metrics::<JavaParser>(
            "class A { void f() { for (int i = 0; i < 2; i++) { switch (i) { case 0: int y = 1; break; } } } }",
            "foo.java",
            |metric| assert_eq!(metric.loc.lloc(), 4),
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_foreach_lloc() {
        check_metrics::<JavaParser>(
            "
            int arr[]={12,13,14,44}; // +1
            for (int i:arr) { // +1
               System.out.println(i); // +1
             }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 4,
                  "ploc": 4,
                  "lloc": 3,
                  "cloc": 3,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 4.0,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 3.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 4,
                  "sloc_max": 4,
                  "cloc_min": 3,
                  "cloc_max": 3,
                  "ploc_min": 4,
                  "ploc_max": 4,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_while_lloc() {
        check_metrics::<JavaParser>(
            "
            int i=0; // +1
            while(i < 10) { // +1
                i++; // +1
                System.out.println(i); // +1
             }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 5,
                  "ploc": 5,
                  "lloc": 4,
                  "cloc": 4,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 5.0,
                  "ploc_average": 5.0,
                  "lloc_average": 4.0,
                  "cloc_average": 4.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 5,
                  "sloc_max": 5,
                  "cloc_min": 4,
                  "cloc_max": 4,
                  "ploc_min": 5,
                  "ploc_max": 5,
                  "lloc_min": 4,
                  "lloc_max": 4,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_do_while_lloc() {
        check_metrics::<JavaParser>(
            "
            int i=0; // +1
            do { // +1
                i++; // +1
                System.out.println(i); // +1
             } while(i < 10)",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 5,
                  "ploc": 5,
                  "lloc": 4,
                  "cloc": 4,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 5.0,
                  "ploc_average": 5.0,
                  "lloc_average": 4.0,
                  "cloc_average": 4.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 5,
                  "sloc_max": 5,
                  "cloc_min": 4,
                  "cloc_max": 4,
                  "ploc_min": 5,
                  "ploc_max": 5,
                  "lloc_min": 4,
                  "lloc_max": 4,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_switch_lloc() {
        check_metrics::<JavaParser>(
            "switch(grade) { // +1
                case 'A' :
                   System.out.println(\"Pass with distinction\"); // +1
                   break; // +1
                case 'B' :
                case 'C' :
                   System.out.println(\"Pass\"); // +1
                   break; // +1
                case 'D' :
                   System.out.println(\"At risk\"); // +1
                case 'F' :
                   System.out.println(\"Fail\"); // +1
                   break; // +1
                default :
                   System.out.println(\"Invalid grade\"); // +1
             }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 16,
                  "ploc": 16,
                  "lloc": 9,
                  "cloc": 9,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 16.0,
                  "ploc_average": 16.0,
                  "lloc_average": 9.0,
                  "cloc_average": 9.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 16,
                  "sloc_max": 16,
                  "cloc_min": 9,
                  "cloc_max": 9,
                  "ploc_min": 16,
                  "ploc_max": 16,
                  "lloc_min": 9,
                  "lloc_max": 9,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_continue_lloc() {
        check_metrics::<JavaParser>(
            "int max = 10; // +1

            for (int i = 0; i < max; i++) { // +1
                if(i % 2 == 0) { continue;} + 2
                System.out.println(i); // +1
             }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 6,
                  "ploc": 5,
                  "lloc": 5,
                  "cloc": 3,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 6.0,
                  "ploc_average": 5.0,
                  "lloc_average": 5.0,
                  "cloc_average": 3.0,
                  "blank_average": 1.0,
                  "dloc_average": 0.0,
                  "sloc_min": 6,
                  "sloc_max": 6,
                  "cloc_min": 3,
                  "cloc_max": 3,
                  "ploc_min": 5,
                  "ploc_max": 5,
                  "lloc_min": 5,
                  "lloc_max": 5,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_try_lloc() {
        check_metrics::<JavaParser>(
            "try { // +1
                int[] myNumbers = {1, 2, 3}; // +1
                System.out.println(myNumbers[10]); // +1
              } catch (Exception e) {
                System.out.println(e.getMessage()); // +1
                throw e; // +1
              }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 7,
                  "ploc": 7,
                  "lloc": 5,
                  "cloc": 5,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 7.0,
                  "ploc_average": 7.0,
                  "lloc_average": 5.0,
                  "cloc_average": 5.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 7,
                  "sloc_max": 7,
                  "cloc_min": 5,
                  "cloc_max": 5,
                  "ploc_min": 7,
                  "ploc_max": 7,
                  "lloc_min": 5,
                  "lloc_max": 5,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_class_loc() {
        check_metrics::<JavaParser>(
            "
            public class Person {
              private String name;
              public Person(String name){
                this.name = name; // +1
              }
              public String getName() {
                return name; // +1
              }
            }",
            "foo.java",
            |metric| {
                // Spaces: 4
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 9,
                  "ploc": 9,
                  "lloc": 2,
                  "cloc": 2,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 2.25,
                  "ploc_average": 2.25,
                  "lloc_average": 0.5,
                  "cloc_average": 0.5,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 9,
                  "cloc_min": 1,
                  "cloc_max": 2,
                  "ploc_min": 3,
                  "ploc_max": 9,
                  "lloc_min": 1,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_expressions_lloc() {
        check_metrics::<JavaParser>(
            "int x = 10;                                                            // +1 local var declaration
            x=+89;                                                                  // +1 expression statement
            int y = x * 2;                                                          // +1 local var declaration
            IntFunction double = (n) -> n*2;                                        // +1 local var declaration
            int y2 = double(x);                                                     // +1 local var declaration
            System.out.println(\"double \" + x + \" = \" + y2);                     // +1 expression statement
            String message = (x % 2) == 0 ? \"Evenly done.\" : \"Oddly done.\";     // +1 local var declaration
            Object done = (Runnable) () -> { System.out.println(\"Done!\"); };      // +2 local var declaration + expression statement
            String s = \"string\";                                                  // +1 local var declaration
            boolean isS = (s instanceof String);                                    // +1 local var declaration
            done.run();                                                             // +1 expression statement
            ",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 11,
                  "ploc": 11,
                  "lloc": 12,
                  "cloc": 11,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 11.0,
                  "ploc_average": 11.0,
                  "lloc_average": 12.0,
                  "cloc_average": 11.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 11,
                  "sloc_max": 11,
                  "cloc_min": 11,
                  "cloc_max": 11,
                  "ploc_min": 11,
                  "ploc_max": 11,
                  "lloc_min": 12,
                  "lloc_max": 12,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_statement_inline_loc() {
        check_metrics::<JavaParser>(
            "for (int i = 0; i < 100; i++) { System.out.println(\"hello\"); }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 1,
                  "ploc": 1,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 1.0,
                  "ploc_average": 1.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 1,
                  "sloc_max": 1,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 1,
                  "ploc_max": 1,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_general_loc() {
        check_metrics::<JavaParser>(
            "int max = 100;

            /*
              Loop through and print
                from: 0
                to: max
            */
            for (int i = 0; i < max; i++) {
               // Print the value
               System.out.println(i);
             }",
            "foo.java",
            |metric| {
                // Spaces: 1
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 11,
                  "ploc": 4,
                  "lloc": 3,
                  "cloc": 6,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 11.0,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 6.0,
                  "blank_average": 1.0,
                  "dloc_average": 0.0,
                  "sloc_min": 11,
                  "sloc_max": 11,
                  "cloc_min": 6,
                  "cloc_max": 6,
                  "ploc_min": 4,
                  "ploc_max": 4,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_main_class_loc() {
        check_metrics::<JavaParser>(
            "package com.company;
             /**
             * The HelloWorldApp class implements an application that
             * simply prints \"Hello World!\" to standard output.
             */

            class HelloWorldApp {
              public void main(String[] args) {
                String message = args.length == 0 ? \"Hello empty world\" : \"Hello world\"; // +1 lloc : 1 var assignment
                System.out.println(message); // Display the string. +1 lloc
              }
            }",
            "foo.java",
            |metric| {
                // Spaces: 3
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 12,
                  "ploc": 7,
                  "lloc": 2,
                  "cloc": 6,
                  "blank": 1,
                  "dloc": 4,
                  "sloc_average": 4.0,
                  "ploc_average": 2.3333333333333335,
                  "lloc_average": 0.6666666666666666,
                  "cloc_average": 2.0,
                  "blank_average": 0.3333333333333333,
                  "dloc_average": 1.3333333333333333,
                  "sloc_min": 4,
                  "sloc_max": 12,
                  "cloc_min": 2,
                  "cloc_max": 6,
                  "ploc_min": 4,
                  "ploc_max": 7,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 4
                }
                "#
                );
            },
        );
    }

    /// Java's row of `multiline_string_ploc_consistent_across_languages`
    /// (#778): a text block's interior rows are code. Its
    /// `multiline_string_fragment` is one node from the opening `"""` to
    /// the closing one, so no node starts on an interior row and only the
    /// `string_literal` arm credits it. A text block opens with a line
    /// terminator, so the shape is one row longer than the quoted form's;
    /// one interior row holds text and one is empty.
    #[cfg(feature = "java")]
    #[test]
    fn java_text_block_interior_rows_are_ploc() {
        check_metrics::<JavaParser>(
            "class A { String s = \"\"\"\nline1\n\nline3\"\"\"; }",
            "foo.java",
            |metric| {
                // expected: four rows — the opening `"""` row, `line1`,
                // the empty row and the closing row — all code. Left to
                // the catch-all, the literal credits its opening row
                // alone and both interior rows read blank: ploc 2.
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    #[cfg(feature = "go")]
    #[test]
    fn go_general_loc() {
        check_metrics::<GoParser>(
            "package main

            // entrypoint
            func main() {
                /* loop body */
                for i := 0; i < 10; i++ {
                    fmt.Println(i)
                }
            }",
            "foo.go",
            |metric| {
                // Spaces: 2 (unit + main).
                // lloc: for_statement (+1), fmt.Println expression (+1).
                //       `i := 0` and `i++` inside the for-clause are gated.
                // cloc: 2 comments (line + block).
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 9,
                  "ploc": 6,
                  "lloc": 2,
                  "cloc": 2,
                  "blank": 1,
                  "dloc": 1,
                  "sloc_average": 4.5,
                  "ploc_average": 3.0,
                  "lloc_average": 1.0,
                  "cloc_average": 1.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.5,
                  "sloc_min": 6,
                  "sloc_max": 9,
                  "cloc_min": 1,
                  "cloc_max": 2,
                  "ploc_min": 5,
                  "ploc_max": 6,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 1
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "go")]
    #[test]
    fn go_for_clause_does_not_double_count_lloc() {
        // Bare `for` body has only a return; the `for_statement` itself is the
        // single logical line. Confirms ShortVarDeclaration in a for-clause
        // does not add an extra lloc.
        check_metrics::<GoParser>(
            "package main
            func f(n int) int {
                for i := 0; i < n; i++ {
                    return i
                }
                return 0
            }",
            "foo.go",
            |metric| {
                // Expected lloc: for (+1), return (+1), return (+1) = 3.
                // Without the gate, ShortVarDeclaration would add an extra (+1).
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    #[cfg(feature = "go")]
    #[test]
    fn go_blank() {
        check_metrics::<GoParser>(
            "package main

            func foo() {
                x := 1

                y := 2
            }",
            "foo.go",
            |metric| {
                // Spaces: 2 (unit + foo).
                // blank: 2 (lines 2 and 5 are empty).
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 7,
                  "ploc": 5,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 2,
                  "dloc": 0,
                  "sloc_average": 3.5,
                  "ploc_average": 2.5,
                  "lloc_average": 1.0,
                  "cloc_average": 0.0,
                  "blank_average": 1.0,
                  "dloc_average": 0.0,
                  "sloc_min": 5,
                  "sloc_max": 7,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 4,
                  "ploc_max": 5,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 1,
                  "blank_max": 2,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "go")]
    #[test]
    fn go_cloc_line_comments() {
        check_metrics::<GoParser>(
            "package main

            // helper adds two numbers.
            // It returns their sum.
            func add(a, b int) int {
                // compute the result
                return a + b
            }",
            "foo.go",
            |metric| {
                // Spaces: 2 (unit + add).
                // cloc: 3 lines with `//` comments.
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 8,
                  "ploc": 4,
                  "lloc": 1,
                  "cloc": 3,
                  "blank": 1,
                  "dloc": 2,
                  "sloc_average": 4.0,
                  "ploc_average": 2.0,
                  "lloc_average": 0.5,
                  "cloc_average": 1.5,
                  "blank_average": 0.5,
                  "dloc_average": 1.0,
                  "sloc_min": 4,
                  "sloc_max": 8,
                  "cloc_min": 1,
                  "cloc_max": 3,
                  "ploc_min": 3,
                  "ploc_max": 4,
                  "lloc_min": 1,
                  "lloc_max": 1,
                  "blank_min": 0,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 2
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "go")]
    #[test]
    fn go_cloc_block_comments() {
        check_metrics::<GoParser>(
            "package main

            /* block comment
               spanning two lines */
            func foo() {
                x := 1 /* inline block */
            }",
            "foo.go",
            |metric| {
                // Spaces: 2 (unit + foo).
                // cloc: 2-line block comment + inline block = 3 comment lines.
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 7,
                  "ploc": 4,
                  "lloc": 1,
                  "cloc": 3,
                  "blank": 1,
                  "dloc": 2,
                  "sloc_average": 3.5,
                  "ploc_average": 2.0,
                  "lloc_average": 0.5,
                  "cloc_average": 1.5,
                  "blank_average": 0.5,
                  "dloc_average": 1.0,
                  "sloc_min": 3,
                  "sloc_max": 7,
                  "cloc_min": 1,
                  "cloc_max": 3,
                  "ploc_min": 3,
                  "ploc_max": 4,
                  "lloc_min": 1,
                  "lloc_max": 1,
                  "blank_min": 0,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 2
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "go")]
    #[test]
    fn go_lloc_if_for_switch() {
        check_metrics::<GoParser>(
            "package main

            func foo(n int) int {
                if n > 0 {
                    for i := 0; i < n; i++ {
                        switch i {
                        }
                    }
                }
                return n
            }",
            "foo.go",
            |metric| {
                // Spaces: 2 (unit + foo).
                // lloc: if (+1), for (+1), switch (+1), return (+1) = 4.
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 11,
                  "ploc": 10,
                  "lloc": 4,
                  "cloc": 0,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 5.5,
                  "ploc_average": 5.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 9,
                  "sloc_max": 11,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 9,
                  "ploc_max": 10,
                  "lloc_min": 4,
                  "lloc_max": 4,
                  "blank_min": 0,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "go")]
    #[test]
    fn go_lloc_go_defer() {
        check_metrics::<GoParser>(
            "package main

            func foo() {
                go run()
                defer cleanup()
            }",
            "foo.go",
            |metric| {
                // Spaces: 2 (unit + foo).
                // lloc: go (+1), defer (+1) = 2.
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 6,
                  "ploc": 5,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 2.5,
                  "lloc_average": 1.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 4,
                  "sloc_max": 6,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 4,
                  "ploc_max": 5,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "go")]
    #[test]
    fn go_lloc_var_const_declarations() {
        check_metrics::<GoParser>(
            "package main

            func foo() {
                var x int
                var y = 10
                const z = 42
                a := 3
                a = 4
            }",
            "foo.go",
            |metric| {
                // Spaces: 2 (unit + foo).
                // lloc: var (+1), var (+1), const (+1),
                //       short_var_decl (+1), assignment (+1) = 5.
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 9,
                  "ploc": 8,
                  "lloc": 5,
                  "cloc": 0,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 4.5,
                  "ploc_average": 4.0,
                  "lloc_average": 2.5,
                  "cloc_average": 0.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 7,
                  "sloc_max": 9,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 7,
                  "ploc_max": 8,
                  "lloc_min": 5,
                  "lloc_max": 5,
                  "blank_min": 0,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "go")]
    #[test]
    fn go_lloc_select() {
        check_metrics::<GoParser>(
            "package main

            func foo(ch chan int) {
                select {
                case v := <-ch:
                    _ = v
                }
            }",
            "foo.go",
            |metric| {
                // Spaces: 2 (unit + foo).
                // lloc: select (+1), assignment `_ = v` (+1) = 2.
                // `case v := <-ch:` is a receive_statement inside a
                // communication_case, not a ShortVarDeclaration.
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 8,
                  "ploc": 7,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 4.0,
                  "ploc_average": 3.5,
                  "lloc_average": 1.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 6,
                  "sloc_max": 8,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 6,
                  "ploc_max": 7,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "go")]
    #[test]
    fn go_sloc_multiline_function() {
        check_metrics::<GoParser>(
            "package main

            func add(
                a int,
                b int,
            ) int {
                return a + b
            }",
            "foo.go",
            |metric| {
                // Spaces: 2 (unit + add).
                // The multi-line signature should count each line as sloc.
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 8,
                  "ploc": 7,
                  "lloc": 1,
                  "cloc": 0,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 4.0,
                  "ploc_average": 3.5,
                  "lloc_average": 0.5,
                  "cloc_average": 0.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 6,
                  "sloc_max": 8,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 6,
                  "ploc_max": 7,
                  "lloc_min": 1,
                  "lloc_max": 1,
                  "blank_min": 0,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "go")]
    #[test]
    fn go_code_comment_same_line() {
        check_metrics::<GoParser>(
            "package main

            func foo() {
                x := 1 // initialize x
                y := 2 // initialize y
            }",
            "foo.go",
            |metric| {
                // Spaces: 2 (unit + foo).
                // cloc: 2 (inline comments on code lines).
                // blank: 1 (line between package and func).
                // The code+comment lines should count for both ploc and cloc.
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 6,
                  "ploc": 5,
                  "lloc": 2,
                  "cloc": 2,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 2.5,
                  "lloc_average": 1.0,
                  "cloc_average": 1.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 4,
                  "sloc_max": 6,
                  "cloc_min": 2,
                  "cloc_max": 2,
                  "ploc_min": 4,
                  "ploc_max": 5,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_grammar_smoke() {
        // Pin the contract that tree-sitter-perl 1.1.2 cleanly parses every
        // Perl construct exercised by the rest of the `perl_*` test suite.
        // If a future grammar bump turns one of these into an error tree,
        // the metric assertions might still pass numerically by coincidence;
        // this test fails loudly instead.
        assert_perl_parses_cleanly(
            "use strict;
use warnings;

# line comment

=pod
multi-line POD
=cut

sub factorial {
    my ($n) = @_;
    return 1 if $n <= 1;
    return $n * factorial($n - 1);
}

my @arr = (1, 2, 3);
my %hash = (a => 1, b => 2);
my $closure = sub { return $_[0] + 1; };

for my $i (1..3) {
    if ($i % 2 == 0) {
        print \"even\\n\";
    } elsif ($i == 1) {
        print \"one\\n\";
    } else {
        print \"odd\\n\";
    }
}

while ($x > 0) {
    last if $x == 0;
    $x--;
}

unless ($done) {
    next;
}

my $heredoc = <<END;
hello
END
",
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_blank() {
        check_metrics::<PerlParser>(
            "

my $a = 42;

my $b = 43;

",
            "foo.pl",
            |metric| {
                insta::assert_json_snapshot!(metric.loc, @r#"
                {
                  "sloc": 3,
                  "ploc": 2,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 2.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 1.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_no_zero_blank() {
        // Blank line interleaved with code that carries trailing comments —
        // stresses the `blank = sloc - (ploc ∪ cloc lines)` union math.
        check_metrics::<PerlParser>(
            "my $a = 1;
my $b = 2;

my $c = 3; # trailing
my $d = 4; # trailing
my $e = 5;",
            "foo.pl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_blank_zero_sanity() {
        // Sanity check: blank must report 0, never go negative, when the
        // input has no blank lines.
        check_metrics::<PerlParser>(
            "my $a = 1;
my $b = 2;",
            "foo.pl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 2);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// expected: row 0 is comment-only, row 1 is code carrying a trailing
    /// comment, row 2 is code — so `ploc 2` and `cloc 2`, with row 1 in
    /// both tallies. This pinned `ploc 3` until #1137: the `#` token
    /// inside the `comments` node reached the PLOC catch-all, which also
    /// reclassified row 0 from comment-only to code-and-comment.
    #[cfg(feature = "perl")]
    #[test]
    fn perl_cloc_line_comments() {
        check_metrics::<PerlParser>(
            "# top comment
my $a = 1; # trailing
my $b = 2;",
            "foo.pl",
            |metric| {
                insta::assert_json_snapshot!(metric.loc, @r#"
                {
                  "sloc": 3,
                  "ploc": 2,
                  "lloc": 2,
                  "cloc": 2,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 2.0,
                  "lloc_average": 2.0,
                  "cloc_average": 2.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 2,
                  "cloc_max": 2,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_cloc_pod_block() {
        check_metrics::<PerlParser>(
            "my $x = 1;
=pod
multi-line
pod block
=cut
my $y = 2;",
            "foo.pl",
            |metric| {
                insta::assert_json_snapshot!(metric.loc, @r#"
                {
                  "sloc": 6,
                  "ploc": 2,
                  "lloc": 2,
                  "cloc": 4,
                  "blank": 0,
                  "dloc": 4,
                  "sloc_average": 6.0,
                  "ploc_average": 2.0,
                  "lloc_average": 2.0,
                  "cloc_average": 4.0,
                  "blank_average": 0.0,
                  "dloc_average": 4.0,
                  "sloc_min": 6,
                  "sloc_max": 6,
                  "cloc_min": 4,
                  "cloc_max": 4,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 4,
                  "dloc_max": 4
                }
                "#);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_lloc_simple_statements() {
        check_metrics::<PerlParser>(
            "my $a = 1;
my $b = 2;
my $c = 3;",
            "foo.pl",
            |metric| {
                insta::assert_json_snapshot!(metric.loc, @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 3.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_lloc_compound_statements() {
        check_metrics::<PerlParser>(
            "if ($x) {
    print 'a';
}
while ($n > 0) {
    $n--;
}",
            "foo.pl",
            |metric| {
                insta::assert_json_snapshot!(metric.loc, @r#"
                {
                  "sloc": 6,
                  "ploc": 6,
                  "lloc": 4,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 6.0,
                  "ploc_average": 6.0,
                  "lloc_average": 4.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 6,
                  "sloc_max": 6,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 6,
                  "ploc_max": 6,
                  "lloc_min": 4,
                  "lloc_max": 4,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_lloc_postfix_form_counts_once() {
        // `do_thing() if cond;` is one logical line — wrapped in
        // single_line_statement; the inner if_simple_statement does not
        // add a second LLOC.
        check_metrics::<PerlParser>(
            "sub f {
    return 1 if $_[0];
}",
            "foo.pl",
            |metric| {
                assert_eq!(metric.loc.lloc(), 1);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_lloc_use_statement() {
        check_metrics::<PerlParser>(
            "use strict;
use warnings;
my $x = 1;",
            "foo.pl",
            |metric| {
                insta::assert_json_snapshot!(metric.loc, @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 3.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_lloc_for_loop() {
        check_metrics::<PerlParser>(
            "for my $i (1..3) {
    print $i;
}",
            "foo.pl",
            |metric| {
                // `for_statement_2` (+1) and `print …;` SEMI in block (+1) → 2
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_lloc_loop_control_statement() {
        check_metrics::<PerlParser>(
            "while (1) {
    last if $done;
}",
            "foo.pl",
            |metric| {
                // while_statement (+1) + loop_control_statement (+1) = 2
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_lloc_no_double_count_inside_single_line_statement() {
        // SEMI inside a single_line_statement (postfix form) is a child of
        // if_simple_statement, not Block — so it must not add a second LLOC.
        check_metrics::<PerlParser>(
            "sub f {
    print 'a' unless $_[0];
}",
            "foo.pl",
            |metric| {
                assert_eq!(metric.loc.lloc(), 1);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_lloc_function_definition_not_counted() {
        // `sub f { ... }` itself is a function space, not an LLOC; only its
        // body statements count.
        check_metrics::<PerlParser>(
            "sub f {
    my $x = 1;
}",
            "foo.pl",
            |metric| {
                assert_eq!(metric.loc.lloc(), 1);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_lloc_anonymous_function() {
        // `my $f = sub { return 1; };` — the assignment is one LLOC at the
        // top level (the SEMI after `};`); the `return 1;` inside the
        // anonymous function block is a second LLOC inside the closure.
        check_metrics::<PerlParser>("my $f = sub { return 1; };", "foo.pl", |metric| {
            assert_eq!(metric.loc.lloc(), 2);
        });
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_multiline_string_assignment_ploc() {
        // Regression test for issue #778: interior rows of a multi-line string
        // literal are real code, not blank lines, and must be credited to PLOC
        // exactly as Python does (#415). Previously Perl no-op'd its string
        // kinds, so row 1 reached neither PLOC nor CLOC and `blank =
        // sloc - ploc - cloc` mislabelled it as blank (ploc was 2, blank 1).
        // Row 0 holds `my $s = "line1`, row 1 `line2`, row 2 `line3";`.
        check_metrics::<PerlParser>(
            "my $s = \"line1
line2
line3\";",
            "foo.pl",
            |metric| {
                // Three physical rows, all code, no blanks — matching Python.
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    // The union of the fixture languages below, so a feature subset that
    // enables none of them makes this test *absent* rather than failing
    // in a way that reads as a defect in whatever is being changed
    // (`docs/development/testing.md`). Every call site carries its own
    // narrower gate, so if the test exists at least one row runs and it
    // cannot go vacuous.
    #[cfg(any(
        feature = "bash",
        feature = "c",
        feature = "elixir",
        feature = "go",
        feature = "irules",
        feature = "kotlin",
        feature = "mozcpp",
        feature = "mozjs",
        feature = "perl",
        feature = "php",
        feature = "python",
        feature = "ruby",
        feature = "tcl",
    ))]
    #[test]
    fn multiline_string_ploc_consistent_across_languages() {
        // Cross-language parity for issue #778: the SAME 3-line string
        // assignment must report identical ploc / blank in every language
        // that has a multi-line string literal. The canonical value is
        // Python's #415 decision: all three rows are code, none are blank.
        // `check_metrics` takes a plain `fn(CodeMetrics)`, so the shared
        // assertion is a named function rather than a capturing closure and
        // must take its argument by value to match that pointer type.
        //
        // The middle row is **empty**, and that is the point (#1412).
        // Until then every fixture here read `line1\nline2\nline3`, which
        // a language passes whether or not it credits an interior row
        // with no text — so the table could not see either #1396 (PHP) or
        // #1412 (Bash), the two defects it is the cross-language home
        // for. C is the one language that cannot express the shape: its
        // multi-row literal is a backslash-newline continuation, and an
        // unescaped empty row ends the string, so its row keeps `line2`.
        //
        // Gated on its own callers rather than on the test's union: Go is
        // in the union and is the one row with different expectations, so
        // an ungated helper is dead code in a Go-only build.
        #[cfg(any(
            feature = "bash",
            feature = "c",
            feature = "elixir",
            feature = "irules",
            feature = "kotlin",
            feature = "mozcpp",
            feature = "mozjs",
            feature = "perl",
            feature = "php",
            feature = "python",
            feature = "ruby",
            feature = "tcl",
        ))]
        #[allow(clippy::needless_pass_by_value)]
        fn assert_three_code_rows(metric: crate::CodeMetrics) {
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        }
        // The heredoc forms carry their opener and terminator on rows of
        // their own, so they are four rows rather than three.
        #[cfg(any(feature = "bash", feature = "php"))]
        #[allow(clippy::needless_pass_by_value)]
        fn assert_four_code_rows(metric: crate::CodeMetrics) {
            assert_eq!(metric.loc.sloc(), 4);
            assert_eq!(metric.loc.ploc(), 4);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        }
        #[cfg(feature = "python")]
        check_metrics::<PythonParser>(
            "s = \"\"\"line1\n\nline3\"\"\"",
            "foo.py",
            assert_three_code_rows,
        );
        #[cfg(feature = "perl")]
        check_metrics::<PerlParser>(
            "my $s = \"line1\n\nline3\";",
            "foo.pl",
            assert_three_code_rows,
        );
        #[cfg(feature = "ruby")]
        check_metrics::<RubyParser>("s = \"line1\n\nline3\"", "foo.rb", assert_three_code_rows);
        // Go, Kotlin, and Mozilla-C++ reach the same shared
        // `add_multiline_string_ploc` helper through their own
        // raw-string kinds (`raw_string_literal`,
        // `multiline_string_literal`, `raw_string_literal`), and were
        // the three call sites of it that no test exercised. Each needs
        // its own syntax, so they cannot reuse the quoted form above.
        #[cfg(feature = "go")]
        check_metrics::<GoParser>(
            "package p\n\nvar s = `line1\n\nline3`",
            "foo.go",
            |metric| {
                // Two extra code rows for `package p` and the blank
                // between it and the declaration, which Go requires.
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 1);
            },
        );
        #[cfg(feature = "kotlin")]
        check_metrics::<KotlinParser>(
            "val s = \"\"\"line1\n\nline3\"\"\"",
            "foo.kt",
            assert_three_code_rows,
        );
        #[cfg(feature = "mozcpp")]
        check_metrics::<MozcppParser>(
            "const char* s = R\"(line1\n\nline3)\";",
            "foo.cpp",
            assert_three_code_rows,
        );
        // C has no raw string; tree-sitter-c folds a backslash-newline
        // continuation into one `string_literal` spanning every row, and
        // that continuation is why the C row below is the one that keeps
        // a non-empty middle line.
        // Mozjs carries the same `template_string` arm as its upstream
        // JS siblings, but only `.jsm` routes to it, so the JavaScript
        // and TypeScript template tests never reach this copy.
        #[cfg(feature = "c")]
        check_metrics::<CParser>(
            "const char* s = \"line1\\\nline2\\\nline3\";",
            "foo.c",
            assert_three_code_rows,
        );
        #[cfg(feature = "mozjs")]
        check_metrics::<MozjsParser>(
            "const s = `line1\n\nline3`;",
            "foo.jsm",
            assert_three_code_rows,
        );
        // The four languages #778 missed, added by #1260. Bash's shape is
        // the single-quoted `raw_string`; Tcl and its iRules dialect spell
        // the literal `quoted_word`; Elixir routes the `quoted_content`
        // every one of its string forms wraps.
        #[cfg(feature = "bash")]
        check_metrics::<BashParser>("s='line1\n\nline3'", "foo.sh", assert_three_code_rows);
        #[cfg(feature = "tcl")]
        check_metrics::<TclParser>(
            "set s \"line1\n\nline3\"",
            "foo.tcl",
            assert_three_code_rows,
        );
        #[cfg(feature = "irules")]
        check_metrics::<IrulesParser>(
            "set s \"line1\n\nline3\"",
            "foo.irule",
            assert_three_code_rows,
        );
        #[cfg(feature = "elixir")]
        check_metrics::<ElixirParser>("s = \"line1\n\nline3\"", "foo.ex", assert_three_code_rows);
        // PHP was absent from this table entirely — including for the
        // quoted forms #778 routed — which is half of why #1396 survived
        // #778.
        #[cfg(feature = "php")]
        check_metrics::<PhpParser>(
            "<?php $s = \"line1\n\nline3\";",
            "foo.php",
            assert_three_code_rows,
        );
        // The two heredocs. Neither language's quoted form above can
        // reach the defect its heredoc had: PHP's `heredoc` wrapper
        // (#1396) and Bash's `heredoc_redirect` (#1412) are separate
        // grammar nodes from the quoted literal, and each dropped a body
        // row that had no text.
        #[cfg(feature = "php")]
        check_metrics::<PhpParser>(
            "<?php $s = <<<EOT\n\nline3\nEOT;",
            "foo.php",
            assert_four_code_rows,
        );
        #[cfg(feature = "bash")]
        check_metrics::<BashParser>("cat <<EOT\n\nline3\nEOT", "foo.sh", assert_four_code_rows);
    }

    #[cfg(any(
        feature = "bash",
        feature = "elixir",
        feature = "irules",
        feature = "php",
        feature = "tcl",
    ))]
    #[test]
    fn multiline_literal_ending_at_eof_credits_every_row() {
        // The #1260 fix lives in exactly the class both metric harnesses
        // normalise away: `check_metrics` and the integration
        // `read_file_with_eol` path each force a trailing newline, so a
        // node ending at EOF is unreachable from either and a test written
        // the ordinary way passes against unfixed code (#1051, #1067 —
        // `docs/development/testing.md`). These fixtures reach the parser
        // byte-for-byte through `metrics_verbatim`, with the closing
        // delimiter as the last byte of the file.
        //
        // The interior row is empty in every fixture, for the reason the
        // sibling table above records: `line1\nline2\nline3` passes
        // whether or not a textless interior row is credited, so the
        // table could not see #1396 or #1412.
        //
        // `(language, source, rows the file has)`. Every row is fully
        // code and none blank.
        const FIXTURES: &[(crate::LANG, &[u8], u64)] = &[
            #[cfg(feature = "bash")]
            (crate::LANG::Bash, b"s='line1\n\nline3'", 3),
            #[cfg(feature = "tcl")]
            (crate::LANG::Tcl, b"set s \"line1\n\nline3\"", 3),
            #[cfg(feature = "irules")]
            (crate::LANG::Irules, b"set s \"line1\n\nline3\"", 3),
            #[cfg(feature = "elixir")]
            (crate::LANG::Elixir, b"s = \"line1\n\nline3\"", 3),
            #[cfg(feature = "php")]
            (crate::LANG::Php, b"<?php $s = \"line1\n\nline3\";", 3),
            // The heredocs, whose terminator is the file's last row —
            // the one shape a heredoc can end at EOF in.
            #[cfg(feature = "php")]
            (crate::LANG::Php, b"<?php $s = <<<EOT\n\nline3\nEOT;", 4),
            #[cfg(feature = "bash")]
            (crate::LANG::Bash, b"cat <<EOT\n\nline3\nEOT", 4),
            // Empty throughout, which is the shape whose body node
            // collapses to zero width (#1412).
            #[cfg(feature = "bash")]
            (crate::LANG::Bash, b"cat <<EOT\n\nEOT", 3),
        ];

        crate::test_support::assert_fixtures_present(FIXTURES);
        for &(lang, source, rows) in FIXTURES {
            let text = String::from_utf8_lossy(source);
            let loc = metrics_verbatim(lang, source, MetricsOptions::default()).loc;
            assert_eq!(loc.sloc(), rows, "{lang:?} sloc for {text:?}");
            assert_eq!(loc.ploc(), rows, "{lang:?} ploc for {text:?}");
            assert_eq!(loc.cloc(), 0, "{lang:?} cloc for {text:?}");
            assert_eq!(loc.blank(), 0, "{lang:?} blank for {text:?}");
        }
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_lloc_unless_until() {
        check_metrics::<PerlParser>(
            "unless ($x) {
    print 'a';
}
until ($n == 0) {
    $n--;
}",
            "foo.pl",
            |metric| {
                // unless_statement (+1) + print SEMI (+1) + until_statement (+1)
                // + $n-- SEMI (+1) = 4
                assert_eq!(metric.loc.lloc(), 4);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_lloc_heredoc_body_not_counted() {
        // Heredoc body content is data, not code: the body lines should not
        // contribute LLOC or PLOC.
        check_metrics::<PerlParser>(
            "my $s = <<END;
line1
line2
END
my $x = 1;",
            "foo.pl",
            |metric| {
                // Two top-level statements: the heredoc-using `my $s = …;`
                // and `my $x = 1;`.
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
        // Independent confirmation that the snippet is a valid heredoc and
        // not silently parsed as an error tree (which could otherwise yield
        // the same `lloc == 2.0` and mask a grammar regression).
        assert_perl_parses_cleanly(
            "my $s = <<END;
line1
line2
END
my $x = 1;",
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_lloc_package_and_require() {
        check_metrics::<PerlParser>(
            "package Foo;
require 5.010;
my $x = 1;",
            "foo.pl",
            |metric| {
                insta::assert_json_snapshot!(metric.loc, @r#"
                {
                  "sloc": 3,
                  "ploc": 3,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 3.0,
                  "lloc_average": 3.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 3,
                  "ploc_max": 3,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_blank() {
        check_metrics::<LuaParser>(
            "local x = 1

local y = 2",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_no_zero_blank() {
        // Blank line interleaved with code that carries trailing comments —
        // stresses the `blank = sloc - (ploc ∪ cloc lines)` union math.
        check_metrics::<LuaParser>(
            "local a = 1
local b = 2

local c = 3 -- trailing
local d = 4 -- trailing
local e = 5",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_blank_zero_sanity() {
        // Sanity check: blank must report 0, never go negative, when the
        // input has no blank lines.
        check_metrics::<LuaParser>(
            "local x = 1
local y = 2",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 2);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_cloc() {
        check_metrics::<LuaParser>(
            "-- single line comment
local x = 1
--[[
  block comment
  second line
]]",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 1);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 5);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_lloc() {
        check_metrics::<LuaParser>(
            "local function f(x)
  if x > 0 then
    local y = x + 1
    return y
  end
  return 0
end",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_no_string_lloc() {
        // Long strings spanning multiple lines must not inflate lloc.
        check_metrics::<LuaParser>(
            "local s = [[
  line one
  line two
]]",
            "foo.lua",
            |metric| {
                // #778: a multi-line long-bracket string credits every spanned
                // row to PLOC (matching Python's #415 decision), so all four
                // rows are code and none are blank. It still contributes a
                // single lloc — the assignment statement.
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    /// A `]]` that closes no comment is code. The `[[` / `]]` arm skips
    /// the brackets only under a `comment`. In a well-formed `string`
    /// both of their rows are credited whatever that arm does — the
    /// opening one by the string's arm or its parent, the closing one as
    /// the literal's last row — so no valid source shows the guard.
    /// Recovery does: where no token fits before a `]]`, the scanner
    /// hands back the padding as `string_content` and the `]]` as a
    /// block-string end, both direct children of the `ERROR`, with no
    /// `string` around them. The source does not compile, so this pins
    /// the recovery reading only
    /// (`docs/development/grammar_dispatch.md` §6).
    ///
    /// expected: three rows, each holding a token outside any comment —
    /// `x = (`, the stray `]]`, and `)` — so every row is code. Reading
    /// the `]]` as a comment's bracket credits its row to nothing, and
    /// the row falls to `blank`: ploc 2, blank 1.
    #[cfg(feature = "lua")]
    #[test]
    fn lua_closing_bracket_outside_a_comment_is_code() {
        const SOURCE: &str = "x = (\n]]\n)\n";
        let ast = crate::test_support::parse_named(crate::LANG::Lua, "foo.lua", SOURCE);
        let root = ast.root_node();
        let brackets = root.descendants_by_kind(&["]]"]);
        assert_eq!(brackets.len(), 1, "fixture drift: expected one `]]`");
        assert_eq!(
            (
                brackets[0].start_row(),
                brackets[0].parent().map(|parent| parent.kind())
            ),
            (1, Some("ERROR")),
            "fixture drift: the `]]` must open row 1 as a child of the `ERROR`"
        );

        let loc = metrics_verbatim(
            crate::LANG::Lua,
            SOURCE.as_bytes(),
            MetricsOptions::default().with_only(&[crate::Metric::Loc]),
        )
        .loc;
        assert_eq!(loc.sloc(), 3);
        assert_eq!(loc.ploc(), 3);
        assert_eq!(loc.cloc(), 0);
        assert_eq!(loc.blank(), 0);
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_no_functiondefinition_lloc() {
        // Anonymous function definition is an expression, not a statement.
        // The containing variable_declaration counts as lloc; FunctionDefinition must not.
        check_metrics::<LuaParser>(
            "local f = function(x)
  return x + 1
end",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_no_elseif_lloc() {
        // elseif_statement must not add lloc; only if_statement does.
        check_metrics::<LuaParser>(
            "local function f(x)
  if x > 0 then
    return 1
  elseif x < 0 then
    return -1
  else
    return 0
  end
end",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 9);
                assert_eq!(metric.loc.ploc(), 9);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_no_else_lloc() {
        // else_statement must not add lloc.
        check_metrics::<LuaParser>(
            "local function f(x)
  if x > 0 then
    return 1
  else
    return 0
  end
end",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_functiondeclaration_lloc() {
        // Named function declaration counts as one lloc.
        check_metrics::<LuaParser>(
            "function f()
  return 1
end",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_local_function_lloc() {
        // local function declaration is also a function_declaration node → one lloc.
        check_metrics::<LuaParser>(
            "local function g()
  return 2
end",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_for_numeric_lloc() {
        check_metrics::<LuaParser>(
            "for i = 1, 10 do
  print(i)
end",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_for_generic_lloc() {
        check_metrics::<LuaParser>(
            "for k, v in pairs(t) do
  print(k, v)
end",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_repeat_lloc() {
        check_metrics::<LuaParser>(
            "local i = 0
repeat
  i = i + 1
until i >= 10",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_local_decl_lloc() {
        check_metrics::<LuaParser>(
            "local x = 1
local y, z = 2, 3",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 2);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_function_call_lloc() {
        // Standalone function calls have no expression_statement wrapper in Lua.
        // They fall to the `_` branch → counted as ploc, not lloc.
        check_metrics::<LuaParser>(
            "print(\"hello\")
local x = 1",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 2);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_toplevel_assignment_lloc() {
        // Bare `x = 1` at chunk level: parent is Chunk, not VariableDeclaration,
        // so the parent-guard correctly counts it as 1 lloc.
        check_metrics::<LuaParser>(
            "x = 1
y, z = 2, 3",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 2);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_basic_loc() {
        check_metrics::<TsxParser>(
            "// A simple utility function
            function add(a: number, b: number): number {
                /* multi-line
                   comment */
                return a + b;
            }

            const greet = (name: string) => {
                return `Hello, ${name}`;
            };",
            "foo.tsx",
            |metric| {
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 10,
                  "ploc": 6,
                  "lloc": 3,
                  "cloc": 3,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 3.3333333333333335,
                  "ploc_average": 2.0,
                  "lloc_average": 1.0,
                  "cloc_average": 1.0,
                  "blank_average": 0.3333333333333333,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 10,
                  "cloc_min": 0,
                  "cloc_max": 3,
                  "ploc_min": 3,
                  "ploc_max": 6,
                  "lloc_min": 1,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_basic_loc() {
        check_metrics::<TypescriptParser>(
            "// Line comment
            /* Block
               comment */
            function greet(name: string): string {
                return `Hello, ${name}`;
            }

            const add = (a: number, b: number): number => a + b;",
            "foo.ts",
            |metric| {
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 8,
                  "ploc": 4,
                  "lloc": 2,
                  "cloc": 3,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 2.6666666666666665,
                  "ploc_average": 1.3333333333333333,
                  "lloc_average": 0.6666666666666666,
                  "cloc_average": 1.0,
                  "blank_average": 0.3333333333333333,
                  "dloc_average": 0.0,
                  "sloc_min": 1,
                  "sloc_max": 8,
                  "cloc_min": 0,
                  "cloc_max": 3,
                  "ploc_min": 1,
                  "ploc_max": 4,
                  "lloc_min": 0,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_comments() {
        check_metrics::<CsharpParser>(
            "for (int i = 0; i < 100; i++) {
               // Print hello
               System.Console.WriteLine(\"hello\");
               /// XML doc comment
               System.Console.WriteLine(\"hello\");
             }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 0);
                // Roslyn attaches no `///` to a statement (CS1587, #1613).
                assert_eq!(metric.loc.dloc(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_blank() {
        check_metrics::<CsharpParser>(
            "int x = 1;


            int y = 2;",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 2);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_sloc() {
        check_metrics::<CsharpParser>(
            "for (int i = 0; i < 100; i++) {
               System.Console.WriteLine(i);
             }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_module_sloc() {
        check_metrics::<CsharpParser>(
            "namespace HelloWorld {
              class Program { }
            }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 0);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_single_ploc() {
        check_metrics::<CsharpParser>("int x = 1;", "foo.cs", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_simple_ploc() {
        check_metrics::<CsharpParser>(
            "for (int i = 0; i < 100; i++) {
               System.Console.WriteLine(i);
             }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_multi_ploc() {
        check_metrics::<CsharpParser>(
            "int x = 1;
            for (int i = 0; i < 100; i++) {
               System.Console.WriteLine(i);
             }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_single_statement_lloc() {
        check_metrics::<CsharpParser>("int max = 10;", "foo.cs", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_for_lloc() {
        check_metrics::<CsharpParser>(
            "for (int i = 0; i < 10; i++) {
                System.Console.WriteLine(i);
            }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    /// A declaration a statement header holds is part of that statement
    /// and adds no logical line. The grammar spells each one as a bare
    /// `variable_declaration`; only a declaration *statement* is a
    /// `local_declaration_statement`, so `LocalDeclarationStatement`
    /// needs no header carve-out and this pins that the bare node stays
    /// uncounted.
    ///
    /// expected: `for` 1 + `using` 1 + `fixed` 1 = 3
    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_header_declarations_are_not_logical_lines() {
        check_metrics::<CsharpParser>(
            "class A { unsafe void F(int[] a) { for (int i = 0, j = 2; i < j; i++) { } using (var s = G()) { } fixed (int* p = a) { } } }",
            "foo.cs",
            |metric| assert_eq!(metric.loc.lloc(), 3),
        );
    }

    /// A declaration in a `switch` section is a statement wherever the
    /// `switch` sits. As a brace-less `for` body the `switch` puts no
    /// `block` between the declaration and the `for_statement`, and a
    /// carve-out that asked for an enclosing `for_statement` took the
    /// declaration for the header's and dropped it (#1887: 3 where the
    /// braced spelling counts 4).
    ///
    /// expected: `for` 1 + `switch` 1 + `int y = 1;` 1 + `break;` 1 = 4,
    /// with or without braces around the `for` body.
    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_braceless_for_body_declaration_counts() {
        check_metrics::<CsharpParser>(
            "class A { void F() { for (int i = 0; i < 2; i++) switch (i) { case 0: int y = 1; break; } } }",
            "foo.cs",
            |metric| assert_eq!(metric.loc.lloc(), 4),
        );
        check_metrics::<CsharpParser>(
            "class A { void F() { for (int i = 0; i < 2; i++) { switch (i) { case 0: int y = 1; break; } } } }",
            "foo.cs",
            |metric| assert_eq!(metric.loc.lloc(), 4),
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_foreach_lloc() {
        check_metrics::<CsharpParser>(
            "foreach (var item in items) {
                System.Console.WriteLine(item);
            }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_while_lloc() {
        check_metrics::<CsharpParser>(
            "int i = 0;
            while (i < 10) {
                i++;
            }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_do_while_lloc() {
        check_metrics::<CsharpParser>(
            "int i = 0;
            do {
                i++;
            } while (i < 10);",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_switch_lloc() {
        check_metrics::<CsharpParser>(
            "switch (x) {
                case 1: System.Console.WriteLine(1); break;
                case 2: System.Console.WriteLine(2); break;
                default: System.Console.WriteLine(0); break;
            }
            string s = x switch { 1 => \"one\", _ => \"other\" };",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 8);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_continue_lloc() {
        check_metrics::<CsharpParser>(
            "for (int i = 0; i < 10; i++) {
                if (i == 5) continue;
                System.Console.WriteLine(i);
            }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_try_lloc() {
        check_metrics::<CsharpParser>(
            "try {
                System.Console.WriteLine(\"try\");
            } catch (System.Exception e) {
                throw new System.Exception(\"caught\");
            } finally {
                System.Console.WriteLine(\"done\");
            }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_class_loc() {
        check_metrics::<CsharpParser>(
            "class A {
                int x;
                public void M() {
                    System.Console.WriteLine(x);
                }
            }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_expressions_lloc() {
        check_metrics::<CsharpParser>(
            "int a = 1;
            int b = 2;
            int c = a + b;
            System.Console.WriteLine(c);",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_statement_inline_loc() {
        check_metrics::<CsharpParser>(
            "if (x > 0) System.Console.WriteLine(x);",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 1);
                assert_eq!(metric.loc.ploc(), 1);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_general_loc() {
        check_metrics::<CsharpParser>(
            "using System;
            namespace Demo {
                class A {
                    public void M() {
                        Console.WriteLine(\"hi\");
                    }
                }
                class B {
                    public int N() { return 0; }
                }
            }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 11);
                assert_eq!(metric.loc.ploc(), 11);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_using_lloc() {
        // EC11 — `using_directive` does not bump LLOC; `using_statement`
        // (block form) and the C# 8 simple-using local-declaration
        // (`using var x = ...;`) both do, the latter via the standard
        // `LocalDeclarationStatement` path.
        check_metrics::<CsharpParser>(
            "using System;
            using System.IO;
            class A {
                public void M() {
                    using (var s = File.OpenRead(\"x\")) {
                        Console.WriteLine(s);
                    }
                    using var t = File.OpenRead(\"y\");
                    Console.WriteLine(t);
                }
            }",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 11);
                assert_eq!(metric.loc.ploc(), 11);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_basic() {
        check_metrics::<KotlinParser>(
            "// A simple function
            fun greet(name: String): String {
                val greeting = \"Hello, \" + name
                if (name.isEmpty()) {
                    return \"Hello, World!\"
                }
                return greeting
            }",
            "foo.kt",
            |metric| {
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 8,
                  "ploc": 7,
                  "lloc": 4,
                  "cloc": 1,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 4.0,
                  "ploc_average": 3.5,
                  "lloc_average": 2.0,
                  "cloc_average": 0.5,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 7,
                  "sloc_max": 8,
                  "cloc_min": 0,
                  "cloc_max": 1,
                  "ploc_min": 7,
                  "ploc_max": 7,
                  "lloc_min": 4,
                  "lloc_max": 4,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_bare_expression() {
        check_metrics::<KotlinParser>(
            "fun main() {
                val x = 42
                println(x)
                listOf(1, 2, 3).forEach { println(it) }
            }",
            "foo.kt",
            |metric| {
                // lloc should count: val x = 42 (PropertyDeclaration, +1)
                // + println(x) (CallExpression, parent=Block, +1)
                // + listOf(1, 2, 3).forEach { ... } (CallExpression, parent=Block, +1) = 3
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 5,
                  "ploc": 5,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 2.5,
                  "ploc_average": 2.5,
                  "lloc_average": 1.5,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 5,
                  "sloc_max": 5,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 5,
                  "ploc_max": 5,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_loc() {
        check_metrics::<BashParser>(
            "#!/bin/bash
# This is a comment
f() {
    echo 'hello'
}

# Another comment
f",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 8);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 3);
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    // CRLF regression tests: metrics must be identical regardless of line ending style.
    // These also serve as canaries for tree-sitter row-counting behaviour with \r bytes.

    #[cfg(feature = "python")]
    #[test]
    fn python_cloc_crlf_matches_lf() {
        check_metrics::<PythonParser>("# comment\nx = 1", "foo.py", |m| {
            assert_eq!(m.loc.cloc(), 1);
            assert_eq!(m.loc.ploc(), 1);
            assert_eq!(m.loc.sloc(), 2);
            assert_eq!(m.loc.blank(), 0);
        });
        check_metrics::<PythonParser>("# comment\r\nx = 1", "foo.py", |m| {
            assert_eq!(m.loc.cloc(), 1);
            assert_eq!(m.loc.ploc(), 1);
            assert_eq!(m.loc.sloc(), 2);
            assert_eq!(m.loc.blank(), 0);
        });
        // Lone-CR (old Mac line endings) is the true canary: without CR normalisation,
        // tree-sitter 0.26.8 only advances its row counter on \n, collapsing all content
        // onto row 0 and producing wrong sloc/cloc metrics.
        check_metrics::<PythonParser>("# comment\rx = 1", "foo.py", |m| {
            assert_eq!(m.loc.cloc(), 1);
            assert_eq!(m.loc.ploc(), 1);
            assert_eq!(m.loc.sloc(), 2);
            assert_eq!(m.loc.blank(), 0);
        });
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_blank_crlf_matches_lf() {
        check_metrics::<PythonParser>("# comment\n\nx = 1", "foo.py", |m| {
            assert_eq!(m.loc.blank(), 1);
        });
        check_metrics::<PythonParser>("# comment\r\n\r\nx = 1", "foo.py", |m| {
            assert_eq!(m.loc.blank(), 1);
        });
        // Lone-CR: without normalisation the blank \r line stays on row 0 and is not counted.
        check_metrics::<PythonParser>("# comment\r\rx = 1", "foo.py", |m| {
            assert_eq!(m.loc.blank(), 1);
        });
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_cloc_crlf_matches_lf() {
        check_metrics::<RustParser>(
            "fn f() {\n    // comment\n    let x = 1;\n}",
            "foo.rs",
            |m| {
                assert_eq!(m.loc.cloc(), 1);
                assert_eq!(m.loc.sloc(), 4);
            },
        );
        check_metrics::<RustParser>(
            "fn f() {\r\n    // comment\r\n    let x = 1;\r\n}",
            "foo.rs",
            |m| {
                assert_eq!(m.loc.cloc(), 1);
                assert_eq!(m.loc.sloc(), 4);
            },
        );
        // Lone-CR: without normalisation, tree-sitter 0.26.8 only advances its row counter on
        // \n, so all content collapses onto row 0 and sloc becomes 1 instead of 4.
        check_metrics::<RustParser>(
            "fn f() {\r    // comment\r    let x = 1;\r}",
            "foo.rs",
            |m| {
                assert_eq!(m.loc.cloc(), 1);
                assert_eq!(m.loc.sloc(), 4);
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_blank() {
        check_metrics::<TclParser>("set x 1\n\nset y 2", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 2);
            assert_eq!(metric.loc.lloc(), 2);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 1);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_no_zero_blank() {
        // Blank line interleaved with code that carries trailing comments —
        // ensures the `blank = sloc - (ploc ∪ cloc lines)` union math holds
        // when code and comment lines coincide.
        check_metrics::<TclParser>(
            "set a 1\nset b 2\n\nset c 3 ;# trailing\nset d 4 ;# trailing\nset e 5",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 1);
            },
        );
    }

    /// expected: row 0 is comment-only, row 1 is the sole code row — so
    /// `cloc 1 + ploc 1 == sloc 2`. This test pinned `ploc == 2` until
    /// #1135: the `LF` token terminating the comment row landed in the
    /// `_` catch-all and inserted that row into PLOC, which also drove
    /// `cloc + ploc` past `sloc`.
    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_cloc() {
        check_metrics::<TclParser>("# This is a comment\nset x 1", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 2);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.cloc(), 1);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_lloc() {
        check_metrics::<TclParser>(
            "proc f {x} {
    while {$x > 0} {
        if {$x > 10} {
            set x [expr {$x - 1}]
        }
    }
}",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_no_command_substitution_lloc() {
        // `string toupper` inside [...] is a sub-expression; only `puts` is top-level.
        check_metrics::<TclParser>("puts [string toupper x]", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_procedure_lloc() {
        check_metrics::<TclParser>("proc foo {} {\n    puts hello\n}", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.lloc(), 2);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_if_lloc() {
        check_metrics::<TclParser>("if {1} {\n    puts hello\n}", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.lloc(), 2);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_elseif_lloc() {
        // if=1 lloc, elseif=1 lloc, else adds 0 lloc
        check_metrics::<TclParser>(
            "if {$x > 10} {
    puts big
} elseif {$x > 5} {
    puts medium
} else {
    puts small
}",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_while_lloc() {
        check_metrics::<TclParser>(
            "while {$x > 0} {\n    set x [expr {$x - 1}]\n}",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_foreach_lloc() {
        check_metrics::<TclParser>(
            "foreach item {a b c} {\n    puts $item\n}",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_set_lloc() {
        check_metrics::<TclParser>("set x 42", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_global_lloc() {
        check_metrics::<TclParser>("global x", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_try_catch_lloc() {
        // try=1 lloc; catch command=1 lloc; commands inside bodies count separately
        check_metrics::<TclParser>(
            "catch {
    set x 1
} result
try {
    set y 2
} on error {msg} {
    puts $msg
}",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 8);
                assert_eq!(metric.loc.ploc(), 8);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_namespace_lloc() {
        check_metrics::<TclParser>(
            "namespace eval myns {\n    set x 1\n}",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_regexp_lloc() {
        check_metrics::<TclParser>("regexp {^[0-9]+$} $x", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_expr_cmd_lloc() {
        check_metrics::<TclParser>("expr {1 + 2}", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_no_expr_cmd_substitution_lloc() {
        // `expr` inside [...] is a sub-expression, not a statement; only `set` counts.
        check_metrics::<TclParser>("set x [expr {1 + 2}]", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_nested_commands_lloc() {
        // Commands inside proc body are recursively parsed; verify each counts.
        check_metrics::<TclParser>(
            "proc f {x} {
    set y [expr {$x * 2}]
    puts $y
}",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_command_lloc() {
        check_metrics::<TclParser>("puts hello", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_no_else_lloc() {
        // `else` block does not add a logical line.
        check_metrics::<TclParser>(
            "if {1} {\n    puts yes\n} else {\n    puts no\n}",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_no_finally_lloc() {
        // `finally` block, like `else`, does not add a logical line.
        // proc(1) + try(1) + puts_hi(1) + puts_done(1) + finally(0) = 4.
        check_metrics::<TclParser>(
            "proc f {} {\n    try {\n        puts hi\n    } finally {\n        puts done\n    }\n}",
            "foo.tcl",
            |metric| {
                assert_eq!(
                    metric.loc.lloc(),
                    4,
                    "finally adds 0 lloc; would be 5 if finally counted"
                );
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_multiline_block() {
        check_metrics::<TclParser>(
            "proc f {x} {
    set a 1

    set b 2
    return [expr {$a + $b}]
}",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_no_string_lloc() {
        // Multi-line double-quoted strings must not inflate lloc — only the
        // surrounding command should count. Mirrors lua_no_string_lloc and
        // elixir_no_string_content_lloc; pins the heredoc-shaped invariant
        // for Tcl quoted_word bodies.
        //
        // expected: three physical rows (`set s "line one`, `line two`,
        // `line three"`), all code — the interior row of a multi-line
        // string is PLOC, not blank (#1260, following #778 / #415). This
        // test pinned `ploc 2 / blank 1` until #1260; the row `line two`
        // held no node at all under the old arm list, so it reached
        // neither PLOC nor CLOC and `blank = sloc - ploc - cloc` claimed
        // it. `lloc` is unchanged: only the `set` command counts.
        check_metrics::<TclParser>(
            "set s \"line one\nline two\nline three\"",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_multiline_quoted_word_credits_every_row_to_ploc() {
        // Regression test for #1260. A Tcl `quoted_word` carries no child
        // per row — only the two `"` tokens — so its interior rows reached
        // neither PLOC nor CLOC and `blank = sloc - ploc - cloc` claimed
        // them.

        // expected: 4 rows — `set msg "line one`, `line two`,
        // `line three"`, `puts $msg` — all code, none blank. lloc 2 for the
        // `set` and the `puts` command.
        check_metrics::<TclParser>(
            "set msg \"line one\nline two\nline three\"\nputs $msg",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );

        // expected: 3 rows whose middle row is empty *inside* the literal —
        // `set msg "one`, ``, `three"`. Code, not blank, matching every
        // language that already routes a multi-line literal.
        check_metrics::<TclParser>("set msg \"one\n\nthree\"", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_braced_word_body_blank_rows_stay_blank() {
        // The #1260 arm deliberately stops at `quoted_word`. Tcl spells a
        // script body and a braced literal with one kind, `braced_word`,
        // and the grammar parses both as scripts — `puts {a\n\nb}` yields
        // `command` children exactly as a `proc` body does, which is why
        // #1318 had to tell the two roles apart out-of-band. Routing it
        // would turn every blank line inside every procedure into code.
        //
        // expected: 5 rows — `proc p {} {`, `    set x 1`, ``,
        // `    set y 2`, `}` — with row 3 genuinely blank, so sloc 5,
        // ploc 4, blank 1. lloc 3 = the procedure plus two `set` commands.
        check_metrics::<TclParser>(
            "proc p {} {\n    set x 1\n\n    set y 2\n}",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 1);
            },
        );
    }

    #[cfg(feature = "javascript")]
    #[test]
    fn javascript_blank() {
        check_metrics::<JavascriptParser>(
            "// header comment
        function f() {

            var x = 1;

            var y = 2;
        }",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 1);
                assert_eq!(metric.loc.blank(), 2);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "javascript")]
    #[test]
    fn javascript_cloc() {
        check_metrics::<JavascriptParser>(
            "// line comment
        /* block
           comment */
        function f() {
            return 1; // inline
        }",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 4);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "javascript")]
    #[test]
    fn javascript_cloc_html_comment() {
        // The Annex-B `<!-- -->` `html_comment` must count as CLOC, not
        // fall to the `_` arm and inflate PLOC (#697). Pre-fix this
        // fixture measured cloc 0 / ploc 4.
        check_metrics::<JavascriptParser>(
            "<!-- header comment -->
function f() {
  return 1;
}",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 1);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_blank() {
        check_metrics::<MozjsParser>(
            "function f() {

            var x = 1;

        }",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 2);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_cloc() {
        check_metrics::<MozjsParser>(
            "// header
        /* block comment */
        function f() {
            return 42;
        }",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_no_zero_blank() {
        // Blank line interleaved with code that carries trailing comments —
        // stresses the `blank = sloc - (ploc ∪ cloc lines)` union math.
        check_metrics::<MozjsParser>(
            "function f() {
  var a = 1;

  var b = 2; // trailing
  var c = 3; // trailing
}",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_arrow_function_loc() {
        check_metrics::<MozjsParser>(
            "const add = (a, b) => a + b;
        const greet = name => {
            return 'Hello ' + name;
        };",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_multiple_functions_loc() {
        check_metrics::<MozjsParser>(
            "function f() {
            return 1;
        }
        function g() {
            return 2;
        }",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_nested_function_loc() {
        check_metrics::<MozjsParser>(
            "function outer() {
            function inner() {
                return 1;
            }
            return inner();
        }",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_if_lloc() {
        check_metrics::<MozjsParser>(
            "function f(x) {
            if (x > 0) {
                return 1;
            } else {
                return -1;
            }
        }",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                // lloc = 3: the `if` statement plus the two `return`
                // statements. The three `{ … }` brace blocks (function
                // body, `if` consequent, `else` alternative) are syntactic
                // groupings, not logical statements, and contribute 0 —
                // matching C/Rust/Java for the equivalent code (#777).
                // Pre-#777 this asserted 6 (every StatementBlock counted).
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    // Cross-language parity (#777): the same if/else function body yields
    // identical lloc across the JS family and the C-family / Rust baselines.
    // Removing `StatementBlock` from the JS-family lloc arms restored this
    // invariant — every brace block now contributes 0 lloc, as it always
    // had elsewhere. Pre-#777 the JS variants reported lloc 6 (three brace
    // blocks over-counted) against C's and Rust's 3.
    #[cfg(all(
        feature = "cpp",
        feature = "javascript",
        feature = "mozjs",
        feature = "rust",
        feature = "typescript",
    ))]
    #[test]
    fn js_family_if_lloc_matches_c_and_rust() {
        #[cfg(any(
            feature = "cpp",
            feature = "javascript",
            feature = "mozjs",
            feature = "rust",
            feature = "typescript",
        ))]
        const JS_SRC: &str = "function f(x) {
            if (x > 0) {
                return 1;
            } else {
                return -1;
            }
        }";
        #[cfg(any(
            feature = "cpp",
            feature = "javascript",
            feature = "mozjs",
            feature = "rust",
            feature = "typescript",
        ))]
        const C_SRC: &str = "int f(int x) {
            if (x > 0) {
                return 1;
            } else {
                return -1;
            }
        }";
        #[cfg(any(
            feature = "cpp",
            feature = "javascript",
            feature = "mozjs",
            feature = "rust",
            feature = "typescript",
        ))]
        const RUST_SRC: &str = "fn f(x: i32) -> i32 {
            if x > 0 {
                return 1;
            } else {
                return -1;
            }
        }";

        // The logical-statement count is grammar-independent: one `if`
        // plus two `return`s, regardless of brace style or language.
        #[cfg(any(
            feature = "cpp",
            feature = "javascript",
            feature = "mozjs",
            feature = "rust",
            feature = "typescript",
        ))]
        const EXPECTED_LLOC: usize = 3;

        check_metrics::<CppParser>(C_SRC, "f.c", |m| {
            assert_eq!(m.loc.lloc() as usize, EXPECTED_LLOC);
        });
        check_metrics::<RustParser>(RUST_SRC, "f.rs", |m| {
            assert_eq!(m.loc.lloc() as usize, EXPECTED_LLOC);
        });
        check_metrics::<MozjsParser>(JS_SRC, "f.js", |m| {
            assert_eq!(m.loc.lloc() as usize, EXPECTED_LLOC);
        });
        check_metrics::<JavascriptParser>(JS_SRC, "f.js", |m| {
            assert_eq!(m.loc.lloc() as usize, EXPECTED_LLOC);
        });
        check_metrics::<TypescriptParser>(JS_SRC, "f.ts", |m| {
            assert_eq!(m.loc.lloc() as usize, EXPECTED_LLOC);
        });
        check_metrics::<TsxParser>(JS_SRC, "f.tsx", |m| {
            assert_eq!(m.loc.lloc() as usize, EXPECTED_LLOC);
        });
    }

    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_for_lloc() {
        check_metrics::<MozjsParser>(
            "function f(n) {
            var s = 0;
            for (var i = 0; i < n; i++) {
                s += i;
            }
            return s;
        }",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_blank() {
        check_metrics::<BashParser>(
            "#!/bin/bash

        f() {

            echo hello

        }",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 1);
                assert_eq!(metric.loc.blank(), 3);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_cloc() {
        check_metrics::<BashParser>(
            "# header comment
        f() {
            # body comment
            echo hello
        }",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_no_zero_blank() {
        // Blank line interleaved with code that carries trailing comments —
        // stresses the `blank = sloc - (ploc ∪ cloc lines)` union math.
        check_metrics::<BashParser>(
            "f() {
  echo a

  echo b # trailing
  echo c # trailing
}",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_comment_before_code_line_reclassified() {
        // Regression for #547: a standalone `#` comment sitting on a line
        // that the grammar *also* anchors a zero-width code leaf to (the
        // empty `word` tree-sitter-bash emits inside a `$(...)` command
        // substitution that contains only a comment) must reclassify that
        // row from comment-only to code-comment. The Bash `Loc` leaf arm
        // previously omitted `check_comment_ends_on_code_line` (unlike
        // Elixir and every other impl), so the row was credited to BOTH
        // `ploc` and the comment-only set and `blank` was undercounted by
        // one.
        //
        // Source rows: 0 `echo a`, 1 blank, 2 `echo "$(`, 3 `  # c`,
        // 4 `)"`. expected: sloc=5 (every physical row),
        // ploc=4 (rows 0/2/3/4 — row 3 carries the phantom code leaf),
        // lloc=3, cloc=1 (row 3, now a code-comment line, not comment-only),
        // blank=1 (row 1). Without the fix `blank` collapses to 0 because
        // row 3 is double-counted. Verified fail-on-revert per
        // docs/development/testing.md.
        check_metrics::<BashParser>("echo a\n\necho \"$(\n  # c\n)\"\n", "foo.sh", |metric| {
            assert_eq!(metric.loc.sloc(), 5);
            assert_eq!(metric.loc.ploc(), 4);
            assert_eq!(metric.loc.lloc(), 3);
            assert_eq!(metric.loc.cloc(), 1);
            assert_eq!(metric.loc.blank(), 1);
            insta::assert_json_snapshot!(
                metric.loc,
                @r#"
            {
              "sloc": 5,
              "ploc": 4,
              "lloc": 3,
              "cloc": 1,
              "blank": 1,
              "dloc": 0,
              "sloc_average": 5.0,
              "ploc_average": 4.0,
              "lloc_average": 3.0,
              "cloc_average": 1.0,
              "blank_average": 1.0,
              "dloc_average": 0.0,
              "sloc_min": 5,
              "sloc_max": 5,
              "cloc_min": 1,
              "cloc_max": 1,
              "ploc_min": 4,
              "ploc_max": 4,
              "lloc_min": 3,
              "lloc_max": 3,
              "blank_min": 1,
              "blank_max": 1,
              "dloc_min": 0,
              "dloc_max": 0
            }
            "#
            );
        });
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_if_lloc() {
        check_metrics::<BashParser>(
            "f() {
            if [ $1 -gt 0 ]; then
                echo positive
            else
                echo negative
            fi
        }",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_for_lloc() {
        check_metrics::<BashParser>(
            "f() {
            for i in 1 2 3; do
                echo $i
            done
        }",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_while_lloc() {
        check_metrics::<BashParser>(
            "f() {
            local n=5
            while [ $n -gt 0 ]; do
                echo $n
                n=$((n - 1))
            done
        }",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                // `f()`, `local n=5`, `while`, `echo $n`, and the
                // `n=$((n - 1))` assignment. That last one read as zero
                // until the LLOC arm learned the `variable_assignment`
                // alias the parser actually emits, so this asserted 4.
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    /// A Bash assignment is a logical line where it stands as a
    /// statement, and no line of its own where it is part of one.
    ///
    /// The parser emits `variable_assignment` under the id the enum
    /// spells `VariableAssignment2`; the unsuffixed `VariableAssignment`
    /// it never emits, so the LLOC arm listing only that scored a bare
    /// `a=1` zero (`docs/development/grammar_dispatch.md` §1). Adding the
    /// alias ungated then double-counted the two positions where the
    /// assignment hangs off a node the same arm already counts — a
    /// `declaration_command` and a `command`'s environment prefix (§5).
    ///
    /// Both halves need a row: a table of standalone assignments alone
    /// passes with the parent gate deleted, and a table of wrapped ones
    /// alone passes with the alias never added.
    #[cfg(feature = "bash")]
    #[test]
    fn bash_assignment_counts_one_logical_line_per_statement() {
        for (source, lloc) in [
            (&b"a=1\nb=2\nc=3\n"[..], 3),
            (&b"local d=4\n"[..], 1),
            (&b"export e=5\n"[..], 1),
            (&b"declare -a g=(1 2)\n"[..], 1),
            (&b"X=1 cmd arg\n"[..], 1),
            (&b"(h=6)\n"[..], 1),
            (&b"for i in 1; do j=7; done\n"[..], 2),
        ] {
            let measured = metrics_verbatim(crate::LANG::Bash, source, MetricsOptions::default())
                .loc
                .lloc();
            assert_eq!(measured, lloc, "{:?}", String::from_utf8_lossy(source));
        }
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_case_lloc() {
        check_metrics::<BashParser>(
            "f() {
            case $1 in
                start) echo starting ;;
                stop)  echo stopping ;;
                *)     echo unknown  ;;
            esac
        }",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_multiple_functions_loc() {
        check_metrics::<BashParser>(
            "f() {
            echo hello
        }
        g() {
            echo world
        }",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_nested_function_loc() {
        check_metrics::<BashParser>(
            "outer() {
            inner() {
                echo inner
            }
            inner
            echo outer
        }",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_heredoc_loc() {
        // expected: six physical rows (`f() {`, `cat <<EOF`, `line1`,
        // `line2`, `EOF`, `}`), all code and none blank — a heredoc body's
        // rows are real source text (#1260, following #778 / #415). This
        // test pinned `ploc 5 / blank 1` until #1260: `heredoc_body` is a
        // childless node spanning both body rows, so the leaf arm credited
        // only `line1` and `line2` reached neither PLOC nor CLOC.
        check_metrics::<BashParser>(
            "f() {
            cat <<EOF
line1
line2
EOF
        }",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_multiline_literals_credit_every_row_to_ploc() {
        // Regression test for #1260. Bash routed no string kind to a
        // PLOC/CLOC bucket, so the interior rows of every multi-row literal
        // reached neither and `blank = sloc - ploc - cloc` claimed them.
        //
        // Each fixture isolates one arm of the new match, so a dropped kind
        // fails here rather than being covered by a sibling
        // (`docs/development/grammar_dispatch.md` section 11): `raw_string`,
        // `ansi_c_string` and `heredoc_body` are childless nodes the old
        // leaf arm credited only one row of, while `string` emits a
        // `string_content` child per row that *has* text and so skipped an
        // empty interior row.

        // expected: 5 rows — `cat <<DOC`, `line one`, `line two`, `DOC`,
        // `echo done` — all code, none blank. lloc 2 for the two commands.
        check_metrics::<BashParser>(
            "cat <<DOC\nline one\nline two\nDOC\necho done",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );

        // expected: 3 rows of a single-quoted `raw_string` — `s='one`,
        // `two`, `three'` — all code, none blank.
        check_metrics::<BashParser>("s='one\ntwo\nthree'", "foo.sh", |metric| {
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });

        // expected: 2 rows of an `ansi_c_string` (`$'…'`) — `s=$'one` and
        // `two'` — both code, neither blank.
        check_metrics::<BashParser>("s=$'one\ntwo'", "foo.sh", |metric| {
            assert_eq!(metric.loc.sloc(), 2);
            assert_eq!(metric.loc.ploc(), 2);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });

        // expected: 3 rows of a double-quoted `string` whose middle row is
        // empty — `s="one`, ``, `three"`. The empty row is inside the
        // literal, so it is code, not blank: every one of the eighteen
        // languages that already route a multi-line literal answers 0 blank
        // for this shape, and Bash now agrees.
        check_metrics::<BashParser>("s=\"one\n\nthree\"", "foo.sh", |metric| {
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });

        // expected: 4 rows of a quoted, tab-stripping heredoc — the
        // `cat <<-'DOC'` opener, one body row, an empty body row, and the
        // `DOC` terminator — all code, none blank. `<<-'DOC'` suppresses
        // interpolation, which is a distinct grammar path from the bare
        // `<<DOC` above.
        check_metrics::<BashParser>("cat <<-'DOC'\n\tline one\n\nDOC", "foo.sh", |metric| {
            assert_eq!(metric.loc.sloc(), 4);
            assert_eq!(metric.loc.ploc(), 4);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });

        // expected: 2 rows for a heredoc with an empty body — `cat <<DOC`
        // and the `DOC` terminator. The body node is zero-width here, so
        // this pins that the new arm adds no phantom row.
        check_metrics::<BashParser>("cat <<DOC\nDOC", "foo.sh", |metric| {
            assert_eq!(metric.loc.sloc(), 2);
            assert_eq!(metric.loc.ploc(), 2);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    /// Analyses `source` byte-for-byte as Bash, for the #1412 fixtures
    /// `check_metrics` cannot carry: that shim trims trailing newlines,
    /// and a heredoc whose terminator is the last row is exactly the
    /// shape it normalises away (`docs/development/testing.md`).
    #[cfg(feature = "bash")]
    fn bash_loc_verbatim(source: &[u8]) -> Stats {
        metrics_verbatim(
            crate::LANG::Bash,
            source,
            crate::MetricsOptions::default().with_only(&[crate::Metric::Loc]),
        )
        .loc
    }

    /// #1412: a heredoc body that is empty at the top, or empty
    /// throughout, read as blank. `heredoc_body`'s span begins at the
    /// first body row that *has* text and collapses to zero width when
    /// there is none, so the leading empty rows sat inside no node at
    /// all and `blank = sloc - ploc - cloc` claimed them.
    ///
    /// #1260 routed the body, which fixed only the interior of a body
    /// that has text — the shape all of its fixtures had. The arm now
    /// routes the `heredoc_redirect` wrapper, the node present for every
    /// spelling (`docs/development/grammar_dispatch.md` section 6), which
    /// is what #1396 did for PHP.
    #[cfg(feature = "bash")]
    #[test]
    fn bash_heredoc_bodies_that_open_or_stay_empty_are_not_blank() {
        // `(source, rows the file has, blank reported before #1412)`.
        // The last column is what makes each row a regression test
        // rather than a restatement of the fixed behaviour.
        //
        // `sloc` is the second axis the fixtures are anchored on
        // (`docs/development/testing.md`): trimming the heredoc out of any
        // of them leaves a bare `cat` — or, in the last row, a bare
        // function — which fails the `sloc` assertion before the `blank`
        // one can go vacuous.
        const FIXTURES: &[(&[u8], u64, u64)] = &[
            // The issue's four reproductions. The fourth is the control:
            // it is the shape #1260's own fixtures had and was already
            // correct, so a "fix" that simply stopped counting body rows
            // moves it off `ploc == rows`.
            (b"cat <<EOT\n\nEOT\n", 3, 1),
            (b"cat <<EOT\n\n\nEOT\n", 4, 2),
            (b"cat <<EOT\n\na\nEOT\n", 4, 1),
            (b"cat <<EOT\na\n\nEOT\n", 4, 0),
            // The spellings and positions those four do not reach, each
            // a different grammar path to the same wrapper: a body empty
            // *and* terminated at EOF (`heredoc_end` is the last byte,
            // which `check_metrics` cannot express), the tab-stripping
            // `<<-` opener, the quoted `<<'EOT'` opener that suppresses
            // interpolation, and a heredoc nested in a function body.
            (b"cat <<EOT\n\nEOT", 3, 1),
            (b"cat <<-EOT\n\n\tx\n\tEOT\n", 4, 1),
            (b"cat <<'EOT'\n\nx\nEOT\n", 4, 1),
            (b"f() {\n  cat <<EOT\n\n  x\nEOT\n}\n", 6, 1),
        ];

        for &(source, rows, blank_before) in FIXTURES {
            let text = String::from_utf8_lossy(source);
            let loc = bash_loc_verbatim(source);
            assert_eq!(loc.sloc(), rows, "sloc for {text:?}");
            assert_eq!(loc.ploc(), rows, "ploc for {text:?}");
            assert_eq!(loc.cloc(), 0, "cloc for {text:?}");
            assert_eq!(
                loc.blank(),
                0,
                "blank for {text:?}, which reported {blank_before} before #1412"
            );
        }
    }

    /// The wrapper's span must not reach past the heredoc: rows after
    /// the terminator are the caller's own, blank ones included. Routing
    /// a *container* rather than the body is exactly the change that
    /// could over-credit, so this is the upper bound for #1412 the way
    /// `a_multiline_literal_credits_no_row_past_its_own_span` is for
    /// #1260.
    #[cfg(feature = "bash")]
    #[test]
    fn bash_heredoc_wrapper_credits_no_row_past_its_terminator() {
        // rows: 0 `cat <<EOT`, 1 (empty body), 2 `EOT`, 3 (blank),
        // 4 `# note`, 5 `echo after`. The blank row and the comment row
        // are outside the literal and must stay that way.
        let loc = bash_loc_verbatim(b"cat <<EOT\n\nEOT\n\n# note\necho after\n");
        assert_eq!(loc.sloc(), 6);
        assert_eq!(loc.ploc(), 4);
        assert_eq!(loc.cloc(), 1);
        assert_eq!(loc.blank(), 1);
    }

    /// A `\`-continuation row inside a heredoc's command prefix is code
    /// (#1445).
    ///
    /// A row holding only `\` carries no leaf. The heredoc arm's
    /// whole-interior range happens to cover this one, so the pair below
    /// passes with or without `credit_bare_continuation_rows`; the
    /// heredoc-free `echo a | \` fixtures are what pin that helper. This
    /// test pins the row against a future narrowing of the heredoc range
    /// (#1443 tried one; `bash_heredoc_body_rows_after_an_operator_are_the_literal`
    /// says why it was withdrawn).
    #[cfg(feature = "bash")]
    #[test]
    fn bash_heredoc_continuation_row_is_code() {
        // rows: 0 `cat <<EOT | \`, 1 `\`, 2 `  grep x`, 3 `body`, 4 `EOT`.
        // Valid Bash — `bash -n` accepts it — and every row is code.
        let continuation = bash_loc_verbatim(b"cat <<EOT | \\\n\\\n  grep x\nbody\nEOT\n");
        assert_eq!(continuation.sloc(), 5);
        assert_eq!(
            continuation.ploc(),
            5,
            "the `\\`-only continuation row is part of the command"
        );
        assert_eq!(continuation.cloc(), 0);
        assert_eq!(continuation.blank(), 0);

        // The same command with content on the continuation row, which
        // the catch-all credits through its own leaves. Unaffected by the
        // range either way, and here so the pair brackets the shape.
        let with_content = bash_loc_verbatim(b"cat <<EOT | \\\n  grep x\nbody\nEOT\n");
        assert_eq!(
            (
                with_content.sloc(),
                with_content.ploc(),
                with_content.blank()
            ),
            (4, 4, 0)
        );
    }

    /// A heredoc whose command line ends in an operator keeps every body
    /// row as part of the literal.
    ///
    /// tree-sitter-bash parses the first body rows after a trailing `|`,
    /// `&&` or `||` as the operator's right-hand command, while bash
    /// starts the body on the row after the `<<` and reads the command
    /// after the terminator. #1443's narrowed range, briefly restored
    /// under #1445, started the credit after the last non-body child and
    /// so lost one literal row per fixture: a blank body row read as
    /// `blank`, a `#` body row as comment-only. Each fixture is valid
    /// Bash (`bash -n` accepts it, and the `# hash line` one prints that
    /// row), and the expected rows are `main`'s before #1445: every row
    /// is code. The `cloc 1` of the two `#` rows is not: bash prints them
    /// as data, and the comment is the upstream misparse's own `comment`
    /// node (see the `HeredocRedirect` arm), pinned so a grammar fix is
    /// seen rather than endorsed.
    #[cfg(feature = "bash")]
    #[test]
    fn bash_heredoc_body_rows_after_an_operator_are_the_literal() {
        let cases: [(&[u8], LocRows); 4] = [
            (b"cat <<EOT |\n\nbody\nEOT\ngrep x\n", (5, 5, 0, 0)),
            // FIXME(#1806): bash reads (5, 5, 0, 0); the `cloc 1` is the
            // grammar's `comment` node over a heredoc body row.
            (b"cat <<EOT |\n# hash line\nbody\nEOT\ngrep hash\n", (5, 5, 1, 0)),
            (b"cat <<EOT &&\n\nbody\nEOT\necho hi\n", (5, 5, 0, 0)),
            // FIXME(#1806): as above, bash reads (8, 8, 0, 0).
            (
                b"f() {\n  cat <<EOF &&\n\n  # literal, not a comment\n  text\nEOF\n  echo done\n}\n",
                (8, 8, 1, 0),
            ),
        ];
        for (source, want) in cases {
            assert_eq!(
                loc_rows(&bash_loc_verbatim(source)),
                want,
                "{}",
                String::from_utf8_lossy(source)
            );
        }
    }

    /// `(sloc, ploc, cloc, blank)`, the tuple the #1445 tables compare.
    #[cfg(any(
        feature = "bash",
        feature = "c",
        feature = "cpp",
        feature = "elixir",
        feature = "irules",
        feature = "mozcpp",
        feature = "objc",
        feature = "python",
        feature = "ruby",
        feature = "tcl"
    ))]
    type LocRows = (u64, u64, u64, u64);

    #[cfg(any(
        feature = "bash",
        feature = "c",
        feature = "cpp",
        feature = "elixir",
        feature = "irules",
        feature = "mozcpp",
        feature = "objc",
        feature = "python",
        feature = "ruby",
        feature = "tcl"
    ))]
    fn loc_rows(loc: &Stats) -> LocRows {
        (loc.sloc(), loc.ploc(), loc.cloc(), loc.blank())
    }

    /// Asserts each `(source, file rows, blank before the bare-row credit)`
    /// fixture's file-level `loc_rows` under `lang`, byte-for-byte:
    /// `check_metrics` would normalise away the CRLF and the missing final
    /// newline that some fixtures are about (`docs/development/testing.md`).
    /// The credit reached Bash, Tcl and iRules in #1445, the C family,
    /// Ruby and Elixir in #1801, and Python in #1819.
    #[cfg(any(
        feature = "bash",
        feature = "c",
        feature = "cpp",
        feature = "elixir",
        feature = "irules",
        feature = "mozcpp",
        feature = "objc",
        feature = "python",
        feature = "ruby",
        feature = "tcl"
    ))]
    #[track_caller]
    fn assert_continuation_fixtures(lang: crate::LANG, fixtures: &[(&[u8], LocRows, u64)]) {
        let mismatches: Vec<String> = fixtures
            .iter()
            .filter_map(|&(source, expected, blank_before)| {
                let loc = metrics_verbatim(
                    lang,
                    source,
                    MetricsOptions::default().with_only(&[crate::Metric::Loc]),
                )
                .loc;
                let measured = loc_rows(&loc);
                (measured != expected).then(|| {
                    format!(
                        "{:?}: measured {measured:?}, expected {expected:?} \
                         (blank {blank_before} before the fix)",
                        String::from_utf8_lossy(source)
                    )
                })
            })
            .collect();
        assert!(
            mismatches.is_empty(),
            "{lang:?}, {} of {} fixtures:\n{}",
            mismatches.len(),
            fixtures.len(),
            mismatches.join("\n")
        );
    }

    /// Asserts `(unit, nested space)` `loc_rows` for a source holding one
    /// function-like space, so a bare row is shown credited to the space
    /// that contains it and not only to the file (#1445): `Loc::compute`
    /// writes into the current space's `Stats`, and the unit sees nested
    /// rows only through `Stats::merge`.
    #[cfg(any(
        feature = "bash",
        feature = "c",
        feature = "elixir",
        feature = "irules",
        feature = "python",
        feature = "ruby",
        feature = "tcl"
    ))]
    #[track_caller]
    fn assert_nested_continuation(lang: crate::LANG, source: &[u8], expected: LocRows) {
        let space = space_verbatim(
            lang,
            source,
            MetricsOptions::default().with_only(&[crate::Metric::Loc]),
        );
        let text = String::from_utf8_lossy(source);
        assert_eq!(space.spaces.len(), 1, "{lang:?} {text:?}: one nested space");
        assert_eq!(
            loc_rows(&space.metrics.loc),
            expected,
            "{lang:?} {text:?}: unit"
        );
        assert_eq!(
            loc_rows(&space.spaces[0].metrics.loc),
            expected,
            "{lang:?} {text:?}: the nested space spans every row too"
        );
    }

    /// #1445: a `\`-continuation row holding only the backslash is the
    /// code it continues. The lexer splices `\` + newline away, so the row
    /// surfaces no node, and nothing credited it before. One that continues
    /// nothing starts a logical line and is what that line becomes: code,
    /// a comment, or blank.
    ///
    /// Every fixture is valid Bash (`bash -n`, and run) except the CRLF
    /// one: bash rejects a CRLF script outright, but the grammar splices
    /// `\` + CRLF the same way (`/\\\r?\n/` in its extras), and the row
    /// holds text either way.
    #[cfg(feature = "bash")]
    #[test]
    fn bash_bare_continuation_rows_are_the_line_they_join() {
        assert_continuation_fixtures(
            crate::LANG::Bash,
            &[
                // The issue's reproduction, and the bare row indented by
                // spaces and by a tab: the row is still only the `\`.
                (b"echo a | \\\n\\\n  grep b\n", (3, 3, 0, 0), 1),
                (b"echo a | \\\n  \\\n  grep b\n", (3, 3, 0, 0), 1),
                (b"echo a | \\\n\t\\\n  grep b\n", (3, 3, 0, 0), 1),
                // A form feed is no blank to bash but a word character,
                // which the `\` continues (`echo` prints `a`, `\fecho` and
                // `b`): the row is code all the same.
                (b"echo a \\\n\x0c\\\necho b\n", (3, 3, 0, 0), 1),
                // Before the root's first token, which is where its span
                // begins, so only the root's leading padding holds it.
                (b"\\\necho a\n", (2, 2, 0, 0), 1),
                (b"echo a | \\\r\n\\\r\n  grep b\r\n", (3, 3, 0, 0), 1),
                // At EOF with no newline the grammar emits a node for the
                // `\`, so this one was already code. Tcl's twin is the EOF
                // row that only the root's trailing padding reaches.
                (b"echo a | \\\n\\", (2, 2, 0, 0), 0),
                // Between two function definitions, which the grammar
                // emits as adjacent siblings with no token between: the
                // row is in the root's own padding, outside both spaces.
                (b"f() { :; }\n\\\ng() { :; }\n", (3, 3, 0, 0), 1),
                // The bare row continuing an `else` clause's or a `case`
                // item's last command, before a blank row: the clause runs
                // on past its last child to the `\n` that ends it.
                (
                    b"if true; then\n  :\nelse\n  echo a \\\n\\\n\nfi\n",
                    (7, 6, 0, 1),
                    2,
                ),
                (
                    b"case x in\n  x)\n    echo a \\\n\\\n\nesac\n",
                    (6, 5, 0, 1),
                    2,
                ),
                // Controls. A blank row between continuations stays blank:
                // only a row spelled `\` is credited.
                (b"echo a \\\n\n\\\necho b\n", (4, 3, 0, 1), 2),
                // Bash never continues a comment (`echo b` runs), so the
                // bare row after one is code, not comment.
                (b"# c \\\n\\\necho b\n", (3, 2, 1, 0), 1),
                // A bare row that continues nothing joins the row after it,
                // and bash reads that logical line as the row it joins: a
                // comment (also after indentation, or after a run of bare
                // rows), or an empty line, at EOF too. Each runs only its
                // `echo`.
                (b"\\\n# note\necho done\n", (3, 1, 2, 0), 1),
                (b"\\\n  # note\necho done\n", (3, 1, 2, 0), 1),
                (b"\\\n\\\n# note\necho done\n", (4, 1, 3, 0), 2),
                (b"\\\n\necho done\n", (3, 1, 0, 2), 2),
                (b"echo a\n\\\n", (2, 1, 0, 1), 1),
                // After a comment's `\`, which is comment text, the bare row
                // starts a line of its own and joins the empty row.
                (b"# c \\\n\\\n\necho b\n", (4, 1, 1, 2), 2),
                // Two bare rows in the root's gaps three rows apart: the
                // first joins a comment, the second a function, so the
                // second does not inherit the first's class.
                (b"\\\n# note\nf() { :; }\n\\\ng() { :; }\n", (5, 3, 2, 0), 2),
                // The same joins with CRLF, which only Bash's grammar
                // splices (`/\\\r?\n/`); Tcl's lexes the row as a word.
                (b"\\\r\n# note\r\necho done\r\n", (3, 1, 2, 0), 1),
                (b"\\\r\n\r\necho done\r\n", (3, 1, 0, 2), 2),
                // Inside a `raw_string`, a leaf with no gaps, so the bare-row
                // scan never sees the row: the literal's own interior
                // credit makes it code. A control for that arm, not for
                // the scan.
                (b"echo 'a\n\\\nb'\n", (3, 3, 0, 0), 0),
            ],
        );
    }

    /// #1445's rows inside a function are the function's own, not only
    /// the file's.
    #[cfg(feature = "bash")]
    #[test]
    fn bash_bare_continuation_row_in_a_function_is_its_code() {
        assert_nested_continuation(
            crate::LANG::Bash,
            b"f() {\n  echo a | \\\n\\\n    grep b\n}\n",
            (5, 5, 0, 0),
        );
        // Indented as a function body's rows usually are.
        assert_nested_continuation(
            crate::LANG::Bash,
            b"f() {\n  echo a | \\\n  \\\n    grep b\n}\n",
            (5, 5, 0, 0),
        );
    }

    /// A bare row between two function definitions is in the root's own
    /// padding, so the file counts it and neither function does: each
    /// space keeps its one row.
    #[cfg(feature = "bash")]
    #[test]
    fn bash_bare_continuation_row_between_functions_is_neither_s() {
        let source = b"f() { :; }\n\\\ng() { :; }\n";
        let space = space_verbatim(
            crate::LANG::Bash,
            source,
            MetricsOptions::default().with_only(&[crate::Metric::Loc]),
        );
        assert_eq!(loc_rows(&space.metrics.loc), (3, 3, 0, 0), "the file");
        assert_eq!(space.spaces.len(), 2, "one space per function");
        for function in &space.spaces {
            assert_eq!(
                loc_rows(&function.metrics.loc),
                (1, 1, 0, 0),
                "{:?} holds only its own row",
                function.name
            );
        }
    }

    /// #1445 for Tcl, whose comments continue: `tclsh` reads `# c \` + `\`
    /// as one comment, but the grammar's `comment` token (`#[^\n]*`) stops
    /// at the row's end, so a bare row continuing one is comment that no
    /// comment node covers. It goes to CLOC, and a run of bare rows
    /// continues whatever its first one did.
    ///
    /// Each comment fixture ends the comment with a blank row before the
    /// code that follows, because the grammar does not honour the
    /// continuation past a row with text: `# c \` + `puts x` runs nothing
    /// in `tclsh` and parses as a command here, a separate gap no bare-row
    /// credit can fix. Every fixture was run through `tclsh`.
    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_bare_continuation_rows_are_code_or_comment() {
        assert_continuation_fixtures(
            crate::LANG::Tcl,
            &[
                (b"puts [list a \\\n\\\n  b]\n", (3, 3, 0, 0), 1),
                // An indented bare row is still bare (`tclsh` prints `a b`).
                (b"puts [list a \\\n   \\\n  b]\n", (3, 3, 0, 0), 1),
                // A vertical tab or form feed is space to `tclsh` too: it
                // may indent the bare row (`a b`), a row holding only one
                // is empty (`a`, `b`), and one may indent a comment.
                (b"puts [list a \\\n\x0c\\\n  b]\n", (3, 3, 0, 0), 1),
                (b"puts a\n\\\n\x0b\nputs b\n", (4, 2, 0, 2), 2),
                (b"\\\n\x0c# note\nputs done\n", (3, 1, 2, 0), 1),
                (b"\\\nputs a\n", (2, 2, 0, 0), 1),
                // A bare row that continues nothing is the line it joins: a
                // comment, which may itself continue, or an empty line.
                (b"\\\n# note\nputs done\n", (3, 1, 2, 0), 1),
                (b"\\\n\nputs done\n", (3, 1, 0, 2), 2),
                (b"\\\n  # c \\\n\\\n\nputs x\n", (5, 1, 3, 1), 3),
                // FIXME(#1808): `tclsh` reads (3, 1, 2, 0) — the bare row
                // and `# c` are one comment line — but the grammar joins
                // the bare row to `puts a` before it, so `#` and `c` are
                // two words of that command and the row reads as code.
                (b"puts a\n\\\n# c\n", (3, 3, 0, 0), 1),
                // With CRLF the grammar lexes the bare row's `\` + `\r` as
                // an escaped character, a word of the surrounding command,
                // so the row was already code; see the FIXME below for the
                // comment position, where that word is the defect.
                (b"puts [list a \\\r\n\\\r\n  b]\r\n", (3, 3, 0, 0), 0),
                // At EOF with no newline, which only the root's trailing
                // padding reaches. `tclsh` runs it as a command named `\`.
                (b"puts a\n\\", (2, 2, 0, 0), 1),
                // rows: 0 comment, 1 its continuation, 2 blank, 3 code.
                (b"# c \\\n\\\n\nputs x\n", (4, 1, 2, 1), 2),
                (b"# c \\\n\\\n\\\n\nputs x\n", (5, 1, 3, 1), 3),
                // FIXME(#1802): `tclsh` reads (4, 1, 2, 1), as for the LF
                // twin above. With CRLF the grammar lexes the bare row's
                // `\` + `\r` as an escaped character and emits a `command`,
                // so the row is a node, not padding, and reads as code.
                (b"# c \\\r\n\\\r\n\r\nputs x\r\n", (4, 2, 1, 1), 1),
                // A CRLF comment row before an LF bare row: the comment
                // token takes the `\r`, and the lookup steps over it to
                // the `\`. Only the raw library path keeps the CR.
                (b"# c \\\r\n\\\n\nputs x\n", (4, 1, 2, 1), 2),
                // A comment after code on its row continues too.
                (b"puts x ;# c \\\n\\\n\nputs y\n", (4, 2, 2, 1), 2),
                // The comment sits in a command substitution inside a
                // quoted word, which already made its rows code: the bare
                // row is a comment on a code row, and row 4 stays blank.
                (b"puts \"[# c \\\n\\\n\n]\"\n\nputs x\n", (6, 5, 2, 1), 1),
                // Controls. An even run is escaped backslashes: the comment
                // ends on its row, and the bare row continues `puts x`.
                (b"# c \\\\\n\\\nputs x\n", (3, 2, 1, 0), 1),
                // A braced literal credits no blank row of its own, but its
                // bare row is text.
                (b"set x {a\n\n\\\nb}\n", (4, 3, 0, 1), 2),
                // A quoted word already credits every row it spans.
                (b"puts \"a\n\\\nb\"\n", (3, 3, 0, 0), 0),
            ],
        );
    }

    /// #1445's rows inside a `proc` are the procedure's own: a bare code
    /// row, and a bare row continuing a comment in the body.
    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_bare_continuation_rows_in_a_proc_are_its_own() {
        assert_nested_continuation(
            crate::LANG::Tcl,
            b"proc p {} {\n  puts [list a \\\n\\\n    b]\n}\n",
            (5, 5, 0, 0),
        );
        // rows: 0 header, 1 comment, 2 its continuation, 3 blank, 4 code,
        // 5 `}`. The comment sits inside the body's braced word, so the
        // lookup that classifies the bare row runs below the root.
        assert_nested_continuation(
            crate::LANG::Tcl,
            b"proc p {} {\n  # c \\\n\\\n\n  puts x\n}\n",
            (6, 3, 2, 1),
        );
    }

    /// #1445 for iRules, which forked Tcl's grammar and shares both its
    /// extras and its `#[^\n]*` comment token. No iRules interpreter was
    /// available to run these; the Tcl twins above were run through
    /// `tclsh`.
    #[cfg(feature = "irules")]
    #[test]
    fn irules_bare_continuation_rows_are_code_or_comment() {
        assert_continuation_fixtures(
            crate::LANG::Irules,
            &[
                (b"set a [list a \\\n\\\n  b]\n", (3, 3, 0, 0), 1),
                // Space to the shared lexer, as in Tcl.
                (b"set a [list a \\\n\x0c\\\n  b]\n", (3, 3, 0, 0), 1),
                (b"set a 1\n\\\n\x0b\nset b 2\n", (4, 2, 0, 2), 2),
                // The line a bare row that continues nothing joins, as in Tcl.
                (b"\\\n# note\nset a 1\n", (3, 1, 2, 0), 1),
                (b"\\\n\nset a 1\n", (3, 1, 0, 2), 2),
                // A word of the command, as in Tcl's CRLF fixture.
                (b"set a [list a \\\r\n\\\r\n  b]\r\n", (3, 3, 0, 0), 0),
                (b"# c \\\n\\\n\nset a 1\n", (4, 1, 2, 1), 2),
                // A CRLF comment row before an LF bare row, as in Tcl.
                (b"# c \\\r\n\\\n\nset a 1\n", (4, 1, 2, 1), 2),
                // FIXME(#1802): the same CRLF word as Tcl's twin.
                (b"# c \\\r\n\\\r\n\r\nset a 1\r\n", (4, 2, 1, 1), 1),
                (b"# c \\\\\n\\\nset a 1\n", (3, 2, 1, 0), 1),
            ],
        );
    }

    /// #1445's rows inside an event handler are the handler's own.
    #[cfg(feature = "irules")]
    #[test]
    fn irules_bare_continuation_rows_in_a_handler_are_its_own() {
        assert_nested_continuation(
            crate::LANG::Irules,
            b"when HTTP_REQUEST {\n  log local0. [list a \\\n\\\n  b]\n}\n",
            (5, 5, 0, 0),
        );
        assert_nested_continuation(
            crate::LANG::Irules,
            b"when HTTP_REQUEST {\n  # c \\\n\\\n\n  log local0. x\n}\n",
            (6, 3, 2, 1),
        );
        // A bare row that continues nothing joins the handler's comment.
        assert_nested_continuation(
            crate::LANG::Irules,
            b"when HTTP_REQUEST {\n\\\n  # note\n  log local0. x\n}\n",
            (5, 3, 2, 0),
        );
        // The comment inside a quoted word's command substitution, as in
        // Tcl's twin: the bare row is a comment on a code row, so row 5
        // stays blank.
        assert_nested_continuation(
            crate::LANG::Irules,
            b"when HTTP_REQUEST {\n  log local0. \"[# c \\\n\\\n\n]\"\n\n  log local0. x\n}\n",
            (8, 7, 2, 1),
        );
    }

    /// #1801's fixtures for the four C-family grammars, each of which lists
    /// `\s|\\\r?\n` among its extras, so a bare `\` row in padding has no
    /// node, as in Bash. Every fixture passes `gcc -x c`, `g++ -x c++` and
    /// `clang -x objective-c` with `-fsyntax-only`, except the one marked
    /// as a stray `\` the compilers reject and the grammar recovers.
    ///
    /// expected: translation phase 2 splices each `\` + newline before
    /// anything else is read, so a bare row in padding is its logical line:
    /// the code it continues, or what a line with no code yet becomes. The
    /// third element is `blank` before #1801, when the bare row read blank
    /// and nothing else differed: each non-control row's earlier tuple is
    /// the expected one with that row moved back to `blank`, out of
    /// `ploc`, or out of `cloc` for a row that joins a comment.
    ///
    /// No fixture can tell `continued: true` from `false` here: the `//`
    /// token takes a trailing `\` with the row it continues, and `/* … */`
    /// spans its own rows, so a bare row never sits in padding after a
    /// comment's `\`. The flag records phase 2 for a grammar that stops
    /// doing so.
    #[cfg(any(feature = "c", feature = "cpp", feature = "mozcpp", feature = "objc"))]
    const C_FAMILY_BARE_CONTINUATION_ROWS: &[(&[u8], LocRows, u64)] = &[
        (b"int x = 1 + \\\n\\\n2;\n", (3, 3, 0, 0), 1),
        (b"int x = 1 + \\\r\n\\\r\n2;\r\n", (3, 3, 0, 0), 1),
        // A bare row that continues nothing joins the comment after it,
        // which is the whole logical line once spliced.
        (b"\\\n// note\nint z = 1;\n", (3, 1, 2, 0), 1),
        // A block comment can leave code on the row it opens, and then the
        // spliced line is code; one running past that row leaves it
        // comment-only.
        (b"\\\n/* c */ int z = 1;\n", (2, 2, 1, 0), 1),
        (b"\\\n/* a\nb */ int z = 1;\n", (3, 1, 3, 0), 1),
        // A second comment, or a `\` that carries the line on to an empty
        // row, leaves it comment-only; code after them does not.
        (b"\\\n/* a */ /* b */\nint z;\n", (3, 1, 2, 0), 1),
        (b"\\\n/* a */ // b\nint z = 1;\n", (3, 1, 2, 0), 1),
        (b"\\\n/* a */ \\\n\nint z = 1;\n", (4, 1, 2, 1), 2),
        (b"\\\n/* a */ /* b */ int z;\n", (2, 2, 1, 0), 1),
        (b"\\\r\n/* c */\r\nint z = 1;\r\n", (3, 1, 2, 0), 1),
        // A vertical tab or form feed is padding to `\s` as a space is: it
        // may indent the bare row, and a row holding only one is empty.
        (b"int x = 1 + \\\n\x0c\\\n2;\n", (3, 3, 0, 0), 1),
        (b"\\\n\x0c\nint z = 1;\n", (3, 1, 0, 2), 2),
        (b"\\\n\x0b\nint z = 1;\n", (3, 1, 0, 2), 2),
        (b"\\\n/* c */\x0c\nint z = 1;\n", (3, 1, 2, 0), 1),
        // The bare row is padding in `preproc_def` *before* `preproc_arg`,
        // which starts on the last row, so the `PreprocArg` interior
        // credit (#1423) never reached it.
        (b"#define X \\\n\\\n1\n", (3, 3, 0, 0), 1),
        (b"#define X \\\n\\\n1\nint z = X;\n", (4, 4, 0, 0), 1),
        (b"#define F(a) \\\n\\\n  (a)\n", (3, 3, 0, 0), 1),
        // A block comment ends the first `preproc_arg`, and the grammar
        // recovers with an `ERROR` holding it, the comment and `+`: the
        // bare row is padding in that `ERROR`.
        (b"#define X a /* c */ \\\n\\\n  + b\n", (3, 3, 1, 0), 1),
        // The `\` follows a closed comment and continues that row into
        // `int z = 1;`; the `\` is no token, so the comment row stays
        // comment-only.
        (b"/* c */ \\\n\\\nint z = 1;\n", (3, 2, 1, 0), 1),
        // An even run after a comment: phase 2 removes the last `\` and
        // leaves a stray `\`, which `gcc` rejects ("stray '\\' in
        // program"; the table's one invalid fixture) and the grammar
        // recovers as an `ERROR` token. To the index it is code on a
        // line that otherwise holds only the comment, so the bare row
        // it continues is code, not a comment: `(4, 2, 2, 1)` if the
        // stray read as nothing. A `\\` followed by a space before the
        // newline splices nothing, and the bare row after it joins the
        // empty row and is blank.
        (b"/* c */ \\\\\n\\\n\nint z;\n", (4, 3, 1, 1), 2),
        (b"int a; \\\\ \n\\\n\nint z;\n", (4, 2, 0, 2), 2),
        // A row of comments alone before its `\` starts a line with no
        // code, which the rows after it decide: `gcc -E -C -P` keeps
        // `/* c */ // d` as one comment line, and an empty row adds nothing
        // to `/* c */`.
        (b"int a;\n/* c */ \\\n\\\n// d\nint b;\n", (5, 2, 3, 0), 1),
        (b"/* c */ \\\n\\\n\nint z;\n", (4, 1, 2, 1), 2),
        // Still a row of comments alone when indented: read past the
        // comment to the code that ended a row earlier.
        (b"int a;\n  /* c */ \\\n\\\n\nint b;\n", (5, 2, 2, 1), 2),
        // #1818: a chain of comment-only rows, each continued by its `\`,
        // is one logical line with no code yet, and the bare row that
        // continues the chain is a comment where the row it joins is
        // empty. The row before the bare one continuing an earlier row
        // (the first two) and a row of four comments (the third) read
        // `(5, 2, 2, 1)`, `(5, 2, 2, 1)` and `(4, 2, 1, 1)` before: the
        // lookup refused a continued row, and ran out of its three-child
        // window on the wide one. `gcc -E -C -P` keeps each chain as one
        // comment line before `int z;`. The third element is `blank`
        // before #1801, as for every row of this table, not before
        // #1818: with no bare-row credit at all the bare rows read blank.
        (b"/* a */ \\\n/* b */ \\\n\\\n\nint z;\n", (5, 1, 3, 1), 2),
        (b"\\\n/* c */ \\\n\\\n\nint z;\n", (5, 1, 3, 1), 3),
        (
            b"/* a */ /* b */ /* c */ /* d */ \\\n\\\n\nint z;\n",
            (4, 1, 2, 1),
            2,
        ),
        // Longer chains and a wider row, past any window.
        (
            b"/* a */ \\\n/* b */ \\\n/* c */ \\\n/* d */ \\\n\\\n\nint z;\n",
            (7, 1, 5, 1),
            2,
        ),
        (
            b"/* a */ /* b */ /* c */ /* d */ /* e */ /* f */ \\\n\\\n\nint z;\n",
            (4, 1, 2, 1),
            2,
        ),
        // Indented, where the comment's own span cannot establish the
        // row start.
        (
            b"  /* a */ /* b */ /* c */ \\\n  \\\n\nint z;\n",
            (4, 1, 2, 1),
            2,
        ),
        // The chain joined by code is code; code before the chain on the
        // same logical line is too.
        (b"/* a */ \\\n/* b */ \\\n\\\nint z;\n", (4, 2, 2, 0), 1),
        (
            b"int a = 1; \\\n/* b */ \\\n\\\n\nint z;\n",
            (5, 3, 1, 1),
            2,
        ),
        // A bare row between two comment rows of one chain.
        (
            b"/* a */ \\\n\\\n/* b */ \\\n\\\n\nint z;\n",
            (6, 1, 4, 1),
            3,
        ),
        // CRLF spelling of the first case.
        (
            b"/* a */ \\\r\n/* b */ \\\r\n\\\r\n\r\nint z;\r\n",
            (5, 1, 3, 1),
            2,
        ),
        // A block comment whose own newline is not spliced ends the
        // chain: the bare row after it joins the comment's last physical
        // row only, which is comment-only; code before that newline on
        // the line is forgotten.
        (b"int a; /* x\ny */ \\\n\\\n\nint z;\n", (5, 2, 3, 1), 2),
        (b"/* x\ny */ \\\n\\\nint z;\n", (4, 2, 2, 0), 1),
        // A row that itself continues the directive is code to the bare
        // row after it, comment or not.
        (
            b"#define FOO \\\n  /* c */ \\\n  \\\n  1\n",
            (4, 3, 1, 0),
            1,
        ),
        // The `1` it joins makes that bare row code either way; joining an
        // empty row, only the row it continues can make this one code.
        (
            b"int x = 1 + \\\n  /* c */ \\\n\\\n\n  2;\n",
            (5, 3, 1, 1),
            2,
        ),
        // Controls: the bare row is inside a node, and an arm older than
        // #1801 credits it. The first `//` comment spans all three rows.
        (b"// c \\\n\\\nint y = 2;\nint z = 3;\n", (4, 1, 3, 0), 0),
        (b"/* a\n\\\nb */\nint z = 1;\n", (4, 1, 3, 0), 0),
        (b"#define X a \\\n\\\n  b\n", (3, 3, 0, 0), 0),
        (b"const char *s = \"ab\\\n\\\ncd\";\n", (3, 3, 0, 0), 0),
        // `gcc -E` defines `X` as empty: the comment runs through both
        // continued rows, `int z = 1;` included, and its node spans them.
        (b"#define X // c \\\n\\\nint z = 1;\n", (3, 1, 3, 0), 0),
        // #1816: the `char_literal` arm credits its rows as the string
        // arm does; the `escape_sequence` spanning the bare row starts on
        // the row above it, so the leaf credit alone read `(3, 2, 0, 1)`.
        (b"char c = '\\\n\\\na';\n", (3, 3, 0, 0), 1),
        (b"char c = '\\\r\n\\\r\na';\r\n", (3, 3, 0, 0), 1),
        // Two bare rows, and a blank row after the literal that must stay
        // blank: `blank()` subtracts PLOC and comment-only rows, saturating
        // at zero, so a tuple with no blank row cannot show a row credited
        // twice.
        (b"char c = '\\\n\\\n\\\na';\n", (4, 4, 0, 0), 2),
        (b"char c = '\\\n\\\na';\n\n", (4, 3, 0, 1), 2),
        (b"char c = '\\\n\\\na';\n\nint z;\n", (5, 4, 0, 1), 2),
        // Controls: a one-row char literal, and a `\n` escape inside one,
        // which spans no row.
        (b"char c = 'a';\n", (1, 1, 0, 0), 0),
        (b"char c = '\\n';\nint z;\n", (2, 2, 0, 0), 0),
    ];

    #[cfg(feature = "c")]
    #[test]
    fn c_bare_continuation_rows_are_the_line_they_join() {
        assert_continuation_fixtures(crate::LANG::C, C_FAMILY_BARE_CONTINUATION_ROWS);
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_bare_continuation_rows_are_the_line_they_join() {
        assert_continuation_fixtures(crate::LANG::Cpp, C_FAMILY_BARE_CONTINUATION_ROWS);
    }

    /// Mozcpp owns no file extension, so no integration snapshot reaches
    /// it and this is its only coverage of the credit.
    #[cfg(feature = "mozcpp")]
    #[test]
    fn mozcpp_bare_continuation_rows_are_the_line_they_join() {
        assert_continuation_fixtures(crate::LANG::Mozcpp, C_FAMILY_BARE_CONTINUATION_ROWS);
    }

    #[cfg(feature = "objc")]
    #[test]
    fn objc_bare_continuation_rows_are_the_line_they_join() {
        assert_continuation_fixtures(crate::LANG::Objc, C_FAMILY_BARE_CONTINUATION_ROWS);
    }

    /// #1801's bare row inside a C function is the function's own code.
    ///
    /// expected: every row is code; before #1801 the unit and the function
    /// both read `(6, 5, 0, 1)`.
    #[cfg(feature = "c")]
    #[test]
    fn c_bare_continuation_row_in_a_function_is_its_code() {
        assert_nested_continuation(
            crate::LANG::C,
            b"int f() {\n  int x = 1 + \\\n\\\n  2;\n  return x;\n}\n",
            (6, 6, 0, 0),
        );
    }

    /// #1801 for Ruby, whose extras splice `\\\r?\n` as the C family's do
    /// but whose `#` comment never continues: `ruby` runs the row after
    /// `# c \`. Every LF fixture passes `ruby -c`.
    ///
    /// expected: as for the C family, the third element is `blank` before
    /// #1801, and each non-control row's earlier tuple is the expected one
    /// with the bare row moved back to `blank`, out of `ploc`, or out of
    /// `cloc` for the row that joins `# note`.
    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_bare_continuation_rows_are_the_line_they_join() {
        assert_continuation_fixtures(
            crate::LANG::Ruby,
            &[
                (b"x = 1 + \\\n\\\n  2\n", (3, 3, 0, 0), 1),
                (b"x = 1 + \\\r\n\\\r\n  2\r\n", (3, 3, 0, 0), 1),
                // A comment's `\` is comment text, so the bare row starts a
                // line of its own: the code it joins (`ruby` prints 1), or
                // the empty row, which keeps it blank.
                (b"# c \\\n\\\nputs 1\n", (3, 2, 1, 0), 1),
                (b"# c \\\n\\\n\nx = 2\n", (4, 1, 1, 2), 2),
                (b"\\\n# note\nputs 1\n", (3, 1, 2, 0), 1),
                // A header's trailing comment is a child of the `if` or
                // `while`, and the `then` or `do` holding the body starts
                // after it, so the bare row's gap is in a node the comment
                // is outside: its `\` is still comment text, and the bare
                // row starts a line of its own.
                (b"if x # c \\\n\\\n\n  y\nend\n", (5, 3, 1, 2), 2),
                (b"while x # c \\\n\\\n\n  y\nend\n", (5, 3, 1, 2), 2),
                // The bare row continuing a body's last statement, before a
                // blank row: `then` runs on past its last child to a hidden
                // line break, so the row is in `then`'s trailing padding.
                (b"if true\n  p 1 \\\n\\\n\nend\n", (5, 4, 0, 1), 2),
                // A vertical tab or form feed is padding to `\s`.
                (b"x = 1 + \\\n\x0c\\\n  2\n", (3, 3, 0, 0), 1),
                (b"\\\n\x0c\nx = 1\n", (3, 1, 0, 2), 2),
                // Controls: inside these literals `\` + newline is an
                // `escape_sequence` node, so the row is not padding, and
                // the heredoc and string arms credit it.
                (b"x = <<~EOS\n  a\n\\\n  b\nEOS\n", (5, 5, 0, 0), 0),
                (b"x = \"ab\\\n\\\ncd\"\n", (3, 3, 0, 0), 0),
                // #1816: the array arm credits its rows. `%w[]` holds no
                // `escape_sequence` — `\` + newline stays in the word's
                // `string_content`, which starts on the row above the bare
                // row — so the leaf credit alone read `(3, 2, 0, 1)`.
                (b"x = %w[a\\\n\\\nb]\n", (3, 3, 0, 0), 1),
                // #1816: the regex, quoted symbol (`delimited_symbol`) and
                // command (`subshell`) arms credit their rows; the
                // `escape_sequence` spanning the bare row starts on the row
                // above it, so each read `(3, 2, 0, 1)`.
                (b"x = /ab\\\n\\\ncd/\n", (3, 3, 0, 0), 1),
                (b"x = :\"ab\\\n\\\ncd\"\n", (3, 3, 0, 0), 1),
                (b"x = `ab\\\n\\\ncd`\n", (3, 3, 0, 0), 1),
                (b"x = /ab\\\r\n\\\r\ncd/\r\n", (3, 3, 0, 0), 1),
            ],
        );
    }

    /// #1816: an empty row between a `%w[]` / `%W[]` / `%i[]` / `%I[]`
    /// array's words is covered by no child — the words are
    /// `bare_string` / `bare_symbol` nodes on their own rows and the
    /// separators are hidden — so only the array node's range credit
    /// reaches it. Not a bare-row case: the row holds nothing, so
    /// `credit_bare_continuation_rows` never sees it. Every fixture passes
    /// `ruby -c`.
    ///
    /// expected: every row of the literal is code (`(3, 3, 0, 0)`,
    /// `(5, 5, 0, 0)`), as a `"…"` string spanning the same rows reads;
    /// LLOC is 0 because Ruby's arm counts no assignment. Before the fix
    /// each three-row array read `(3, 2, 0, 1)` and each five-row one
    /// `(5, 4, 0, 1)`. The rows with a blank row *after* the literal pin
    /// that the interior credit stops at the closing delimiter: `blank()`
    /// saturates at zero, so without that row a double credit would hide.
    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_array_literal_rows_are_code() {
        let fixtures: &[(&[u8], LocRows)] = &[
            (b"x = %w[a\n\nb]\n", (3, 3, 0, 0)),
            (b"x = %W[a\n\nb]\n", (3, 3, 0, 0)),
            (b"x = %i[a\n\nb]\n", (3, 3, 0, 0)),
            (b"x = %I[a\n\nb]\n", (3, 3, 0, 0)),
            (b"x = %w[\n  a\n\n  b\n]\n", (5, 5, 0, 0)),
            (b"x = %W[\n  a\n\n  b\n]\n", (5, 5, 0, 0)),
            (b"x = %i[\n  a\n\n  b\n]\n", (5, 5, 0, 0)),
            (b"x = %I[\n  a\n\n  b\n]\n", (5, 5, 0, 0)),
            // Two empty rows inside, and alternate delimiters.
            (b"x = %w(a\n\n\nb)\n", (4, 4, 0, 0)),
            (b"x = %i{a\n\n\nb}\n", (4, 4, 0, 0)),
            // A blank row after the literal stays blank.
            (b"x = %w[a\n\nb]\n\n", (4, 3, 0, 1)),
            (b"x = %w[a\n\nb]\n\ny = 1\n", (5, 4, 0, 1)),
            // CRLF, and a closing delimiter at EOF with no newline.
            (b"x = %w[a\r\n\r\nb]\r\n", (3, 3, 0, 0)),
            (b"x = %w[a\n\nb]", (3, 3, 0, 0)),
            // Controls: a one-row array, and the string twin of the
            // three-row shape.
            (b"x = %w[a b]\n", (1, 1, 0, 0)),
            (b"x = \"a\n\nb\"\n", (3, 3, 0, 0)),
        ];
        for &(source, expected) in fixtures {
            let loc = metrics_verbatim(
                crate::LANG::Ruby,
                source,
                MetricsOptions::default().with_only(&[crate::Metric::Loc]),
            )
            .loc;
            let text = String::from_utf8_lossy(source);
            assert_eq!(loc_rows(&loc), expected, "{text:?}");
            assert_eq!(loc.lloc(), 0, "{text:?}: Ruby counts no assignment");
            assert_eq!(loc.dloc(), 0, "{text:?}");
        }
    }

    /// #1816's Ruby literals inside a method: the rows are the method's
    /// own code, so the nested space reads them too.
    ///
    /// expected: the method spans rows 1–6 and every one is code; the
    /// unit adds nothing. Before the fix the empty array row read blank
    /// in both.
    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_array_literal_rows_in_a_method_are_its_code() {
        assert_nested_continuation(
            crate::LANG::Ruby,
            b"def f\n  x = %w[a\n\nb]\n  x\nend\n",
            (6, 6, 0, 0),
        );
    }

    /// A `%W[]` array whose interpolation holds a comment: the array's
    /// range credit makes the comment's row code *and* the comment makes
    /// it a comment, as the string twin reads (the interpolation is the
    /// literal's text to the array arm, where Elixir's token-level credit
    /// leaves such a row comment-only). Pinned so the two readings stay
    /// deliberate. `ruby -c` accepts both.
    ///
    /// expected: five rows, the four of the literal code, the `# note`
    /// row also a comment, the trailing empty row blank — `(5, 4, 1, 1)`
    /// — and the string twin the same.
    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_array_interpolation_comment_row_is_code_and_comment() {
        for source in [
            &b"x = %W[a#{\n# note\n1\n}b]\n\n"[..],
            b"x = \"a#{\n# note\n1\n}b\"\n\n",
        ] {
            let loc = metrics_verbatim(
                crate::LANG::Ruby,
                source,
                MetricsOptions::default().with_only(&[crate::Metric::Loc]),
            )
            .loc;
            assert_eq!(
                loc_rows(&loc),
                (5, 4, 1, 1),
                "{:?}",
                String::from_utf8_lossy(source)
            );
        }
    }

    /// A row holding only `\` inside an `=begin` … `=end` block is the
    /// comment's own text. The comment is one childless node spanning the
    /// row, so it has no gap for the bare-row scan to read, and its bytes
    /// are not padding. `ruby -c` accepts the fixture, and Ripper lexes
    /// row 1 as `on_embdoc`.
    ///
    /// expected: rows 0–2 are the block comment and row 3 is code:
    /// `(4, 1, 3, 0)`. A scan that reads a childless node's bytes as one
    /// gap finds row 1 bare, joins it to `=end` as code, and reports
    /// `(4, 2, 3, 0)`.
    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_backslash_row_inside_a_block_comment_is_comment_text() {
        let loc = metrics_verbatim(
            crate::LANG::Ruby,
            b"=begin\n\\\n=end\nx = 1\n",
            MetricsOptions::default().with_only(&[crate::Metric::Loc]),
        )
        .loc;
        assert_eq!(loc_rows(&loc), (4, 1, 3, 0));
    }

    /// A block comment runs past the row a bare row above it joins, so
    /// that row is comment text to its end and the bare row is a comment,
    /// whatever follows `=end`. Something can follow it only where a NUL
    /// byte ends the comment token: the grammar's `=end.*` stops there, and
    /// the tree recovers with an `ERROR` token after the comment.
    /// `ruby -c` accepts the fixture, and Ripper lexes row 0 as space and
    /// rows 1 and 2, the NUL included, as the comment.
    ///
    /// expected: row 0 (`\`) joins row 1 (`=begin`), a comment row, as
    /// row 2 (`=end` + NUL) is, and row 3 is code: sloc 4, cloc 3.
    /// Reading on from the comment's end to the `ERROR` makes the bare row
    /// code, cloc 2. ploc is not asserted: the row holding the NUL reads
    /// as code too, 2 where `ruby` has 1.
    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_bare_row_joining_a_block_comment_is_a_comment_whatever_follows_its_end() {
        let loc = metrics_verbatim(
            crate::LANG::Ruby,
            b"\\\n=begin\n=end\0\nx = 1\n",
            MetricsOptions::default().with_only(&[crate::Metric::Loc]),
        )
        .loc;
        assert_eq!(loc.sloc(), 4);
        assert_eq!(loc.cloc(), 3, "the bare row joins the comment's first row");
    }

    /// A bare row continuing the last statement of a method's body is the
    /// method's code: the `body_statement` runs on past its last child to
    /// a hidden line break, so the row sits in its trailing padding.
    ///
    /// expected: every row but the blank one is code; with only the root's
    /// trailing padding scanned, the unit and the method both read
    /// `(5, 3, 0, 2)`.
    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_bare_row_continuing_a_bodys_last_statement_is_its_code() {
        assert_nested_continuation(
            crate::LANG::Ruby,
            b"def f\n  p 1 \\\n\\\n\nend\n",
            (5, 4, 0, 1),
        );
    }

    /// The Elixir twin of the Ruby test above, for an anonymous function's
    /// stab-clause `body`.
    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_bare_row_continuing_a_bodys_last_statement_is_its_code() {
        assert_nested_continuation(
            crate::LANG::Elixir,
            b"fn ->\n  x = 2 \\\n\\\n\nend\n",
            (5, 4, 0, 1),
        );
    }

    /// #1801 for Elixir, whose extras splice `\\\r?\n` too. No Elixir
    /// interpreter was available; `elixir_tokenizer.erl` (elixir-lang/elixir
    /// `cb869525`) is the evidence: `tokenize("\\\n" ++ Rest, …)` and its
    /// `\r\n` twin continue the line with no `eol` token, and
    /// `tokenize_comment` stops at the newline, so a comment never
    /// continues.
    ///
    /// expected: as for Ruby, the third element is `blank` before #1801,
    /// and each non-control row's earlier tuple is the expected one with
    /// the bare row moved back to `blank`, out of `ploc`, or out of `cloc`
    /// for the row that joins `# note`.
    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_bare_continuation_rows_are_the_line_they_join() {
        assert_continuation_fixtures(
            crate::LANG::Elixir,
            &[
                (b"x = 1 + \\\n\\\n  2\n", (3, 3, 0, 0), 1),
                (b"x = 1 + \\\r\n\\\r\n  2\r\n", (3, 3, 0, 0), 1),
                (b"# c \\\n\\\nx = 1\n", (3, 2, 1, 0), 1),
                (b"\\\n# note\nx = 1\n", (3, 1, 2, 0), 1),
                // The bare row continuing a clause body's last statement,
                // before a blank row: the `body` runs on past its last child
                // to the hidden line breaks before `end`.
                (
                    b"case 1 do\n  1 ->\n    x = 2 \\\n\\\n\nend\n",
                    (6, 5, 0, 1),
                    2,
                ),
                // Control: the bare row is inside a heredoc's
                // `quoted_content`, which its arm credits.
                (b"x = \"\"\"\nab\n\\\ncd\n\"\"\"\n", (5, 5, 0, 0), 0),
                // #1816: the bare row is inside an `escape_sequence` leaf
                // that starts on the row above it; the leaf-gated
                // catch-all credited only that row, reading `(3, 2, 0, 1)`,
                // and now credits the rows the leaf runs on to under a
                // string, charlist, sigil, quoted atom or quoted keyword.
                (b"x = \"ab\\\n\\\ncd\"\n", (3, 3, 0, 0), 1),
                (b"x = 'ab\\\n\\\ncd'\n", (3, 3, 0, 0), 1),
                (b"x = ~s(ab\\\n\\\ncd)\n", (3, 3, 0, 0), 1),
                (b"x = :\"ab\\\n\\\ncd\"\n", (3, 3, 0, 0), 1),
                (b"x = [\"ab\\\n\\\ncd\": 1]\n", (3, 3, 0, 0), 1),
                (b"x = \"ab\\\r\n\\\r\ncd\"\r\n", (3, 3, 0, 0), 1),
                // Two bare rows; a blank row after the literal stays blank.
                (b"x = \"ab\\\n\\\n\\\ncd\"\n", (4, 4, 0, 0), 2),
                (b"x = \"ab\\\n\\\ncd\"\n\n", (4, 3, 0, 1), 2),
                (b"x = \"ab\\\n\\\ncd\"\n\ny = 1\n", (5, 4, 0, 1), 2),
                // Controls: a one-row escape spans nothing, and an
                // interpolation's comment row stays comment-only — the
                // credit is per leaf, not the whole literal.
                (b"x = \"a\\nb\"\ny = 1\n", (2, 2, 0, 0), 0),
                (b"x = \"a#{\n# note\n1\n}b\"\n\n", (5, 3, 1, 1), 0),
                // Recovery: an unterminated string swallows `end`, and the
                // grammar leaves the string's tokens directly in an
                // `ERROR` with no `string` parent. The escape's rows are
                // still the literal text the writer typed, so they are
                // code; a credit gated on a literal parent read the bare
                // row blank here, `(3, 2, 0, 1)`.
                (b"def f do \"a\\\n\\\nend\n", (3, 3, 0, 0), 1),
            ],
        );
    }

    /// #1816's Elixir literals keep their logical line: a bare string
    /// expression is one statement whatever its rows, and an assignment
    /// whose value is one is one too. Pinned beside the row fix because
    /// routing `E::String` through the range arm would have skipped the
    /// LLOC branch (the comment on `elixir.rs`'s `quoted_content` arm).
    ///
    /// expected: `x = "…"` is one `binary_operator` under `source`, so
    /// LLOC 1; the bare `"…"` statement is one `string` under `source`,
    /// LLOC 1; both read `(3, 3, 0, 0)` and DLOC 0.
    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_spliced_literal_keeps_its_logical_line() {
        for source in [
            &b"x = \"ab\\\n\\\ncd\"\n"[..],
            b"\"ab\\\n\\\ncd\"\n",
            b"x = :\"ab\\\n\\\ncd\"\n",
            b"x = [\"ab\\\n\\\ncd\": 1]\n",
        ] {
            let loc = metrics_verbatim(
                crate::LANG::Elixir,
                source,
                MetricsOptions::default().with_only(&[crate::Metric::Loc]),
            )
            .loc;
            let text = String::from_utf8_lossy(source);
            assert_eq!(loc_rows(&loc), (3, 3, 0, 0), "{text:?}");
            assert_eq!(loc.lloc(), 1, "{text:?}");
            assert_eq!(loc.dloc(), 0, "{text:?}");
        }
    }

    /// #1816's Elixir escape inside a function body: the rows are the
    /// function's own code.
    ///
    /// expected: the `def` spans rows 1–5 and every one is code; before
    /// the fix the bare row read blank in the unit and the function.
    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_spliced_literal_rows_in_a_function_are_its_code() {
        assert_nested_continuation(
            crate::LANG::Elixir,
            b"def f do\n  \"ab\\\n\\\ncd\"\nend\n",
            (5, 5, 0, 0),
        );
    }

    /// #1819: Python keeps `\` + newline as a `line_continuation` node,
    /// and the catch-all made every row holding only the `\` code. It is
    /// the logical line it belongs to, as CPython's tokenizer reads it:
    /// the code it continues, or, after a row ending in no `\` outside a
    /// comment, what the line it starts becomes. Every fixture `compile()`s
    /// under CPython 3.14.3; the token stream named per row is
    /// `python3 -m tokenize`'s.
    ///
    /// expected: the third element is `blank` before #1819, and each
    /// non-control row's pre-fix tuple is given beside it. Perturbations
    /// (`utils/perturb.py`, `--workspace --no-fail-fast`, each the only
    /// failures): deleting the arm fails this test, the four nested ones
    /// below and the bench's `python_bare_run_probes_read_their_run`, and
    /// no control row; Blank→Code fails the rows joining an empty row
    /// (here, the nested-comment test and the bench test); dropping the
    /// comment test fails the rows joining a comment (here, every nested
    /// test and the bench test); always classifying forward fails only
    /// the `x = 1 \` control here; reading `start_byte + 2` for the row
    /// end fails only the CRLF row here; dropping the head test fails
    /// the run rows here and the bench test; reading a non-bare `\` node
    /// as a run head fails only the `x = 1 \` + `# c` row here; making
    /// every node read its run to the joined row fails nothing — the
    /// values are the head's — and takes `loc/python-long-bare-run` from
    /// 1.33 to 2.00. Reading `start_byte + 2` for the *newline count*
    /// alone also fails nothing: on CRLF it over-counts one row, and the
    /// row it then credits is the joined one, already of the run's class.
    #[cfg(feature = "python")]
    #[test]
    fn python_bare_continuation_rows_are_the_line_they_join() {
        assert_continuation_fixtures(
            crate::LANG::Python,
            &[
                // `COMMENT NL NAME OP NUMBER NEWLINE`: the bare row starts
                // the comment's line. Pre-fix (3, 2, 1, 0).
                (b"\\\n# note\nx = 1\n", (3, 1, 2, 0), 0),
                // `NL NAME …`: it joins an empty row. Pre-fix (3, 2, 0, 1).
                (b"\\\n\nx = 1\n", (3, 1, 0, 2), 1),
                // `COMMENT NL …` with the comment indented. Pre-fix
                // (3, 2, 1, 0).
                (b"\\\n  # indented\nx = 1\n", (3, 1, 2, 0), 0),
                // A run of two bare rows is one logical line, credited by
                // its head. Pre-fix (4, 3, 1, 0) and (4, 3, 0, 1).
                (b"\\\n\\\n# note\nx=1\n", (4, 1, 3, 0), 0),
                (b"\\\n\\\n\nx = 1\n", (4, 1, 0, 3), 1),
                // `COMMENT NL COMMENT NL NAME …`: a `#` comment swallows
                // its `\`, so the bare row starts the second comment's
                // line. Pre-fix (4, 2, 2, 0).
                (b"# c \\\n\\\n# d\nx=1\n", (4, 1, 3, 0), 0),
                // `NAME OP NUMBER COMMENT NEWLINE NL NAME …`: the `\` is
                // the trailing comment's text, and the bare row joins the
                // empty row. Pre-fix (4, 3, 1, 1).
                (b"x = 1 # c \\\n\\\n\ny = 2\n", (4, 2, 1, 2), 1),
                // `NAME OP NUMBER OP NL COMMENT NL NUMBER OP NEWLINE`: the
                // node is an `argument_list` child, and joins the comment
                // row. Pre-fix (4, 3, 1, 0).
                (b"foo(1,\n\\\n# c\n2)\n", (4, 2, 2, 0), 0),
                // `STRING NEWLINE NAME …`: the `\` after a bare-string
                // statement is not bare, and credits nothing, where the
                // catch-all credited the string's comment row to PLOC too.
                // What the `\` can join: a string concatenates (no node,
                // the `concatenated_string` eats the `\`; unchanged, the
                // control below), a `;` starts another statement on the
                // same logical line (code; the rows after the run below),
                // a `)` closes the string's parentheses, a comment ends
                // the line, and anything else is a SyntaxError. Pre-fix
                // (3, 2, 1, 1).
                (b"\"\"\"doc\"\"\" \\\n\nx=1\n", (3, 1, 1, 1), 1),
                (b"\"\"\"doc\"\"\" \\\n\"more\"\nx = 1\n", (3, 1, 2, 0), 0),
                // A bare run continuing a bare-string statement's `\` is
                // the string's logical line, comment rows under #415
                // (review of #1819; perturbation: dropping the bare-string
                // check fails exactly these five rows and the nested
                // docstring test below). `STRING NEWLINE NAME OP NUMBER NEWLINE`:
                // the NEWLINE is the empty row's, after the run. Pre-fix
                // (4, 2, 1, 1).
                (b"\"\"\"doc\"\"\" \\\n\\\n\nx = 1\n", (4, 1, 2, 1), 1),
                // `OP STRING OP NEWLINE …`: the `)` row is the parenthesised
                // bare string's, which the `RPAREN` arm files as a comment
                // row (#1610), and the run joins it. Pre-fix (4, 2, 2, 0).
                (b"(\"\"\"doc\"\"\" \\\n\\\n)\nx = 1\n", (4, 1, 3, 0), 0),
                // `STRING COMMENT NEWLINE …`: the run joins the string's
                // trailing comment. Pre-fix (4, 2, 2, 0).
                (b"\"\"\"doc\"\"\" \\\n\\\n# c\nx = 1\n", (4, 1, 3, 0), 0),
                // `STRING STRING NEWLINE …`: an implicitly concatenated
                // bare string, one `concatenated_string` statement. Pre-fix
                // (4, 2, 1, 1).
                (b"\"\"\"doc\"\"\" \"more\" \\\n\\\n\nx=1\n", (4, 1, 2, 1), 1),
                // `OP STRING OP NEWLINE …` with the `\` after the `)`: the
                // statement is the sibling before the run. Pre-fix
                // (4, 2, 1, 1).
                (b"(\"\"\"doc\"\"\") \\\n\\\n\nx=1\n", (4, 1, 2, 1), 1),
                // The run is the string's line only as far as the rows
                // after it make it so (re-review of #1819, which found
                // the run read as comment unconditionally). `STRING OP
                // NAME OP NUMBER NEWLINE`: a `;` starts `x = 1` on the
                // string's logical line, so the run continues into code,
                // and the string's own row stays its comment row.
                // Measured (3, 1, 2, 0) before the correction; (3, 2, 1, 0)
                // before #1819. Perturbation (`utils/perturb.py`, `-p
                // big-code-analysis -p big-code-analysis-bench --lib
                // --no-fail-fast`): reading the run as comment whenever
                // the `\` ends a bare string fails exactly this row and
                // the `; # c` one below.
                (b"\"\"\"doc\"\"\" \\\n\\\n; x = 1\n", (3, 2, 1, 0), 0),
                // `NAME OP NUMBER OP STRING NEWLINE NL NAME …`: code
                // precedes the string on its logical line, so the run is
                // that code's, as after any statement, and the string's
                // row is a code row carrying a comment. Measured
                // (4, 2, 2, 1) before the correction; (4, 2, 2, 1) before
                // #1819 too, by the catch-all. Perturbation: dropping the
                // code-before-the-string check fails exactly the six
                // `x=1;` rows (this one, the four `x=1; (` ones below
                // and the `x=1; ( """doc""" # c` one reached without a
                // `\`, third re-review).
                (b"x=1; \"\"\"doc\"\"\" \\\n\\\n\ny=2\n", (4, 3, 1, 1), 1),
                // `NAME OP NUMBER OP OP STRING OP NEWLINE …`: the code
                // before the string sits above the parenthesis the run is
                // inside, where the holder is the string itself, so the
                // check climbs to the run's grandparent's siblings. The
                // `)` row is the string's (#1610). Measured (4, 2, 3, 0)
                // before the correction.
                (b"x=1; (\"\"\"doc\"\"\" \\\n\\\n)\ny=2\n", (4, 3, 2, 0), 0),
                // `NAME OP NUMBER OP OP COMMENT NL STRING OP NEWLINE`: a
                // comment between the `(` and the string ends only its
                // physical row — the NL, not a NEWLINE, so `x=1;` is on the
                // string's logical line and the run is its code (second
                // re-review of #1819, which found the check stop at the
                // comment). The comment's row, the string's and the `)`'s
                // keep their comment classification (#415, #1610). Measured
                // (4, 1, 4, 0) before the correction; with the comment on
                // its own row, `… OP OP NL COMMENT NL STRING …`, (5, 1, 5, 0).
                // Perturbation (`utils/perturb.py`, `-p big-code-analysis -p
                // big-code-analysis-bench --lib --no-fail-fast`): reading a
                // comment inside the parentheses as the line's end again
                // fails exactly these two rows.
                (b"x=1; ( # c\n\"\"\"doc\"\"\" \\\n\\\n)\n", (4, 2, 3, 0), 0),
                (
                    b"x=1; (\n    # c\n    \"\"\"doc\"\"\" \\\n\\\n)\n",
                    (5, 2, 4, 0),
                    0,
                ),
                // Controls: the first without its comment, `… OP OP STRING
                // OP NEWLINE`, read right already, so the comment alone
                // flipped the answer; and `OP COMMENT NL STRING OP NEWLINE`
                // with no code before the `(` — the run is the string's
                // line, comment, so a comment is not read as code. Both
                // unchanged by the correction.
                (b"x=1; (\"\"\"doc\"\"\" \\\n\\\n)\n", (3, 2, 2, 0), 0),
                (b"( # c\n\"\"\"doc\"\"\" \\\n\\\n)\n", (4, 0, 4, 0), 0),
                // `STRING OP COMMENT NEWLINE`: the `;` starts a statement
                // whose only text is a comment — an empty statement to
                // CPython, so the run joins `; # c`, code with a comment
                // on it. Measured (3, 1, 3, 0) before the correction.
                (b"\"\"\"doc\"\"\" \\\n\\\n; # c\n", (3, 2, 2, 0), 0),
                // `OP OP STRING OP OP NEWLINE …`: a doubly parenthesised
                // bare string with the `\` after the inner `)`, so the
                // sibling before the run is the inner
                // `parenthesized_expression`, which the holder test reads
                // through `python_is_bare_string_parenthesis`. The run
                // joins the outer `)`, the string's row (#1610). Measured
                // (4, 2, 2, 0) before the correction (the descent went
                // through the inner `)` and found no statement).
                // Perturbation: dropping the `ParenthesizedExpression`
                // holder fails exactly this row. The twin with the `\`
                // inside the inner parentheses read right already, its
                // holder being the string: it is the control.
                (b"((\"\"\"doc\"\"\") \\\n\\\n)\nx=1\n", (4, 1, 3, 0), 0),
                (b"((\"\"\"doc\"\"\" \\\n\\\n))\nx=1\n", (4, 1, 3, 0), 0),
                // A run that *starts* a line inside the string's
                // parentheses is the string's line too (third re-review
                // of #1819, which found only a run after the string's
                // `\` read its `)`). `OP STRING COMMENT NL OP NEWLINE`:
                // the comment's `\` is its text, the `(` keeps the line
                // open, and the run joins the string's `)` (#1610). The
                // same without the comment's `\`, and without the
                // comment (`OP STRING NL OP NEWLINE`): the row before
                // the run ends in no `\`. Measured (3, 1, 2, 0) before
                // the correction, all three. Perturbation
                // (`utils/perturb.py`, `-p big-code-analysis -p
                // big-code-analysis-bench --lib --no-fail-fast`):
                // reading a starting run forward without the
                // parentheses finder fails exactly these three rows,
                // the three `((` / `) # d` ones after the `x=1; (` row
                // and the CRLF twin below, seven in all — the runs
                // after a `\` reach the string through the `\` finder
                // and still pass.
                (b"( \"\"\"doc\"\"\" # c \\\n\\\n)\n", (3, 0, 3, 0), 0),
                (b"( \"\"\"doc\"\"\" # c\n\\\n)\n", (3, 0, 3, 0), 0),
                (b"( \"\"\"doc\"\"\"\n\\\n)\n", (3, 0, 3, 0), 0),
                // `NAME OP NUMBER OP OP STRING COMMENT NL OP NEWLINE`:
                // `x=1;` is on the string's logical line, so the run is
                // its code; the string's row and the `)` row stay comment
                // rows (#415, #1610). Measured (3, 2, 2, 0) before the
                // correction too — by the forward reading of the `)`, for
                // the wrong reason. Perturbation: dropping the
                // code-before-the-string check from the shared reading
                // fails exactly this row and the five `x=1;` rows above
                // that reach it through the `\` finder.
                (b"x=1; ( \"\"\"doc\"\"\" # c\n\\\n)\n", (3, 2, 2, 0), 0),
                // `OP OP STRING COMMENT NL OP OP NEWLINE`: inside the
                // inner of two parentheses, the holder is the string and
                // the run joins the inner `)`, then the outer. `OP STRING
                // COMMENT NL OP COMMENT NEWLINE`: a comment after the `)`
                // is on the string's line. `OP OP STRING OP COMMENT NL OP
                // NEWLINE`: the holder is the inner `parenthesized_expression`.
                // Measured (3, 1, 2, 0) before the correction, all three.
                (b"((\"\"\"doc\"\"\" # c\n\\\n))\n", (3, 0, 3, 0), 0),
                (b"( \"\"\"doc\"\"\" # c\n\\\n) # d\n", (3, 0, 3, 0), 0),
                (b"((\"\"\"doc\"\"\") # c\n\\\n)\n", (3, 0, 3, 0), 0),
                // Controls: `OP STRING OP STRING NL OP NEWLINE` — a
                // `binary_operator`, no bare string, and the run joining
                // its `)` is code; `NAME OP STRING NL OP NEWLINE` — an
                // argument's `)`, code. Both unchanged.
                (b"( \"a\" + \"b\"\n\\\n)\n", (3, 3, 0, 0), 0),
                (b"foo( \"\"\"doc\"\"\"\n\\\n)\n", (3, 3, 0, 0), 0),
                // Controls: `NAME OP NUMBER OP NAME OP NUMBER NEWLINE` —
                // a `;` before the `\` with no string, plain code
                // continuation; `STRING OP NAME NEWLINE` — a string with
                // a token after it on its logical line is a tuple's
                // value, code; `NAME NEWLINE …` — a bare statement that
                // is no string continues code. All unchanged.
                (b"x = 1; \\\n\\\ny = 2\n", (3, 3, 0, 0), 0),
                (b"\"\"\"doc\"\"\" \\\n\\\n, x\n", (3, 3, 0, 0), 0),
                (b"x \\\n\\\n\ny=1\n", (4, 3, 0, 1), 1),
                // A run inside a multi-row f-string's interpolation joins a
                // comment, on rows the string arm has already made PLOC
                // (#778): the run's rows are comment on code lines, as
                // `add_cloc_lines` files one, so the empty row after the
                // string stays blank (review of #1819; perturbation: filing
                // them comment-only fails exactly these two rows). `NAME OP
                // FSTRING_START OP NAME OP NUMBER OP NL COMMENT NL NUMBER
                // OP OP FSTRING_END NEWLINE NL NAME OP NUMBER NEWLINE`.
                // Pre-fix (6, 5, 2, 0) and (7, 6, 3, 0).
                (
                    b"s = f\"\"\"{foo(1,\n\\\n# comment\n2)}\"\"\"\n\nx=1\n",
                    (6, 5, 2, 1),
                    0,
                ),
                (
                    b"s = f\"\"\"{foo(1,\n\\\n\\\n# comment\n2)}\"\"\"\n\nx=1\n",
                    (7, 6, 3, 1),
                    0,
                ),
                // CRLF: the token takes `\r\n`, so the node ends on the
                // next row as the LF one does. Pre-fix (3, 2, 1, 0).
                (b"\\\r\n# note\r\nx = 1\r\n", (3, 1, 2, 0), 0),
                // CRLF twin of the `( """doc""" # c \` row: the comment
                // takes its `\` and the string's `)` is read the same.
                // Measured (3, 1, 2, 0) before the correction.
                (b"( \"\"\"doc\"\"\" # c \\\r\n\\\r\n)\r\n", (3, 0, 3, 0), 0),
                // Controls: a bare row continuing code is code, as before.
                (b"x = 1 + \\\n\\\n  2\n", (3, 3, 0, 0), 0),
                (b"# c \\\n\\\nx = 1\n", (3, 2, 1, 0), 0),
                // The run's head is the non-bare `\` after `x = 1`, so the
                // bare row is that statement's code, not the empty row.
                (b"x = 1 \\\n\\\n\ny = 2\n", (4, 3, 0, 1), 1),
                (b"\\\nx = 1\n", (2, 2, 0, 0), 0),
                (b"foo(1,\n\\\n2)\n", (3, 3, 0, 0), 0),
                // `NAME OP NUMBER COMMENT NEWLINE NAME …`: a non-bare `\`
                // node joining a comment row credits nothing — its own
                // row is the statement's, and the comment credits its
                // row itself. Reading such a node as a run head would
                // credit `# c` to PLOC too: (3, 2, 2, 0).
                (b"x = 1 \\\n# c\ny = 2\n", (3, 2, 1, 0), 0),
                // Inside a string the `\` + newline is an `escape_sequence`.
                (b"s = \"\"\"a\n\\\nb\"\"\"\n", (3, 3, 0, 0), 0),
                // The `\` + NUL spelling of the token ends on its own row
                // — the one shape that reaches the arm's "node ends on
                // its own row" branch, which is why the row is kept. The
                // node is a run head whose `\` continues nothing, and the
                // row holds only it before `# c`, so the arm credits the
                // row as a comment on no code line — as it was before
                // #1819, when the comment credited it itself. CPython
                // rejects a NUL byte outright, so no tokenizer stream
                // derives the value: it pins the recovery behaviour only
                // (`docs/development/grammar_dispatch.md` §6). Measured
                // (3, 2, 1, 0) before and after #1819.
                (b"x=1\n\\\0# c\ny=2\n", (3, 2, 1, 0), 0),
                // FIXME(#1825): pins the wrong value. `STRING NEWLINE NAME
                // OP NUMBER NEWLINE`: the bare row is the string token's
                // line, a comment row by the bare-string policy (#415), so
                // (3, 1, 2, 0). But the external scanner eats a `\` before
                // any string start as indentation padding, so no
                // `line_continuation` exists and `module` starts at row 2:
                // nothing reaches the arm, and the row stays blank. Locked
                // as-is so a grammar fix shows up here (lesson 19).
                (b"\\\n\"\"\"doc\"\"\"\nx = 1\n", (3, 1, 1, 1), 1),
                // FIXME(#1825): the same hole before a string that is a
                // value. `NAME OP STRING NEWLINE`: the bare row continues
                // `x =`, code, so (3, 3, 0, 0); the scanner eats the `\`
                // and the row stays blank. Locked as-is (lesson 19).
                (b"x = \\\n\\\n'a'\n", (3, 2, 0, 1), 1),
                // `OP COMMENT NL STRING OP NEWLINE`, one `Expr(Constant)`:
                // a parenthesised docstring whose `(` row ends in a `\`,
                // with a bare row and a comment before the string. Both
                // `line_continuation` nodes are in the tree (not #1825).
                // The `(` and `)` rows are the string's (#1610), the
                // comment row a comment, and the bare row continues the
                // `( \` row — the string's `(` is the holder — on a line
                // with no code before the string, joining the comment:
                // every row is the string's (#415, #1819). Measured
                // (4, 3, 2, 0) before #1830: the parenthesis's value
                // was read as its first named non-comment child, the
                // first `\`, so the parentheses were not the string's
                // and both their rows and the run fell to code.
                // Perturbation (`utils/perturb.py`, `-p big-code-analysis
                // --lib --no-fail-fast -- python`): reading the value past
                // comments alone again fails this test, the PEP 257
                // table's `__init__( \` case, the parenthesised-docstring
                // table and the Halstead and ops tests (and the AST
                // crate's own parenthesis test); dropping the `LPAREN`
                // holder fails this test and the parenthesised-docstring
                // table.
                (b"( \\\n\\\n# c\n\"\"\"doc\"\"\" )\n", (4, 0, 4, 0), 0),
                // The same with the run starting a line inside the
                // parentheses, `OP NL COMMENT NL STRING NL OP NEWLINE`:
                // the parenthesis finder answers for a run before the
                // string too. Measured (5, 2, 3, 0) before #1830.
                (b"(\n\\\n# c\n\"\"\"doc\"\"\"\n)\n", (5, 0, 5, 0), 0),
                // `OP OP STRING OP NL OP NEWLINE`: the run joins an inner
                // parenthesis of the string's, which opens the string's
                // line as a `)` closes it. Measured (4, 4, 1, 0) before
                // #1830. The twin whose run starts a line, `OP NL OP
                // STRING OP NL OP NEWLINE`, is the one shape where the
                // parenthesis finder's answer for a run before the string
                // shows: a run joining a comment or an empty row is a
                // comment either way. Perturbation: reading the inner
                // parenthesis as any other token fails exactly these two
                // rows; the finder refusing a run before the string
                // fails exactly the second.
                (b"( \\\n\\\n(\"\"\"doc\"\"\")\n)\n", (4, 0, 4, 0), 0),
                (b"(\n\\\n(\"\"\"doc\"\"\")\n)\n", (4, 0, 4, 0), 0),
                // CRLF twin of the second, measured (4, 4, 1, 0) before
                // #1830 too: the one #1830 shape on which a CRLF seam
                // is read — the row end after the inner parenthesis,
                // stepped over. Reading `\n` alone there runs on to the
                // outer `)`, code, and of #1830's rows fails this one
                // alone; the `( \` + `\` + `# c` CRLF row below joins
                // its comment before any row end is asked, and reads as
                // its LF twin under every CRLF seam (measured).
                (b"(\r\n\\\r\n(\"\"\"doc\"\"\")\r\n)\r\n", (4, 0, 4, 0), 0),
                // The inner parenthesis is stepped over and the row read
                // on, as past a `)`: `OP OP STRING OP OP OP NAME OP
                // NUMBER NEWLINE` — a `;` starts `x=1` on the joined row,
                // code; `… OP OP OP COMMENT NEWLINE` — the `;` is code
                // by itself; and the same under two parentheses. The
                // after-string twin, `(("doc")` / `\` / `); x=1`, read
                // right already and is the control. Measured (3, 1, 3, 0)
                // before the follow-up to #1830, which returned Comment
                // at the inner parenthesis without reading past it.
                (b"(\n\\\n(\"doc\")); x=1\n", (3, 2, 2, 0), 0),
                (b"(\n\\\n(\"doc\")); # c\n", (3, 2, 2, 0), 0),
                (b"((\n\\\n(\"doc\"))); x=1\n", (3, 2, 2, 0), 0),
                (b"((\"doc\")\n\\\n); x=1\n", (3, 2, 2, 0), 0),
                // Runs before and after the string in one parenthesis,
                // `OP COMMENT NL STRING OP NEWLINE`: the parenthesis's
                // memoised answer serves both, and each reads its own
                // next token. Measured (6, 4, 2, 0) before #1830.
                (
                    b"( \\\n\\\n# c\n\"\"\"doc\"\"\" \\\n\\\n)\n",
                    (6, 0, 6, 0),
                    0,
                ),
                // An empty row ends the first run and a second run
                // starts a line before the string; comments on both
                // sides of it. `OP NL COMMENT NL STRING COMMENT NL OP
                // NEWLINE`. Measured (7, 3, 3, 1) before #1830.
                (
                    b"( \\\n\\\n\n\\\n# c\n\"\"\"doc\"\"\" # d\n)\n",
                    (7, 0, 6, 1),
                    1,
                ),
                // Doubly parenthesised, `OP OP COMMENT NL STRING OP OP
                // NEWLINE`; a comment taking the `(` row's `\`, `OP
                // COMMENT NL COMMENT NL STRING OP NEWLINE`, after which
                // the run starts a line; a concatenation, `… STRING
                // STRING OP …`. Measured (4, 3, 2, 0), (4, 2, 4, 0) and
                // (4, 3, 2, 0) before #1830.
                (b"(( \\\n\\\n# c\n\"\"\"doc\"\"\" ))\n", (4, 0, 4, 0), 0),
                (b"( # a \\\n\\\n# c\n\"\"\"doc\"\"\" )\n", (4, 0, 4, 0), 0),
                (
                    b"( \\\n\\\n# c\n\"\"\"doc\"\"\" \"more\" )\n",
                    (4, 0, 4, 0),
                    0,
                ),
                // A bytes and an f-string are bare strings too, if no
                // docstring (#415). Measured (4, 3, 2, 0) before #1830.
                (b"( \\\n\\\n# c\nb\"\"\"doc\"\"\" )\n", (4, 0, 4, 0), 0),
                (b"( \\\n\\\n# c\nf\"\"\"doc\"\"\" )\n", (4, 0, 4, 0), 0),
                // CRLF, and no newline at EOF. Measured (4, 3, 2, 0)
                // before #1830, both.
                (
                    b"( \\\r\n\\\r\n# c\r\n\"\"\"doc\"\"\" )\r\n",
                    (4, 0, 4, 0),
                    0,
                ),
                (b"( \\\n\\\n# c\n\"\"\"doc\"\"\" )", (4, 0, 4, 0), 0),
                // `NAME OP NUMBER OP OP COMMENT NL STRING OP NEWLINE`:
                // code before the string on its logical line makes the
                // run that code's; the comment, string and `)` rows keep
                // their classes. Measured (4, 3, 2, 0) before #1830 —
                // the same value, with the `( \` row code for the wrong
                // reason, so the `x=1;` row is what this pins.
                (b"x=1; ( \\\n\\\n# c\n\"\"\"doc\"\"\" )\n", (4, 2, 3, 0), 0),
                // Controls: the same prefix before a value, an argument
                // and a tuple — no bare string, and the run continues
                // code. Unchanged by #1830.
                (b"x = ( \\\n\\\n# c\n\"a\" )\n", (4, 3, 1, 0), 0),
                (b"foo( \\\n\\\n# c\n\"a\" )\n", (4, 3, 1, 0), 0),
                (b"( \\\n\\\n# c\n\"a\", \"b\" )\n", (4, 3, 1, 0), 0),
                // Controls from #1830's report, each a `\` the scanner
                // eats before the string start (#1825), so no
                // `line_continuation` node is before the string and the
                // parenthesis was never confused. Unchanged.
                (b"( \\\n\\\n\"\"\"doc\"\"\" )\n", (3, 0, 2, 1), 1),
                (b"(\n\\\n\"\"\"doc\"\"\"\n)\n", (4, 0, 3, 1), 1),
                (b"( # c\n\\\n\"\"\"doc\"\"\"\n)\n", (4, 0, 3, 1), 1),
            ],
        );
    }

    /// A bare row inside a `def` is credited to the function's space,
    /// through the `function_definition` the node is a child of.
    ///
    /// expected: `NAME NAME OP OP OP NEWLINE COMMENT NL INDENT NAME NUMBER
    /// NEWLINE DEDENT` — the bare row starts the comment's line. Pre-fix
    /// the unit and `f` both read (4, 3, 1, 0).
    #[cfg(feature = "python")]
    #[test]
    fn python_bare_continuation_row_in_a_function_is_its_comment() {
        assert_nested_continuation(
            crate::LANG::Python,
            b"def f():\n    \\\n    # note\n    return 1\n",
            (4, 2, 2, 0),
        );
    }

    /// The `\` the bare row continues is comment text nested inside the
    /// sibling before the node — the `def`'s block's trailing comment —
    /// and inside a `decorator`, so the comment lookup must descend into
    /// the sibling that contains the byte rather than read its kind.
    /// Perturbation: reading the sibling's own kind fails exactly this
    /// test. The lookup's two halves are not separately observable: a
    /// `#` comment runs to its row's end, so its `\` is the last byte of
    /// the comment and of every node ending with it, and the parent
    /// spans it too. Narrowing the sibling's range by one byte, dropping
    /// the sibling filter, or dropping the parent fallback each fails
    /// nothing on its own, the other half answering; the narrowing with
    /// the fallback dropped, or no lookup at all, fails this test and the
    /// `x = 1 # c \` and `# c \` rows above.
    ///
    /// expected: `… NAME COMMENT NEWLINE NL DEDENT NAME …` — the bare row
    /// joins the empty row and is blank, outside `f`; pre-fix the unit
    /// read (5, 4, 1, 1) and `f` (2, 2, 1, 0). `OP NAME COMMENT NEWLINE
    /// COMMENT NL NAME …` — the bare row starts `# note`'s line; pre-fix
    /// the unit read (5, 4, 2, 0) and `f` (2, 2, 0, 0).
    #[cfg(feature = "python")]
    #[test]
    fn python_bare_row_after_a_nested_comments_backslash_starts_a_line() {
        for (source, unit, f) in [
            (
                &b"def f():\n    pass # c \\\n\\\n\nx=1\n"[..],
                (5, 3, 1, 2),
                (2, 2, 1, 0),
            ),
            (
                b"@dec # c \\\n\\\n# note\ndef f():\n    pass\n",
                (5, 3, 3, 0),
                (2, 2, 0, 0),
            ),
        ] {
            let space = space_verbatim(
                crate::LANG::Python,
                source,
                MetricsOptions::default().with_only(&[crate::Metric::Loc]),
            );
            let text = String::from_utf8_lossy(source);
            assert_eq!(space.spaces.len(), 1, "{text:?}: one nested space");
            assert_eq!(loc_rows(&space.metrics.loc), unit, "{text:?}: unit");
            assert_eq!(loc_rows(&space.spaces[0].metrics.loc), f, "{text:?}: f");
        }
    }

    /// A bare run continuing a docstring's `\` inside a `def`, and one
    /// whose `\` ends the `def`'s body: the sibling before the run is the
    /// `function_definition`, and the statement ending with the `\` is
    /// reached down its last children (review of #1819; the bare-string
    /// check perturbation fails this test too).
    ///
    /// expected: `… INDENT STRING NEWLINE NAME NUMBER NEWLINE DEDENT` —
    /// the run and the empty row are the docstring's logical line, a
    /// comment row (#415); the empty row is blank. Pre-fix the unit read
    /// (5, 3, 1, 1) and `f` (5, 3, 1, 1). With the `\` after the body,
    /// `… INDENT STRING NEWLINE DEDENT NAME OP NUMBER NEWLINE`: the run
    /// is a `module` child, outside `f`; pre-fix the unit read
    /// (5, 3, 1, 1) and `f` (2, 2, 1, 0).
    #[cfg(feature = "python")]
    #[test]
    fn python_bare_run_after_a_docstrings_backslash_is_its_comment() {
        for (source, unit, f) in [
            (
                &b"def f():\n    \"\"\"doc\"\"\" \\\n    \\\n\n    return 1\n"[..],
                (5, 2, 2, 1),
                (5, 2, 2, 1),
            ),
            (
                b"def f():\n    \"\"\"doc\"\"\" \\\n\\\n\nx=1\n",
                (5, 2, 2, 1),
                (2, 1, 1, 0),
            ),
        ] {
            let space = space_verbatim(
                crate::LANG::Python,
                source,
                MetricsOptions::default().with_only(&[crate::Metric::Loc]),
            );
            let text = String::from_utf8_lossy(source);
            assert_eq!(space.spaces.len(), 1, "{text:?}: one nested space");
            assert_eq!(loc_rows(&space.metrics.loc), unit, "{text:?}: unit");
            assert_eq!(loc_rows(&space.spaces[0].metrics.loc), f, "{text:?}: f");
        }
    }

    /// A bare run continuing a docstring's `\` where the docstring shares
    /// its row with the header of the compound statement it ends: the
    /// sibling before the run is the `if_statement`, and the code before
    /// the string is a token of a level the descent to the statement
    /// passes — the `if`'s `:` before its `block`, or the `;` before the
    /// statement inside the `block`. Every other fixture either puts that
    /// code beside the statement or the run (`x=1; """doc""" \`), or
    /// leaves the header on a row of its own, where the answer is "no
    /// code" whether or not the descent's level is read.
    ///
    /// expected: `NAME NAME OP STRING NEWLINE NAME OP NUMBER NEWLINE` —
    /// the run is on the logical line `if x: """doc"""`, which holds
    /// code, so it is that code's: rows `if x: """doc""" \` (code
    /// carrying the string's comment row, #415), the bare row (code),
    /// the empty row (blank) and `y = 2` (code), `(4, 3, 1, 1)`. The
    /// `block` here has exactly one child, so the level recorded for
    /// the descent must be the `if_statement`'s, the deepest one with a
    /// token before its node; reading the run as the string's line
    /// instead gives `(4, 2, 2, 1)`. `NAME NAME OP NEWLINE INDENT NAME OP
    /// STRING NEWLINE DEDENT NAME OP NUMBER NEWLINE` — `pass;` precedes
    /// the string inside a three-child `block`, the deepest level:
    /// `if x:` (code), `pass; """doc""" \` (code carrying a comment), the
    /// bare row (code), the empty row (blank), `y = 2` (code),
    /// `(5, 4, 1, 1)`; as the string's line, `(5, 3, 2, 1)`.
    #[cfg(feature = "python")]
    #[test]
    fn python_bare_run_after_a_docstring_on_its_headers_row_is_code() {
        let rows = |source: &[u8]| {
            loc_rows(
                &metrics_verbatim(
                    crate::LANG::Python,
                    source,
                    MetricsOptions::default().with_only(&[crate::Metric::Loc]),
                )
                .loc,
            )
        };
        assert_eq!(
            rows(b"if x: \"\"\"doc\"\"\" \\\n\\\n\ny = 2\n"),
            (4, 3, 1, 1)
        );
        assert_eq!(
            rows(b"if x:\n    pass; \"\"\"doc\"\"\" \\\n\\\n\ny = 2\n"),
            (5, 4, 1, 1)
        );
    }

    /// A bare row under an `if_statement`, joining a comment before an
    /// empty row: the comment is the line's whole text, and the empty row
    /// stays blank.
    ///
    /// expected: `NAME NAME OP NEWLINE COMMENT NL NL INDENT NAME NEWLINE
    /// DEDENT`. Pre-fix (5, 3, 1, 1).
    #[cfg(feature = "python")]
    #[test]
    fn python_bare_row_in_an_if_header_is_its_comment() {
        assert_continuation_fixtures(
            crate::LANG::Python,
            &[(b"if x:\n    \\\n    # note\n\n    pass\n", (5, 2, 2, 1), 1)],
        );
    }

    /// The one shape in which the `#` comment a bare row joins is not the
    /// rest of its row: the comment token stops at a NUL byte, and the
    /// tree recovers with an `ERROR` token after it. CPython rejects a NUL
    /// byte outright ("source code string cannot contain null bytes"), so
    /// no tokenizer stream derives the value: like the `\` + NUL row of
    /// `python_bare_continuation_rows_are_the_line_they_join`, it pins the
    /// recovery reading only.
    ///
    /// expected: the comment's row also holds the `ERROR`, a token that is
    /// no comment, so it is code carrying a comment, as it reads with no
    /// bare row above it: `(2, 2, 1, 0)`. The bare row that starts its
    /// line is code too: `(3, 3, 1, 0)`. Reading the line as its comment
    /// alone moves the bare row from ploc to cloc, `(3, 2, 2, 0)`.
    #[cfg(feature = "python")]
    #[test]
    fn python_bare_row_joining_a_comment_a_nul_cuts_short_is_code() {
        use crate::traits::ParserTrait;

        // The fixture is this case only while the grammar ends the
        // comment at the NUL and recovers past it.
        let parser = PythonParser::new(
            b"# c\0\nx = 1\n".to_vec(),
            std::path::Path::new("foo.py"),
            None,
        );
        let root = parser.root();
        assert!(root.has_error(), "the NUL must leave an `ERROR`");
        let comment = root
            .preorder()
            .find(|node| node.kind_id() == crate::Python::Comment as u16)
            .expect("the fixture holds one comment");
        assert_eq!(comment.end_byte(), 3, "the comment must stop at the NUL");

        let rows = |source: &[u8]| {
            loc_rows(
                &metrics_verbatim(
                    crate::LANG::Python,
                    source,
                    MetricsOptions::default().with_only(&[crate::Metric::Loc]),
                )
                .loc,
            )
        };
        assert_eq!(rows(b"# c\0\nx = 1\n"), (2, 2, 1, 0));
        assert_eq!(rows(b"\\\n# c\0\nx = 1\n"), (3, 3, 1, 0));
    }

    /// Parentheses that hold a token before the string are not the
    /// string's own: a parenthesis's value is read as its first named
    /// child that is no comment or `\`, and here that is the `ERROR`
    /// recovery leaves for a stray `:`. The `string` is still a bare
    /// string statement's — its statement holds one value — so its row
    /// is a comment row (#415), while the walk bills each parenthesis
    /// as code, and a bare run beside one is that code's. In source
    /// that parses cleanly every parenthesis around a bare string is
    /// the string's, so only this shape tells "the string's
    /// parenthesis" from "a parenthesis". CPython rejects both sources,
    /// so no tokenizer stream derives the values: they pin the recovery
    /// reading only (`docs/development/grammar_dispatch.md` §6).
    ///
    /// expected: `( :` (code), `"""doc""" \` (the string's comment row),
    /// the bare row, `)` (code). The run is on the string's line and
    /// joins a `)` that is not the string's, a token like any other, so
    /// it is code: `(4, 3, 1, 0)`. Stepping over that `)` as the
    /// string's own reads the run as the string's line, `(4, 2, 2, 0)`.
    ///
    /// expected: `( :` (code), `("""doc""" \` (code carrying the string's
    /// comment row), the bare row, `# c` (comment), `))` (code). The
    /// inner `(` is code before the string on its row, so the run is
    /// that code's whatever it joins: `(5, 4, 2, 0)`. Skipping the `(`
    /// as the string's own finds no code before the string — the `:` is
    /// on the row above — and the run joins the comment, `(5, 3, 3, 0)`.
    #[cfg(feature = "python")]
    #[test]
    fn python_bare_run_beside_a_parenthesis_that_is_not_the_strings_is_code() {
        for (source, expected) in [
            ("( :\n\"\"\"doc\"\"\" \\\n\\\n)\n", (4, 3, 1, 0)),
            ("( :\n(\"\"\"doc\"\"\" \\\n\\\n# c\n))\n", (5, 4, 2, 0)),
        ] {
            let ast = crate::test_support::parse_named(crate::LANG::Python, "foo.py", source);
            let root = ast.root_node();
            let errors = root.descendants_by_kind(&["ERROR"]);
            let strings = root.descendants_by_kind(&["string"]);
            assert_eq!(
                (errors.len(), strings.len()),
                (1, 1),
                "fixture drift: {source:?} must hold one `ERROR` and one `string`"
            );
            assert_eq!(
                errors[0].parent().map(|parent| parent.kind()),
                Some("parenthesized_expression"),
                "fixture drift: {source:?} must keep the `ERROR` inside the parentheses"
            );
            assert!(
                errors[0].end_byte() <= strings[0].start_byte(),
                "fixture drift: {source:?} must keep the `ERROR` before the string"
            );

            let loc = metrics_verbatim(
                crate::LANG::Python,
                source.as_bytes(),
                MetricsOptions::default().with_only(&[crate::Metric::Loc]),
            )
            .loc;
            assert_eq!(loc_rows(&loc), expected, "{source:?}");
        }
    }

    /// Two bare rows under two parents, `class_definition` and
    /// `function_definition`, each credited to the space it sits in.
    ///
    /// expected: `NAME NAME OP NEWLINE COMMENT NL INDENT NAME NAME OP NAME
    /// OP OP NEWLINE INDENT NAME NUMBER NEWLINE DEDENT DEDENT` — the
    /// class's bare row starts `# note`'s line, the method's continues
    /// into `return 1`. Pre-fix the unit and `C` read (6, 5, 1, 0) and `m`
    /// (3, 3, 0, 0).
    #[cfg(feature = "python")]
    #[test]
    fn python_bare_rows_under_two_parents_credit_their_spaces() {
        let source =
            b"class C:\n    \\\n    # note\n    def m(self):\n        \\\n        return 1\n";
        let unit = space_verbatim(
            crate::LANG::Python,
            source,
            MetricsOptions::default().with_only(&[crate::Metric::Loc]),
        );
        assert_eq!(loc_rows(&unit.metrics.loc), (6, 4, 2, 0), "unit");
        let class = &unit.spaces[0];
        assert_eq!(class.name.as_deref(), Some("C"));
        assert_eq!(loc_rows(&class.metrics.loc), (6, 4, 2, 0), "C");
        let method = &class.spaces[0];
        assert_eq!(method.name.as_deref(), Some("m"));
        assert_eq!(loc_rows(&method.metrics.loc), (3, 3, 0, 0), "m");
    }

    /// A bare row between two `def`s is a `module` child, so the file
    /// counts it and neither function does, as in the Bash twin above.
    ///
    /// expected: `… DEDENT NAME NAME …` — the bare row joins `def g():`,
    /// code, as before. Unchanged by #1819.
    #[cfg(feature = "python")]
    #[test]
    fn python_bare_continuation_row_between_functions_is_code() {
        let unit = space_verbatim(
            crate::LANG::Python,
            b"def f():\n    pass\n\\\ndef g():\n    pass\n",
            MetricsOptions::default().with_only(&[crate::Metric::Loc]),
        );
        assert_eq!(loc_rows(&unit.metrics.loc), (5, 5, 0, 0), "unit");
        assert_eq!(unit.spaces.len(), 2);
        for space in &unit.spaces {
            assert_eq!(
                loc_rows(&space.metrics.loc),
                (2, 2, 0, 0),
                "{:?}",
                space.name
            );
        }
    }

    /// #1821: the four spellings of a row the bare-row scan can credit,
    /// each ending in `\` + newline, `\` + CRLF, or a `\` or `\` + CR at
    /// EOF; and six that no clause matches. The predicate is a superset
    /// of the scan's row test — it does not look before the `\`, so a
    /// `\` + newline mid-row answers `true` and the scan decides — and
    /// only a subset would lose credits. `\` + space + newline is matched
    /// by neither: `RowShape::step` reads the space as `Other`, so the
    /// scan credits nothing there and skipping it changes no output. That
    /// `false` row documents the predicate's reach rather than guarding
    /// an output: a clause that matched it would scan a file for nothing
    /// and fail this row, but would be wasteful, not wrong.
    ///
    /// Perturbed clause by clause: dropping the LF clause fails its four
    /// `true` rows, the CRLF clause its one, the CR EOF clause its one,
    /// both EOF clauses the two EOF rows; a bare `[b'\\', ..]` fails
    /// every `false` row but the empty one.
    #[test]
    fn may_hold_bare_rows_matches_every_spelling_the_scan_credits() {
        for (code, expected) in [
            (&b"\\\n"[..], true),
            (b"\\\r\n", true),
            (b"x\n\\", true),
            (b"x\n\\\r", true),
            (b"a + \\\nb\n", true),
            // Leading padding before the `\`: the scan's own row shape.
            // Fails, with the two `true` rows around it, when the clause
            // is gated to a `\` at a row's start.
            (b"  \\\n", true),
            // A `\` + LF inside a comment (or a string) matches too: the
            // predicate is a superset by design, and the scan then runs
            // and decides the row as before. Fails with the row above.
            (b"// c \\\nint x;\n", true),
            (b"\\ \n", false),
            (b"a\\b\n", false),
            (b"\"a\\n\"\n", false),
            // `\` + CR + CRLF, and `\` + CR mid-file: the CR clause
            // reaches only EOF, and the CRLF clause needs the LF right
            // after the CR. Both fail, and only they, when the CR clause
            // is widened to `[b'\\', b'\r', ..]`.
            (b"a \\\r\r\nb\n", false),
            (b"a \\\rb\n", false),
            (b"", false),
        ] {
            assert_eq!(
                may_hold_bare_rows(code),
                expected,
                "{:?}",
                String::from_utf8_lossy(code)
            );
        }
    }

    /// The row test the gap scan and the C-family index share
    /// (`RowShape`): a row is bare when it holds optional padding, one `\`
    /// and an optional CR, the `[ \t\v\f]* \ \r?` whose spellings
    /// `may_hold_bare_rows` admits. Each row is given without its newline.
    ///
    /// Stepped directly. Through `loc` the padding test shows only where
    /// a gap holds bytes that are no padding: a lone CR before the `\`, or
    /// text an error recovery leaves in no node. Both rows read blank
    /// today, which no fixture here endorses. Reading any byte before the
    /// `\` as padding fails the three rows that hold code before it.
    #[test]
    fn row_shape_is_bare_for_padding_and_one_backslash_alone() {
        for (row, bare) in [
            (&b"\\"[..], true),
            (b"  \\", true),
            (b"\t\x0b\x0c\\", true),
            (b"\\\r", true),
            (b" \\\r", true),
            // Code before the `\`: a continued row, not a bare one.
            (b"x \\", false),
            (b"int x = 1 + \\", false),
            (b"x \\\r", false),
            // No `\`, more than one, or one that does not end the row.
            (b"", false),
            (b"  ", false),
            (b"\\\\", false),
            (b"\\ ", false),
            (b"\\x", false),
            (b"\\\r\r", false),
        ] {
            let shape = row
                .iter()
                .fold(RowShape::default(), |shape, &byte| shape.step(byte));
            assert_eq!(shape.is_bare(), bare, "{:?}", String::from_utf8_lossy(row));
        }
    }

    /// A no-`\` fixture and its twin holding one bare row, per grammar
    /// with a `Loc::bare_rows` policy: the first skips the
    /// scan (no `bare_row_scans` recorded) and the second runs it, and
    /// each reads the rows it did before #1821. The deltas are read on
    /// this thread, which is the counter's.
    #[cfg(any(
        feature = "bash",
        feature = "c",
        feature = "cpp",
        feature = "elixir",
        feature = "irules",
        feature = "mozcpp",
        feature = "objc",
        feature = "ruby",
        feature = "tcl"
    ))]
    #[track_caller]
    fn assert_bare_row_scan_skipped_or_run(
        lang: crate::LANG,
        source: &[u8],
        expected: LocRows,
        scanned: bool,
    ) {
        let before = bare_row_scans::observed();
        let loc = metrics_verbatim(
            lang,
            source,
            MetricsOptions::default().with_only(&[crate::Metric::Loc]),
        )
        .loc;
        let scans = bare_row_scans::observed().saturating_sub(before);
        let text = String::from_utf8_lossy(source);
        assert_eq!(loc_rows(&loc), expected, "{lang:?} {text:?}");
        assert_eq!(
            scans > 0,
            scanned,
            "{lang:?} {text:?}: {scans} bare-row scans, expected {}",
            if scanned { "some" } else { "none" }
        );
    }

    /// #1821: every grammar that runs the scan skips it on a file with no
    /// `\` row and still runs it on the twin with one, with the same rows
    /// either way (measured on `d080ba7a`, before the exit, with the
    /// library's verbatim path). The exit changes no output by design,
    /// so the plain fixture's rows are a control and only its count
    /// guards the exit; the bare twin's `(3, 3, 0, 0)` is the scan's
    /// credit of the `\` row, `(3, 2, 0, 1)` without it in all nine.
    ///
    /// Perturbations (`utils/perturb.py`, `--workspace --no-fail-fast`):
    /// seeding `false` unconditionally fails the bare twins here, every
    /// bare-row table row whose third element is non-zero, the nested
    /// tests, the EOF test below and the bench's
    /// `bare_row_probes_read_their_bare_rows` — and no Python row, whose
    /// arm never calls the scan; dropping the `\` + CRLF clause fails
    /// only the CRLF rows of the Bash, C-family, Ruby and Elixir tables
    /// (Tcl's and iRules' CRLF rows lex the bare row as a word, #1802);
    /// dropping both EOF clauses fails Tcl's EOF row by value and the
    /// EOF test below by count; dropping the `\` + CR EOF clause alone
    /// fails only that test's `+CR` row.
    #[cfg(any(
        feature = "bash",
        feature = "c",
        feature = "cpp",
        feature = "elixir",
        feature = "irules",
        feature = "mozcpp",
        feature = "objc",
        feature = "ruby",
        feature = "tcl"
    ))]
    #[test]
    fn a_file_with_no_backslash_row_skips_the_bare_row_scan() {
        let rows: &[(crate::LANG, &[u8], &[u8])] = &[
            #[cfg(feature = "bash")]
            (
                crate::LANG::Bash,
                b"echo a\necho b\n",
                b"echo a | \\\n\\\n  grep b\n",
            ),
            #[cfg(feature = "tcl")]
            (
                crate::LANG::Tcl,
                b"puts a\nputs b\n",
                b"puts [list a \\\n\\\n  b]\n",
            ),
            #[cfg(feature = "irules")]
            (
                crate::LANG::Irules,
                b"set a 1\nset b 2\n",
                b"set a [list a \\\n\\\n  b]\n",
            ),
            #[cfg(feature = "c")]
            (
                crate::LANG::C,
                b"int x = 1 +\n2;\n",
                b"int x = 1 + \\\n\\\n2;\n",
            ),
            #[cfg(feature = "cpp")]
            (
                crate::LANG::Cpp,
                b"int x = 1 +\n2;\n",
                b"int x = 1 + \\\n\\\n2;\n",
            ),
            #[cfg(feature = "mozcpp")]
            (
                crate::LANG::Mozcpp,
                b"int x = 1 +\n2;\n",
                b"int x = 1 + \\\n\\\n2;\n",
            ),
            #[cfg(feature = "objc")]
            (
                crate::LANG::Objc,
                b"int x = 1 +\n2;\n",
                b"int x = 1 + \\\n\\\n2;\n",
            ),
            #[cfg(feature = "ruby")]
            (
                crate::LANG::Ruby,
                b"x = 1\ny = 2\n",
                b"x = 1 + \\\n\\\n  2\n",
            ),
            #[cfg(feature = "elixir")]
            (
                crate::LANG::Elixir,
                b"x = 1\ny = 2\n",
                b"x = 1 + \\\n\\\n  2\n",
            ),
        ];
        crate::test_support::assert_fixtures_present(rows);
        for &(lang, plain, bare) in rows {
            assert_bare_row_scan_skipped_or_run(lang, plain, (2, 2, 0, 0), false);
            assert_bare_row_scan_skipped_or_run(lang, bare, (3, 3, 0, 0), true);
        }
    }

    /// #1821: a `\` or `\` + CR ending the file with no newline is the
    /// one row only the root's trailing padding reaches, and the
    /// predicate's two EOF clauses are what keep its scan running. C's
    /// grammar emits an `ERROR` holding the `\` there, so the catch-all
    /// already credits the row and the rows are `(2, 2, 0, 0)` with or
    /// without the scan (measured on `d080ba7a` through the verbatim
    /// path; the CLI's reader appends a newline and reads the row blank):
    /// only the count tells the exit from the scan. Tcl's bare `\` at EOF
    /// is credited by the scan alone, so seeding `false` moves its value
    /// to `(2, 1, 0, 1)` and the row discriminates by value too; with a
    /// CR the Tcl grammar lexes `\` + CR as an escaped character, a word
    /// (#1802), so that spelling is C's alone here. The control holds a `\n`
    /// escape inside a string, which no clause matches, so its scan is
    /// skipped and the rows are the same either way.
    #[cfg(any(feature = "c", feature = "tcl"))]
    #[test]
    fn a_backslash_ending_the_file_keeps_the_bare_row_scan() {
        let rows: &[(crate::LANG, &[u8], LocRows, bool)] = &[
            #[cfg(feature = "c")]
            (crate::LANG::C, b"int x;\n\\", (2, 2, 0, 0), true),
            #[cfg(feature = "c")]
            (crate::LANG::C, b"int x;\n\\\r", (2, 2, 0, 0), true),
            #[cfg(feature = "tcl")]
            (crate::LANG::Tcl, b"puts a\n\\", (2, 2, 0, 0), true),
            // Control: a `\n` escape in a string literal.
            #[cfg(feature = "c")]
            (
                crate::LANG::C,
                b"const char *s = \"a\\n\";\nint y;\n",
                (2, 2, 0, 0),
                false,
            ),
        ];
        crate::test_support::assert_fixtures_present(rows);
        for &(lang, source, expected, scanned) in rows {
            assert_bare_row_scan_skipped_or_run(lang, source, expected, scanned);
        }
    }

    /// #1821: an unselected `loc` stays at `Stats::default()`, the
    /// contract `MetricsOptions::with_only` states, so the walk must not
    /// write the bare-row hint when `loc` is off. The fixture holds a bare
    /// row, so `may_hold_bare_rows` would answer `true` here and a seed
    /// taken from it alone would agree with the default; the file's
    /// twin with *no* `\` is the one where an unconditional seed writes
    /// `false` and the typed `==` fails. Perturbation: seeding
    /// `may_hold_bare_rows(code)` with no selection test fails only this
    /// test.
    #[cfg(feature = "c")]
    #[test]
    fn an_unselected_loc_keeps_its_default_bare_row_hint() {
        for source in [&b"int x = 1 + \\\n\\\n2;\n"[..], b"int x = 1 +\n2;\n"] {
            let metrics = metrics_verbatim(
                crate::LANG::C,
                source,
                MetricsOptions::default().with_only(&[crate::Metric::Cyclomatic]),
            );
            assert!(
                metrics.cyclomatic.cyclomatic_sum() > 0,
                "the selected metric was computed"
            );
            assert!(
                metrics.loc == Stats::default(),
                "{:?}: unselected loc moved off Default",
                String::from_utf8_lossy(source)
            );
        }
    }

    /// #1863: whether code precedes a parenthesis on its logical line is
    /// read at the nearest level that answers, and each level is read
    /// once per walk. Two shapes, because each of the two ways to get it
    /// wrong is linear on one of them:
    ///
    /// - `nested`: a docstring `n` parentheses deep, each opening with a
    ///   bare `\` run. No level has a token before its node, so the
    ///   question defers from every parenthesis to the root. A climb per
    ///   parenthesis reads `j + 3` levels from the one `j` deep.
    /// - `block`: `n` parenthesised strings in an `if` block behind `n`
    ///   comments. Each statement's own level answers. A fold of the
    ///   answer down the chain reads the block's level too, for every
    ///   statement, and that level is a scan of the `n` comments.
    ///
    /// The rows cannot see either: every reading answers the same, so
    /// the comment rows are the same rows, and only the count of levels
    /// read tells the three apart.
    #[cfg(feature = "python")]
    #[test]
    fn python_code_before_a_parenthesis_reads_each_level_once() {
        let n = 40;
        let nested = format!(
            "{}\"\"\"doc\"\"\"\n{}\nx = 1\n",
            "(\n\\\n# c\n".repeat(n),
            ")".repeat(n)
        );
        let block = format!(
            "if x:\n{}{}",
            "    # c\n".repeat(n),
            "    (\"s\"\n\\\n)\n".repeat(n)
        );
        let read = |source: &str| {
            let before = python::python_line_levels_read::observed();
            let loc = metrics_verbatim(
                crate::LANG::Python,
                source.as_bytes(),
                MetricsOptions::default().with_only(&[crate::Metric::Loc]),
            )
            .loc;
            (
                loc.cloc(),
                python::python_line_levels_read::observed() - before,
            )
        };
        let (nested_cloc, nested_read) = read(&nested);
        let (block_cloc, block_read) = read(&block);
        // expected: per level the `(` row, the bare row and the comment
        // row, then the string's row and the row of `)`; and a row per
        // comment plus three per string.
        assert_eq!((nested_cloc, block_cloc), (3 * n as u64 + 2, 4 * n as u64));
        // expected: each parenthesis is asked once, by its run. `nested`
        // has `n + 2` levels, the parentheses, the statement and the
        // module: a run reads its parenthesis and meets the answer the
        // run outside it left on the levels above, and the outermost
        // reads all three of its own. `block` has `2n + 1`, the
        // parentheses, their statements and the block: a run reads its
        // parenthesis and its statement, which answers, and the first
        // statement has none before it and reads the block. The climb
        // reads `j + 3` levels from the parenthesis `j` deep on
        // `nested`, 900 in all, and the same 81 on `block`; the fold
        // read 120 and 122. `make chain-audit` runs the climb beside
        // every ask, so there each count is the two together.
        let audited = usize::from(cfg!(chain_audit));
        assert_eq!(
            (nested_read, block_read),
            (
                n + 2 + audited * (n * (n + 5) / 2),
                (1 + audited) * (2 * n + 1)
            )
        );
    }

    /// #1818: the C-family bare-row index is built exactly once per
    /// walk, and only where the walk can use it. The output cannot tell
    /// one build from one per node — each build answers the same — so
    /// the count is what pins it, read on this thread, which is the
    /// counter's. Rows: a C file with a bare row under `loc` builds one;
    /// under `mi` alone too, since `mi` resolves to `loc`; the same file
    /// under `cyclomatic` alone, a C file with no `\` row (the #1821
    /// hint), and a Ruby file with one (`Gap` policy) build none; two
    /// walks of one file build two, so no state outlives a walk.
    ///
    /// Perturbations: building the index per node in
    /// `credit_bare_continuation_rows` fails the first row (hundreds for
    /// one); dropping the `bare_rows_possible` gate in `BareRows::for_walk`
    /// fails the no-`\` row; dropping the `selected.contains(Loc)` gate
    /// in `metrics_inner` fails the `cyclomatic` row.
    #[cfg(all(feature = "c", feature = "ruby"))]
    #[test]
    fn c_family_bare_row_index_is_built_once_per_walk() {
        use crate::Metric;
        let bare: &[u8] = b"/* a */ \\\n/* b */ \\\n\\\n\nint z;\n";
        let plain: &[u8] = b"/* a */\nint z;\n";
        let builds = |lang: crate::LANG, source: &[u8], only: &[Metric], walks: usize| {
            let before = continuation::bare_row_indexes_built::observed();
            for _ in 0..walks {
                let _ = metrics_verbatim(lang, source, MetricsOptions::default().with_only(only));
            }
            continuation::bare_row_indexes_built::observed() - before
        };
        assert_eq!(builds(crate::LANG::C, bare, &[Metric::Loc], 1), 1, "C, loc");
        assert_eq!(
            builds(crate::LANG::C, bare, &[Metric::Mi], 1),
            1,
            "C, mi resolves to loc"
        );
        assert_eq!(
            builds(crate::LANG::C, bare, &[Metric::Cyclomatic], 1),
            0,
            "C, loc off"
        );
        assert_eq!(
            builds(crate::LANG::C, plain, &[Metric::Loc], 1),
            0,
            "C, no bare row"
        );
        assert_eq!(
            builds(
                crate::LANG::Ruby,
                b"x = 1 + \\\n\\\n  2\n",
                &[Metric::Loc],
                1
            ),
            0,
            "Ruby, gap policy"
        );
        assert_eq!(
            builds(crate::LANG::C, bare, &[Metric::Loc], 2),
            2,
            "two walks, two builds"
        );
    }

    /// The index closes the file's last row when no newline does: a bare
    /// `\` ending the file is a row of it, and one the scan credits where
    /// the root's trailing padding holds it.
    ///
    /// Read from the index itself, since no `loc` value shows the row
    /// missing: the grammars hold a `\` ending the file in an `ERROR`
    /// token, which the scan never asks about, and for the `\` + CR
    /// spelling, which they leave in padding, the scan's own reading
    /// answers code as the index does.
    ///
    /// expected: `int x;` / `\` — row 0 is not bare; row 1 is, and its `\`
    /// splices nothing, a stray token, so its line holds code. The same
    /// with a CR after it. With the newline, the control, the `\` is
    /// spliced and the line it starts holds nothing: blank, and the file
    /// has no row 2.
    #[cfg(feature = "c")]
    #[test]
    fn c_family_bare_row_index_closes_a_last_row_with_no_newline() {
        let classes = |source: &[u8]| {
            let ast = crate::Ast::parse(crate::Source::new(crate::LANG::C, source))
                .expect("the c feature is enabled");
            let index = continuation::BareRowIndex::build(
                &ast.root_node(),
                source,
                crate::roles::c::comment::lists_kind,
            );
            [0, 1, 2].map(|row| match index.class(row) {
                None => "not bare",
                Some(BareRow::Code) => "code",
                Some(BareRow::Comment) => "comment",
                Some(BareRow::Blank) => "blank",
            })
        };
        assert_eq!(classes(b"int x;\n\\"), ["not bare", "code", "not bare"]);
        assert_eq!(classes(b"int x;\n\\\r"), ["not bare", "code", "not bare"]);
        assert_eq!(classes(b"int x;\n\\\n"), ["not bare", "blank", "not bare"]);
    }

    /// The orphan `heredoc_body` — the shape that makes routing the
    /// wrapper an *addition* rather than a replacement.
    ///
    /// `node-types.json` lists `heredoc_body` only as a child of
    /// `heredoc_redirect`, which describes the well-formed grammar and
    /// says nothing about error recovery. A single-line compound
    /// carrying a heredoc parses to an `{ERROR}` root whose direct child
    /// is the body, with no wrapper anywhere — so an arm keyed on the
    /// wrapper alone leaves that node to the leaf-gated catch-all, which
    /// credits only its start row, and the terminator row falls to
    /// `blank`. That is #1412's own symptom.
    ///
    /// Every input here is valid, executable Bash. Measured: each
    /// reported `blank 1` while the body kinds were dropped from the arm
    /// and `blank 0` both before and after.
    #[cfg(feature = "bash")]
    #[test]
    fn bash_heredoc_body_without_a_wrapper_still_credits_every_row() {
        // Three rows each: the compound, the body, the terminator. All
        // code, none blank — the same answer the well-formed spellings
        // give above.
        for source in [
            &b"f() { cat <<EOT; }\nbody\nEOT\n"[..],
            &b"if true; then cat <<EOT; fi\nx\nEOT\n"[..],
            &b"for i in 1; do cat <<EOT; done\nx\nEOT\n"[..],
        ] {
            let loc = bash_loc_verbatim(source);
            let text = String::from_utf8_lossy(source);
            assert_eq!(loc.sloc(), 3, "sloc for {text:?}");
            assert_eq!(loc.ploc(), 3, "ploc for {text:?}");
            assert_eq!(loc.cloc(), 0, "cloc for {text:?}");
            assert_eq!(
                loc.blank(),
                0,
                "the terminator row of a wrapper-less heredoc body is code, not blank, for {text:?}"
            );
        }
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_literal_that_owns_its_opening_row_still_credits_it() {
        // The other branch of `add_multiline_string_ploc`'s parent gate,
        // and the one every fixture above misses: each of those writes the
        // literal after `s=`, so the opening row is already PLOC and the
        // gate's *skip* path is harmless. Here the literal is the only
        // thing on its row.
        //
        // Bash is the language where that distinction bites. The helper
        // skips the opening row when the parent starts on it, which is safe
        // only where the catch-all credits every node's start row — and
        // Bash's is leaf-gated, so `command` / `command_name` contribute
        // nothing and a childless `raw_string` is the sole node covering
        // its own row. Routing it through the helper alone reported
        // `ploc 0, blank 1` for a one-line file.

        // expected: one row, one code row, nothing blank. `'ls'` parses as
        // `command → command_name → raw_string`, none of whose ancestors
        // reaches PLOC.
        check_metrics::<BashParser>("'ls'", "foo.sh", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });

        // expected: the same for an `ansi_c_string`, the other childless
        // single-row literal.
        check_metrics::<BashParser>("$'ls'", "foo.sh", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });

        // expected: 3 rows — `f() {`, `  'ls'`, `}` — all code. The literal
        // sits inside a function body, so a lost row shows as blank 1
        // rather than as an empty file.
        check_metrics::<BashParser>("f() {\n  'ls'\n}", "foo.sh", |metric| {
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });

        // expected: 2 rows — `# c` (comment-only) and `'ls'` (code). This
        // also covers the `check_comment_ends_on_code_line` call the gate
        // skipped along with the row: cloc stays 1 and blank stays 0.
        check_metrics::<BashParser>("# c\n'ls'", "foo.sh", |metric| {
            assert_eq!(metric.loc.sloc(), 2);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.cloc(), 1);
            assert_eq!(metric.loc.blank(), 0);
        });

        // expected: 2 rows of a multi-row raw string that is the whole
        // command — `'a` and `b'`. Both code. Before #1260 this reported
        // `ploc 1` (the opening row only); the gate alone would have
        // reported `ploc 1` again, having traded the opening row for the
        // closing one.
        check_metrics::<BashParser>("'a\nb'", "foo.sh", |metric| {
            assert_eq!(metric.loc.sloc(), 2);
            assert_eq!(metric.loc.ploc(), 2);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    #[cfg(all(feature = "bash", feature = "tcl"))]
    #[test]
    fn a_multiline_literal_credits_no_row_past_its_own_span() {
        // The #1260 arms insert a *range* of rows, so the row after the
        // literal is the boundary worth pinning: an off-by-one in the range
        // end, or a literal node whose span is read one row too wide, would
        // pull the following comment row into PLOC. Each fixture puts a
        // comment-only row immediately after a closed literal, so that row
        // must stay comment-only.

        // expected: 7 rows — `cat <<A`, `a1`, `A`, `# note`, `cat <<B`,
        // `b1`, `B`. Six are code and row 4 is comment-only: ploc 6,
        // cloc 1, blank 0. Two heredocs, so the row is bracketed on both
        // sides by a literal.
        check_metrics::<BashParser>(
            "cat <<A\na1\nA\n# note\ncat <<B\nb1\nB",
            "foo.sh",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.cloc(), 1);
                assert_eq!(metric.loc.blank(), 0);
            },
        );

        // expected: 4 rows — `set a "x`, `y"`, `# note`, `set b 1` — with
        // row 3 comment-only: ploc 3, cloc 1, blank 0.
        check_metrics::<TclParser>("set a \"x\ny\"\n# note\nset b 1", "foo.tcl", |metric| {
            assert_eq!(metric.loc.sloc(), 4);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.cloc(), 1);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_blank() {
        check_metrics::<KotlinParser>(
            "fun f(): Int {

            val x = 1

            return x
        }",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 2);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_cloc() {
        check_metrics::<KotlinParser>(
            "// header comment
        /* block
           comment */
        fun f(): Int {
            return 42 // inline
        }",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 4);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_no_zero_blank() {
        // Checks that the blank metric is not equal to 0 when there are some
        // comments next to code lines. Mirrors rust_no_zero_blank.
        check_metrics::<KotlinParser>(
            "fun connectToUpdateServer() {
              val pool = 0

              val updateServer = -42
              val isConnected = false
              val currTry = 0
              val numRetries = 10  // Number of IPC connection retries before
                                    // giving up.
              val numTries = 20    // Number of IPC connection tries before
                                    // giving up.
            }",
            "foo.kt",
            |metric| {
                // Anchor the headline integer values; in particular
                // `blank() > 0` is the contract this test's name advertises.
                assert_eq!(metric.loc.sloc(), 11);
                assert_eq!(metric.loc.ploc(), 8);
                assert_eq!(metric.loc.cloc(), 4);
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 11,
                  "ploc": 8,
                  "lloc": 6,
                  "cloc": 4,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 5.5,
                  "ploc_average": 4.0,
                  "lloc_average": 3.0,
                  "cloc_average": 2.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 11,
                  "sloc_max": 11,
                  "cloc_min": 4,
                  "cloc_max": 4,
                  "ploc_min": 8,
                  "ploc_max": 8,
                  "lloc_min": 6,
                  "lloc_max": 6,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_blank_zero_sanity() {
        // Sanity: when the source has no blank lines, blank() must be 0.
        // Preserves the no-blank coverage previously held by
        // kotlin_loc_no_zero_blank before it was rewritten to assert the
        // positive case its name advertises.
        check_metrics::<KotlinParser>(
            "fun f(): Int {
            val x = 1 // x
            val y = 2 // y
            return x + y
        }",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_if_lloc() {
        check_metrics::<KotlinParser>(
            "fun classify(n: Int): String {
            if (n > 0) {
                return \"positive\"
            } else if (n < 0) {
                return \"negative\"
            }
            return \"zero\"
        }",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 8);
                assert_eq!(metric.loc.ploc(), 8);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_for_lloc() {
        check_metrics::<KotlinParser>(
            "fun sum(n: Int): Int {
            var s = 0
            for (i in 1..n) {
                s += i
            }
            return s
        }",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_when_lloc() {
        check_metrics::<KotlinParser>(
            "fun describe(x: Int): String {
            return when (x) {
                1 -> \"one\"
                2 -> \"two\"
                else -> \"other\"
            }
        }",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_lambda_lloc() {
        check_metrics::<KotlinParser>(
            "fun f(list: List<Int>): List<Int> {
            return list.filter { it > 0 }
                       .map { it * 2 }
        }",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_class_loc() {
        check_metrics::<KotlinParser>(
            "class Counter {
            private var count = 0
            fun increment() { count++ }
            fun get(): Int = count
        }",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_multiple_functions_loc() {
        check_metrics::<KotlinParser>(
            "fun f(): Int {
            return 1
        }
        fun g(): Int {
            return 2
        }",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_loc_while_lloc() {
        check_metrics::<KotlinParser>(
            "fun countdown(n: Int) {
            var i = n
            while (i > 0) {
                println(i)
                i--
            }
        }",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_blank() {
        check_metrics::<TypescriptParser>(
            "function f(): void {

            const x = 1;

        }",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 2);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_cloc() {
        check_metrics::<TypescriptParser>(
            "// header
        /* block
           comment */
        function f(): number {
            return 42; // inline
        }",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 4);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_no_zero_blank() {
        // Blank line interleaved with code that carries trailing comments —
        // stresses the `blank = sloc - (ploc ∪ cloc lines)` union math.
        check_metrics::<TypescriptParser>(
            "function f(): void {
  const a = 1;

  const b = 2; // trailing
  const c = 3; // trailing
}",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_if_lloc() {
        check_metrics::<TypescriptParser>(
            "function classify(n: number): string {
            if (n > 0) {
                return 'positive';
            } else {
                return 'non-positive';
            }
        }",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_for_lloc() {
        check_metrics::<TypescriptParser>(
            "function sum(n: number): number {
            let s = 0;
            for (let i = 0; i < n; i++) {
                s += i;
            }
            return s;
        }",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_while_lloc() {
        check_metrics::<TypescriptParser>(
            "function countdown(n: number): void {
            let i = n;
            while (i > 0) {
                console.log(i);
                i--;
            }
        }",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_switch_lloc() {
        check_metrics::<TypescriptParser>(
            "function describe(x: number): string {
            switch (x) {
                case 1: return 'one';
                case 2: return 'two';
                default: return 'other';
            }
        }",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_class_loc() {
        check_metrics::<TypescriptParser>(
            "class Counter {
            private count: number = 0;
            increment(): void { this.count++; }
            get(): number { return this.count; }
        }",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_arrow_function_loc() {
        check_metrics::<TypescriptParser>(
            "const add = (a: number, b: number): number => a + b;
        const greet = (name: string): string => {
            return `Hello, ${name}`;
        };",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_interface_loc() {
        check_metrics::<TypescriptParser>(
            "interface Shape {
            area(): number;
            perimeter(): number;
        }
        function describe(s: Shape): string {
            return `area=${s.area()}`;
        }",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_multiple_functions_loc() {
        check_metrics::<TypescriptParser>(
            "function f(): number {
            return 1;
        }
        function g(): number {
            return 2;
        }
        function h(): number {
            return 3;
        }",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 9);
                assert_eq!(metric.loc.ploc(), 9);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_try_catch_lloc() {
        check_metrics::<TypescriptParser>(
            "function safe(x: number): number {
            try {
                return 1 / x;
            } catch (e) {
                return 0;
            }
        }",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_nested_functions_loc() {
        check_metrics::<TypescriptParser>(
            "function outer(x: number): number {
            function inner(y: number): number {
                return y * 2;
            }
            return inner(x) + 1;
        }",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_generic_function_loc() {
        check_metrics::<TypescriptParser>(
            "function identity<T>(value: T): T {
            return value;
        }
        function first<T>(arr: T[]): T | undefined {
            return arr[0];
        }",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    /// TypeScript's row of
    /// `multiline_string_ploc_consistent_across_languages` (#778): a
    /// template string's interior row is code. Its `string_fragment` is
    /// one node from the opening backtick to the closing one, so no node
    /// starts on the interior row and only the `template_string` arm
    /// credits it. The middle row is empty, as in that table.
    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_template_string_interior_rows_are_ploc() {
        check_metrics::<TypescriptParser>("const s = `line1\n\nline3`;", "foo.ts", |metric| {
            // expected: three rows — the opening backtick's, the empty
            // interior one and the closing backtick's — all code. Left
            // to the catch-all, the literal credits its opening row
            // alone and the interior row reads blank: ploc 2, blank 1.
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_blank() {
        check_metrics::<TsxParser>(
            "function f(): void {

            const x = 1;

        }",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 2);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_cloc() {
        check_metrics::<TsxParser>(
            "// header
        /* block
           comment */
        function f(): number {
            return 42; // inline
        }",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 4);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_no_zero_blank() {
        // Blank line interleaved with code that carries trailing comments —
        // stresses the `blank = sloc - (ploc ∪ cloc lines)` union math.
        check_metrics::<TsxParser>(
            "function f(): void {
  const a = 1;

  const b = 2; // trailing
  const c = 3; // trailing
}",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_if_lloc() {
        check_metrics::<TsxParser>(
            "function classify(n: number): string {
            if (n > 0) {
                return 'positive';
            } else {
                return 'non-positive';
            }
        }",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_for_lloc() {
        check_metrics::<TsxParser>(
            "function sum(n: number): number {
            let s = 0;
            for (let i = 0; i < n; i++) {
                s += i;
            }
            return s;
        }",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_while_lloc() {
        check_metrics::<TsxParser>(
            "function countdown(n: number): void {
            let i = n;
            while (i > 0) {
                console.log(i);
                i--;
            }
        }",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_switch_lloc() {
        check_metrics::<TsxParser>(
            "function describe(x: number): string {
            switch (x) {
                case 1: return 'one';
                case 2: return 'two';
                default: return 'other';
            }
        }",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_class_loc() {
        check_metrics::<TsxParser>(
            "class Counter {
            private count: number = 0;
            increment(): void { this.count++; }
            get(): number { return this.count; }
        }",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_arrow_function_loc() {
        check_metrics::<TsxParser>(
            "const add = (a: number, b: number): number => a + b;
        const greet = (name: string): string => {
            return `Hello, ${name}`;
        };",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_multiple_functions_loc() {
        check_metrics::<TsxParser>(
            "function f(): number {
            return 1;
        }
        function g(): number {
            return 2;
        }
        function h(): number {
            return 3;
        }",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 9);
                assert_eq!(metric.loc.ploc(), 9);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_try_catch_lloc() {
        check_metrics::<TsxParser>(
            "function safe(x: number): number {
            try {
                return 1 / x;
            } catch (e) {
                return 0;
            }
        }",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_nested_functions_loc() {
        check_metrics::<TsxParser>(
            "function outer(x: number): number {
            function inner(y: number): number {
                return y * 2;
            }
            return inner(x) + 1;
        }",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_interface_loc() {
        check_metrics::<TsxParser>(
            "interface Shape {
            area(): number;
            perimeter(): number;
        }
        function describe(s: Shape): string {
            return `area=${s.area()}`;
        }",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_generic_function_loc() {
        check_metrics::<TsxParser>(
            "function identity<T>(value: T): T {
            return value;
        }
        function first<T>(arr: T[]): T | undefined {
            return arr[0];
        }",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    /// TSX's row of `multiline_string_ploc_consistent_across_languages`
    /// (#778), the twin of
    /// `typescript_template_string_interior_rows_are_ploc`: TSX carries
    /// its own copy of the `template_string` arm, which only a `.tsx`
    /// source routes to.
    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_template_string_interior_rows_are_ploc() {
        check_metrics::<TsxParser>("const s = `line1\n\nline3`;", "foo.tsx", |metric| {
            // expected: three rows — the opening backtick's, the empty
            // interior one and the closing backtick's — all code. Left
            // to the catch-all, the literal credits its opening row
            // alone and the interior row reads blank: ploc 2, blank 1.
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_blank() {
        check_metrics::<PhpParser>(
            "<?php

$a = 1;

$b = 2;

",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 2);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_no_zero_blank() {
        // Blank line interleaved with code that carries trailing comments —
        // stresses the `blank = sloc - (ploc ∪ cloc lines)` union math.
        check_metrics::<PhpParser>(
            "<?php
$a = 1;

$b = 2; // trailing
$c = 3; // trailing
",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_cloc_double_slash() {
        check_metrics::<PhpParser>(
            "<?php
// first
// second
$a = 1; // trailing",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 3);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_cloc_hash() {
        check_metrics::<PhpParser>(
            "<?php
# first
# second
$a = 1;",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_cloc_block() {
        check_metrics::<PhpParser>(
            "<?php
/*
 * block
 * comment
 */
$a = 1;",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 4);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_lloc() {
        // Three statements: assignment, if (with body), echo.
        check_metrics::<PhpParser>(
            "<?php
$a = 1;
if ($a > 0) {
    echo $a;
}",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_no_parenthesized_expression_lloc() {
        // Parenthesized expression should not add an extra LLOC over the
        // surrounding expression_statement.
        check_metrics::<PhpParser>(
            "<?php
$a = (1 + 2);",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 2);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_no_compound_statement_lloc() {
        // Block wrappers (`{ … }`) are not LLOC themselves.
        check_metrics::<PhpParser>(
            "<?php
function f(): void {
    $a = 1;
}",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_no_colon_block_lloc() {
        // Alternative syntax (`if: … endif;`) uses ColonBlock instead of
        // CompoundStatement; it is also not LLOC.
        check_metrics::<PhpParser>(
            "<?php
if (true):
    $a = 1;
endif;",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_no_else_clause_lloc() {
        // ElseClause and ElseIfClause are sub-parts of IfStatement.
        check_metrics::<PhpParser>(
            "<?php
if ($x) {
    $a = 1;
} elseif ($y) {
    $a = 2;
} else {
    $a = 3;
}",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 8);
                assert_eq!(metric.loc.ploc(), 8);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_no_case_statement_lloc() {
        // CaseStatement / DefaultStatement are switch arms, not separate
        // statements.
        check_metrics::<PhpParser>(
            "<?php
switch ($x) {
    case 1:
        $a = 1;
        break;
    case 2:
        $a = 2;
        break;
    default:
        $a = 0;
}",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 11);
                assert_eq!(metric.loc.ploc(), 11);
                assert_eq!(metric.loc.lloc(), 6);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_no_match_arm_lloc() {
        // MatchConditionalExpression / MatchDefaultExpression are arms;
        // only the surrounding expression_statement counts.
        check_metrics::<PhpParser>(
            "<?php
$a = match ($x) {
    1 => 'one',
    2 => 'two',
    default => 'other',
};",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_no_throw_in_expression_lloc() {
        // PHP 8 `throw` as expression: only the surrounding statement
        // counts (the `??` in this example), not the throw_expression.
        check_metrics::<PhpParser>(
            "<?php
$x = $y ?? throw new \\Exception('nope');",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 2);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_no_closure_in_assignment_lloc() {
        // Anonymous function as RHS does not add an LLOC; only the
        // expression_statement counts. The closure body's statements are
        // counted in its own FuncSpace.
        check_metrics::<PhpParser>(
            "<?php
$f = function (): int {
    return 42;
};",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_for_lloc() {
        // The for_statement contributes 1 LLOC; init/cond/update are NOT
        // separate statements in PHP's grammar.
        check_metrics::<PhpParser>(
            "<?php
for ($i = 0; $i < 10; $i++) {
    echo $i;
}",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_foreach_lloc() {
        check_metrics::<PhpParser>(
            "<?php
foreach ($items as $k => $v) {
    echo $v;
}",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_try_lloc() {
        check_metrics::<PhpParser>(
            "<?php
try {
    $a = 1;
} catch (\\Exception $e) {
    $a = 0;
} finally {
    $b = 2;
}",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 8);
                assert_eq!(metric.loc.ploc(), 8);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_class_loc() {
        check_metrics::<PhpParser>(
            "<?php
class A {
    public int $x = 0;
    private const Y = 1;
    public function f(): int {
        return $this->x;
    }
}",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 8);
                assert_eq!(metric.loc.ploc(), 8);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_namespace_use_lloc() {
        check_metrics::<PhpParser>(
            "<?php
namespace App;
use App\\Foo;
use App\\Bar;
$a = 1;",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_general_loc() {
        check_metrics::<PhpParser>(
            "<?php
// header
namespace App;
use App\\Foo;

class Bar {
    public int $n = 0;

    public function add(int $x): int {
        if ($x > 0) {
            return $this->n + $x;
        }
        return $this->n;
    }
}",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 15);
                assert_eq!(metric.loc.ploc(), 12);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 1);
                assert_eq!(metric.loc.blank(), 2);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_match_in_expression_lloc() {
        // Match inside another expression (e.g. assignment RHS) — the
        // outer expression_statement counts, the inner match arms do not.
        check_metrics::<PhpParser>(
            "<?php
$y = 10 + match ($x) { 1 => 2, default => 0 };",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 2);
                assert_eq!(metric.loc.ploc(), 2);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_html_island_ploc() {
        // Embedded HTML between PHP tags ("text interpolation"). HTML
        // rows must contribute to PLOC (they are not blank and not a
        // PHP comment); this test locks that behavior so a future
        // grammar bump or impl tweak that excludes `text` nodes from
        // the default PLOC branch is caught.
        check_metrics::<PhpParser>(
            "<?php if ($cond): ?>
<div>hello</div>
<p>world</p>
<?php endif; ?>",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_short_echo_tag_ploc() {
        // `<?=` is the same `php_tag` kind as `<?php` per
        // tree-sitter-php 0.25.1. A regression that re-classified `<?=`
        // would shift PLOC; this test pins the current behavior.
        check_metrics::<PhpParser>("<p><?= $name ?></p>", "foo.php", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    /// Analyses `source` byte-for-byte as PHP, for the #1396 tests
    /// `check_metrics` cannot carry — one ends at EOF, which that shim
    /// normalises away, and one loops over labelled cases, which its bare
    /// `fn` callback cannot close over — and for the bounds test beside
    /// them.
    #[cfg(feature = "php")]
    fn php_loc(source: &[u8]) -> Stats {
        metrics_verbatim(
            crate::LANG::Php,
            source,
            crate::MetricsOptions::default().with_only(&[crate::Metric::Loc]),
        )
        .loc
    }

    /// #1396: a heredoc row that is empty *inside* the literal read as
    /// blank. tree-sitter-php emits one `string_content` child per body
    /// row that **has text**, so a row empty inside the literal held no
    /// node at all and `blank = sloc - ploc - cloc` claimed it. #778
    /// routed PHP's quoted literals through `add_multiline_string_ploc`
    /// but excluded the heredoc, on the premise that its inner nodes
    /// already covered every row.
    ///
    /// `sloc` is the fixture anchor (`docs/development/testing.md`):
    /// deleting the empty row drops it to 5 and fails this test, rather
    /// than leaving it quietly asserting `blank 0` about a literal with
    /// no interior gap left to misclassify.
    #[cfg(feature = "php")]
    #[test]
    fn php_heredoc_empty_interior_row_is_code_not_blank() {
        // expected: six rows, every one code — `<?php`, the opening
        // `<<<EOT`, `a`, the empty body row, `b`, and the closing marker.
        check_metrics::<PhpParser>("<?php\n$s = <<<EOT\na\n\nb\nEOT;\n", "foo.php", |metric| {
            assert_eq!(metric.loc.sloc(), 6);
            assert_eq!(metric.loc.ploc(), 6);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.lloc(), 1);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    /// The nowdoc half of #1396, which the issue did not measure and
    /// which was worse: it reported `ploc 4, blank 2` on this fixture
    /// against the heredoc's `ploc 5, blank 1`. The grammar shape
    /// differs: tree-sitter-php 0.25.1 emits one `nowdoc_string` per body
    /// line, but each after the first starts at the *end of the row
    /// before it*, so the catch-all's start-row insertion credited every
    /// body row to its predecessor and the last one (`b`) to nothing, on
    /// top of the empty row.
    ///
    /// Same `sloc` fixture anchor as the heredoc test above.
    #[cfg(feature = "php")]
    #[test]
    fn php_nowdoc_empty_interior_row_is_code_not_blank() {
        // expected: the heredoc fixture's six rows, all code.
        check_metrics::<PhpParser>(
            "<?php\n$s = <<<'EOT'\na\n\nb\nEOT;\n",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// The four #1396 spellings the two tests above do not cover, each
    /// exercising a different part of the new arm.
    ///
    /// The all-empty body is why the arm routes the `heredoc` / `nowdoc`
    /// wrapper rather than `heredoc_body` / `nowdoc_body`: for a body of
    /// one empty row the grammar emits **no body node at all**, so an
    /// arm keyed on the body would still report that row blank
    /// (`docs/development/grammar_dispatch.md` section 6). The interpolated
    /// form checks that an interior `{$v}` — whose own nodes cover only
    /// their row — does not stop the empty row above it being credited.
    /// The PHP 7.3 indented closing marker is syntax coverage rather
    /// than a distinct code path: `heredoc_end` is credited by the
    /// catch-all whatever its indentation, so nothing here can observe
    /// an end-row error. It earns its place by failing pre-fix on its
    /// interior empty row, like the rest.
    ///
    /// The backtick `shell_command_expression` is the fifth PHP literal
    /// that can span rows and had the nowdoc shape — one multi-row
    /// `string_content` — so it lost interior rows too.
    ///
    /// Every row of every fixture is code, so each case's `sloc` is the
    /// fixture anchor: trimming a row from any of them fails that row's
    /// case by name. `php_heredoc_credits_only_the_literals_rows` below
    /// carries the other half — that the arm credits no row the literal
    /// does not span.
    #[cfg(feature = "php")]
    #[test]
    fn php_heredoc_spellings_credit_every_row_to_ploc() {
        // (label, source, expected sloc) — expected ploc is that same
        // sloc and expected blank is 0 for all five, which is the
        // property under test.
        let cases = [
            ("all-empty heredoc body", "<?php\n$s = <<<EOT\n\nEOT;\n", 4),
            ("all-empty nowdoc body", "<?php\n$s = <<<'EOT'\n\nEOT;\n", 4),
            (
                "interpolated heredoc",
                "<?php\n$v = 1;\n$s = <<<EOT\na\n\n{$v}\nEOT;\n",
                7,
            ),
            (
                "indented closing marker",
                "<?php\n$s = <<<EOT\n    a\n\n    b\n    EOT;\n",
                6,
            ),
            ("backtick shell command", "<?php\n$s = `ls\n\n-l`;\n", 4),
        ];
        for (label, source, sloc) in cases {
            let loc = php_loc(source.as_bytes());
            assert_eq!(loc.sloc(), sloc, "{label} sloc");
            assert_eq!(loc.ploc(), sloc, "{label} ploc");
            assert_eq!(loc.cloc(), 0, "{label} cloc");
            assert_eq!(loc.blank(), 0, "{label} blank");
        }
    }

    /// The upper bound the other #1396 tests cannot state. Every fixture
    /// above is 100% code, so `ploc == sloc` and `blank == 0` hold just
    /// as well for an arm that credits *more* than the literal — an arm
    /// inserting `start - 1`, or the whole file from row 0, passes all
    /// of them and the rest of the lib suite besides (measured).
    ///
    /// This fixture carries a comment row and a genuine blank row
    /// *outside* the literal, so `cloc` and `blank` are the axes that
    /// only a correctly-bounded arm can hit. Both over-crediting
    /// perturbations above drive `blank` to 0 and fail here.
    ///
    /// It is also a #1396 regression test in its own right: pre-fix the
    /// heredoc's empty interior row made this `ploc 5, blank 2`.
    #[cfg(feature = "php")]
    #[test]
    fn php_heredoc_credits_only_the_literals_rows() {
        // rows: 1 `<?php`, 2 comment, 3 blank, 4 opening, 5 `a`,
        // 6 empty-inside-the-literal, 7 `b`, 8 closing marker.
        // expected: ploc 6 (1, 4-8), cloc 1 (row 2), blank 1 (row 3).
        let loc = php_loc(b"<?php\n// note\n\n$s = <<<EOT\na\n\nb\nEOT;\n");
        assert_eq!(loc.sloc(), 8);
        assert_eq!(loc.ploc(), 6);
        assert_eq!(loc.cloc(), 1);
        assert_eq!(loc.blank(), 1);
    }

    /// #1396 in the input class both metric harnesses normalise away: a
    /// heredoc whose closing marker is the last byte of the file.
    /// `check_metrics` trims and re-appends a trailing newline, so that
    /// shape cannot reach the parser through it at all
    /// (`docs/development/testing.md`); `metrics_verbatim` hands the bytes
    /// over untouched.
    ///
    /// Unlike #1051 and #1067, no *known* defect hides in this class for
    /// #1396 — the trailing-newline twin above already fails against
    /// unfixed code, and no perturbation yet found separates the two.
    /// A distinct input class costs one call, so it stays.
    #[cfg(feature = "php")]
    #[test]
    fn php_heredoc_ending_at_eof_credits_every_row() {
        // expected: the six rows of the issue's fixture, all code, with
        // no newline after `EOT;`.
        let loc = php_loc(b"<?php\n$s = <<<EOT\na\n\nb\nEOT;");
        assert_eq!(loc.sloc(), 6);
        assert_eq!(loc.ploc(), 6);
        assert_eq!(loc.cloc(), 0);
        assert_eq!(loc.blank(), 0);
    }

    /// The #1414 fixture for [`add_multiline_string_ploc`]'s parent gate:
    /// two multi-row Rust literals, the first opening on row 1 under an
    /// `array_expression` that started on row 0, the second opening on
    /// row 4 alongside the `const_item` that owns it.
    ///
    /// Returned as a [`crate::Ast`] rather than as a pair of [`Node`]s
    /// because the nodes borrow the held tree.
    #[cfg(feature = "rust")]
    fn multiline_string_gate_fixture() -> crate::Ast {
        crate::test_support::parse_named(
            LANG::Rust,
            "lib.rs",
            "const A: [&str; 1] = [\n    \"a\nb\",\n];\nconst B: &str = \"c\nd\";\n",
        )
    }

    /// Returns the `index`-th `string_literal` of
    /// [`multiline_string_gate_fixture`], asserting the fixture still
    /// holds both and that this one still spans `rows`.
    ///
    /// The span check is the fixture's own guard: a grammar bump that
    /// re-shaped the literal would otherwise turn the row assertions
    /// below into claims about some other node.
    #[cfg(feature = "rust")]
    fn multiline_string_gate_literal<'a>(
        root: &Node<'a>,
        index: usize,
        rows: (usize, usize),
    ) -> Node<'a> {
        let literals = root.descendants_by_kind(&["string_literal"]);
        assert_eq!(
            literals.len(),
            2,
            "fixture drift: expected exactly two string literals"
        );
        let literal = literals[index];
        assert_eq!(
            (literal.start_row(), literal.end_row()),
            rows,
            "fixture drift: literal {index} no longer spans the expected rows"
        );
        literal
    }

    /// [`add_multiline_string_ploc`] credits the opening row when the
    /// parent started earlier — the branch #1414 measured as unguarded.
    ///
    /// End-to-end neither half of that gate is observable, which is why
    /// this test is at the helper's level rather than through a
    /// fixture. Every language routing a literal through this helper
    /// ends its match with an unconditional catch-all that has already
    /// inserted the literal's start row, and both `LineSet::insert` and
    /// `check_comment_ends_on_code_line` are idempotent — so crediting
    /// the row twice reads the same as crediting it once, and skipping
    /// it drops nothing the catch-all does not put back. Before these
    /// tests, removing the gate and inverting it each failed zero of
    /// the ~3,330 lib tests. Only a call that reaches the helper with
    /// the row still absent separates them.
    #[cfg(feature = "rust")]
    #[test]
    fn multiline_string_credits_an_opening_row_its_parent_did_not_start() {
        let ast = multiline_string_gate_fixture();
        let root = ast.root_node();
        let literal = multiline_string_gate_literal(&root, 0, (1, 2));

        let mut stats = Stats::default();
        // Seed the row a real caller's catch-all would already hold, so
        // nothing below can pass against a default-empty set.
        stats.ploc.lines.insert(0);

        add_multiline_string_ploc(
            &literal,
            Ancestors::unknown(),
            &mut stats,
            literal.start_row(),
        );

        assert!(stats.ploc.lines.contains(0), "the seeded row must survive");
        assert!(
            stats.ploc.lines.contains(1),
            "the `array_expression` parent starts on row 0, so nothing but \
             this helper covers the literal's opening row"
        );
        assert!(
            stats.ploc.lines.contains(2),
            "the literal's closing row is interior to it"
        );
        assert!(
            !stats.ploc.lines.contains(3),
            "row 3 is `];`, past the literal"
        );
    }

    /// The gate's other side: [`add_multiline_string_ploc`] leaves the
    /// opening row alone when the parent started on it, and still runs
    /// the interior insertion. See the sibling above for why this is
    /// invisible end-to-end.
    #[cfg(feature = "rust")]
    #[test]
    fn multiline_string_leaves_an_opening_row_its_parent_started() {
        let ast = multiline_string_gate_fixture();
        let root = ast.root_node();
        let literal = multiline_string_gate_literal(&root, 1, (4, 5));

        let mut stats = Stats::default();
        stats.ploc.lines.insert(0);

        add_multiline_string_ploc(
            &literal,
            Ancestors::unknown(),
            &mut stats,
            literal.start_row(),
        );

        assert!(stats.ploc.lines.contains(0), "the seeded row must survive");
        assert!(
            !stats.ploc.lines.contains(4),
            "the `const_item` parent starts on row 4 and already covers it, \
             so the gate must skip it"
        );
        assert!(
            stats.ploc.lines.contains(5),
            "the interior insertion runs whichever way the gate goes"
        );
    }

    /// [`add_string_interior_ploc`] stops at the last row the literal
    /// *occupies*, not at its raw end row — the third #1414 branch, and
    /// the one that helper's own doc comment argues for.
    ///
    /// The two spellings differ only for a node whose end column is 0,
    /// and the one *string literal* known to have that shape here is a
    /// Bash `heredoc_body`: it absorbs the newline after its last
    /// content row and so ends at column 0 of the terminator's row.
    /// Everywhere else a literal stops just past its closing delimiter,
    /// where `end_line() - 1` and `end_row()` agree. Since #1423 the
    /// C-family `preproc_arg` is a second caller of this helper that
    /// reaches column 0 — a macro body ending on a dangling backslash —
    /// and `a_dangling_macro_continuation_does_not_credit_the_row_below`
    /// covers that one end-to-end.
    ///
    /// The call is direct rather than through `bca metrics`
    /// deliberately — which node `bash.rs` routes is a separate
    /// question (#1412), and an end-to-end fixture would stop
    /// discriminating the moment that answer changed.
    #[cfg(feature = "bash")]
    #[test]
    fn string_interior_stops_at_the_last_row_the_literal_occupies() {
        // rows: 0 `cat <<EOF`, 1 `a`, 2 `b`, 3 `EOF`.
        let ast = crate::test_support::parse_named(LANG::Bash, "f.sh", "cat <<EOF\na\nb\nEOF\n");
        let root = ast.root_node();
        let bodies = root.descendants_by_kind(&["heredoc_body"]);
        let body = bodies.first().expect("the fixture holds one heredoc body");
        assert_eq!(
            (body.start_position(), body.end_position()),
            ((1, 0), (3, 0)),
            "fixture drift: the end column must be 0 for this test to mean anything"
        );

        let mut stats = Stats::default();
        // Row 0 is the `cat <<EOF` line, which Bash's arm credits
        // through a different node; seeding it keeps every assertion
        // below distinguishable from the default-empty set.
        stats.ploc.lines.insert(0);

        add_string_interior_ploc(body, &mut stats, body.start_row());

        assert!(stats.ploc.lines.contains(0), "the seeded row must survive");
        assert!(
            !stats.ploc.lines.contains(1),
            "this helper leaves its `start` row to the caller"
        );
        assert!(
            stats.ploc.lines.contains(2),
            "row 2 is the body's last content row"
        );
        assert!(
            !stats.ploc.lines.contains(3),
            "row 3 holds the `EOF` terminator: the body ends at its column 0 \
             and so does not occupy it"
        );
    }

    /// Rust's row of `multiline_string_ploc_consistent_across_languages`
    /// (#778), for both kinds its arm routes: the interior row of a
    /// `string_literal` and of a `raw_string_literal` is code. Each
    /// literal's `string_content` is one node from the opening quote to
    /// the closing one, so no node starts on the interior row and only
    /// the arm credits it. The middle row is empty, as in that table.
    /// The two-row literals of `multiline_string_gate_fixture` have no
    /// such row: their closing row holds the closing quote.
    #[cfg(feature = "rust")]
    #[test]
    fn rust_multiline_string_interior_rows_are_ploc() {
        // expected: three rows — the opening quote's, the empty interior
        // one and the closing quote's — all code. Left to the catch-all,
        // a literal credits its opening row alone and the interior row
        // reads blank: ploc 2, blank 1.
        #[allow(clippy::needless_pass_by_value)]
        fn assert_three_code_rows(metric: crate::CodeMetrics) {
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        }
        check_metrics::<RustParser>(
            "const S: &str = \"line1\n\nline3\";",
            "foo.rs",
            assert_three_code_rows,
        );
        check_metrics::<RustParser>(
            "const S: &str = r#\"line1\n\nline3\"#;",
            "foo.rs",
            assert_three_code_rows,
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_blank() {
        // Two blank lines separate three top-level expressions.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n\n  def a, do: :a\n\n  def b, do: :b\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 2);
                insta::assert_json_snapshot!(
                    metric.loc,
                    @r#"
                {
                  "sloc": 6,
                  "ploc": 4,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 2,
                  "dloc": 0,
                  "sloc_average": 1.5,
                  "ploc_average": 1.0,
                  "lloc_average": 0.75,
                  "cloc_average": 0.0,
                  "blank_average": 0.5,
                  "dloc_average": 0.0,
                  "sloc_min": 1,
                  "sloc_max": 6,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 1,
                  "ploc_max": 4,
                  "lloc_min": 1,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 2,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#
                );
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_no_zero_blank() {
        // Blank line interleaved with code that carries trailing comments —
        // stresses the `blank = sloc - (ploc ∪ cloc lines)` union math.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def f, do: :ok\n\n  def g, do: :ok # trailing\n  def h, do: :ok # trailing\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.blank(), 1);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_blank_zero_sanity() {
        // Sanity check: blank must report 0, never go negative, when the
        // input has no blank lines.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def f, do: :ok\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_cloc() {
        // Mix of standalone comments and a comment on the same line as
        // code. Elixir has no block comment syntax — only `#` lines.
        check_metrics::<ElixirParser>(
            "# top\ndefmodule Foo do\n  # body\n  def f, do: :ok # trailing\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.cloc(), 3);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_lloc() {
        // Two statements at the top level of the module body — the
        // `defmodule` call itself counts as one statement (since its
        // parent is `Source`), and each `def` inside its `do_block`
        // counts too: 1 + 2 = 3.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def a, do: 1\n  def b, do: 2\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_no_nested_call_lloc() {
        // Calls nested inside another call's arguments are NOT direct
        // children of a statement container, so they do not bump LLOC.
        // Three syntactic calls (`defmodule`, `def`, `IO.puts`) → 3.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def f do\n    IO.puts(Enum.join([1, 2, 3], \", \"))\n  end\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_no_binary_operator_inside_call_lloc() {
        // Binary operators inside call arguments are sub-expressions,
        // not statements. A single `def` body containing `IO.puts(a + b)`
        // produces 3 LLOC (defmodule, def, IO.puts) — the `a + b`
        // binary_operator is not a direct child of any statement
        // container.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def f(a, b) do\n    IO.puts(a + b)\n  end\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_stab_clause_counts_lloc() {
        // Each `stab_clause` arm in a `case do ... end` is a direct
        // child of the inner `do_block`, so each one is its own LLOC.
        // defmodule + def + case + 3 arms = 6 logical lines.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def f(x) do\n    case x do\n      1 -> :a\n      2 -> :b\n      _ -> :c\n    end\n  end\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.lloc(), 6);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_no_comment_lloc() {
        // Comments are direct children of a statement container but
        // are routed through the dedicated `Comment` arm in `compute`,
        // so they MUST NOT bump LLOC. Only `defmodule` and `def`
        // contribute LLOC here.
        check_metrics::<ElixirParser>(
            "# leading\ndefmodule Foo do\n  # inside\n  def f, do: :ok\n  # trailing\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_no_do_token_lloc() {
        // The `do` and `end` keyword tokens are unnamed leaves inside a
        // `do_block`; they must not be counted as statements. A body
        // with one expression produces exactly 2 LLOC (defmodule and
        // the inner expression).
        check_metrics::<ElixirParser>("defmodule Foo do\n  :ok\nend\n", "foo.ex", |metric| {
            // `:ok` is an `Atom` whose parent is the module-call's
            // `do_block`; that counts. Plus the `defmodule` call.
            assert_eq!(metric.loc.lloc(), 2);
        });
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_no_keyword_pair_lloc() {
        // `key: value` keyword pairs inside an argument list (`def f,
        // do: :ok`) are children of an `arguments` / `keywords` node,
        // not a statement container, so they don't bump LLOC.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def add(a, b), do: a + b\nend\n",
            "foo.ex",
            |metric| {
                // defmodule (1) + def (1) = 2
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_no_string_content_lloc() {
        // `quoted_content` chunks inside a heredoc / regular string are
        // structural and don't represent statements. A `@moduledoc`
        // attribute call with a multi-line string contributes exactly
        // one LLOC (the `@moduledoc` call), not one per content line.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  @moduledoc \"\"\"\n  line one\n  line two\n  \"\"\"\n  def f, do: :ok\nend\n",
            "foo.ex",
            |metric| {
                // defmodule + @moduledoc + def = 3
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_multiline_string_forms_credit_every_row_to_ploc() {
        // Regression test for #1260. `quoted_content` — the literal text of
        // every Elixir string form — is childless, so the leaf branch of
        // the catch-all credited only its opening row and the interior rows
        // reached neither PLOC nor CLOC.

        // expected: 3 rows of a plain `"…"` literal — `x = "line one`,
        // `line two`, `line three"` — all code, none blank.
        check_metrics::<ElixirParser>(
            "x = \"line one\nline two\nline three\"",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );

        // expected: 4 rows of a `'''` charlist whose third row is empty
        // inside the literal — `c = '''`, `c1`, ``, `'''`. Code, not blank.
        check_metrics::<ElixirParser>("c = '''\nc1\n\n'''", "foo.ex", |metric| {
            assert_eq!(metric.loc.sloc(), 4);
            assert_eq!(metric.loc.ploc(), 4);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });

        // expected: 4 rows of a `~s"""` sigil heredoc — `s = ~s"""`, `s1`,
        // `s2`, `"""`. A sigil is a distinct grammar node from `string` and
        // `charlist`; all three wrap the same `quoted_content`, which is
        // why one arm covers them.
        check_metrics::<ElixirParser>("s = ~s\"\"\"\ns1\ns2\n\"\"\"", "foo.ex", |metric| {
            assert_eq!(metric.loc.sloc(), 4);
            assert_eq!(metric.loc.ploc(), 4);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_module_attribute_docstring_rows_are_ploc_not_cloc() {
        // #1260 had to choose a bucket for `@doc` / `@moduledoc` heredoc
        // rows, and this pins it: PLOC.
        //
        // Python's one carve-out to CLOC is a *bare* string expression
        // statement whose value is discarded — a docstring by position. An
        // Elixir module attribute is not that shape: `@doc "…"` is an
        // assignment whose value the compiler stores and
        // `Code.fetch_docs/1` reads back, so its Python analogue is
        // `x = """…"""`, which Python counts as PLOC (#415).
        //
        // expected: 7 rows — `defmodule M do`, `  @doc """`, `  docs one`,
        // `  docs two`, `  """`, `  def f, do: :ok`, `end` — all code, none
        // blank and none comment. lloc 3 = defmodule + @doc + def.
        check_metrics::<ElixirParser>(
            "defmodule M do\n  @doc \"\"\"\n  docs one\n  docs two\n  \"\"\"\n  def f, do: :ok\nend",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                // The same decision keeps `@doc` out of `loc.dloc`:
                // that field reports doc comments, docstrings and POD,
                // and an `@doc` assignment is none of those shapes
                // (#1597).
                assert_eq!(metric.loc.dloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_rescue_arm_counts_lloc() {
        // Each rescue arm's body has a single expression (e.g. `:bad`)
        // that counts as one LLOC; the `stab_clause` header itself is
        // skipped. The rescue_block named node is also a direct child
        // of try's do_block, so it contributes one LLOC too.
        // Total: defmodule + def + try + do_it() + rescue_block
        //        + 2 arm bodies = 7.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def safe do\n    try do\n      do_it()\n    rescue\n      ArgumentError -> :bad\n      RuntimeError -> :worse\n    end\n  end\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.lloc(), 7);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_no_arg_punctuation_lloc() {
        // Function-call arguments (`a, b` inside `def add(a, b)`) are
        // children of an `arguments` node, not of a statement container.
        // They MUST NOT inflate LLOC.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def add(a, b, c, d) do\n    a + b + c + d\n  end\nend\n",
            "foo.ex",
            |metric| {
                // defmodule + def + (a+b+c+d) = 3
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_no_list_element_lloc() {
        // List literal elements live under a `list` node, not a
        // statement container — they must not bump LLOC.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def f do\n    [:a, :b, :c, :d]\n  end\nend\n",
            "foo.ex",
            |metric| {
                // defmodule + def + the list expression = 3
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_no_map_field_lloc() {
        // Map `pair`s live under `map`, not a statement container.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def f do\n    %{a: 1, b: 2, c: 3}\n  end\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_anonymous_fn_body_lloc() {
        // `lloc()` on the Unit space returns the aggregate (own +
        // nested-space) count. Even though the anonymous_function is
        // its own function space, the merge step pulls its `lloc` back
        // into the parent. Counts:
        //   Unit own: defmodule, def, `add = fn ...`, final `add` = 4
        //   anon-fn:  `x + 1` body expression                       = 1
        //   aggregated total                                        = 5
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def f do\n    add = fn x -> x + 1 end\n    add\n  end\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.lloc(), 5);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_blank() {
        // The parser's root span starts at the first non-blank line, so
        // a blank line must sit BETWEEN code lines to be counted.
        // expected: line 3 is blank → blank = 1.
        check_metrics::<RubyParser>("def foo\n  a = 1\n\n  a + 1\nend\n", "foo.rb", |metric| {
            assert_eq!(metric.loc.blank(), 1);
        });
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_no_zero_blank() {
        // Mirrors `rust_no_zero_blank`: the blank counter must stay
        // non-zero when blank lines sit between code lines that carry
        // trailing comments. Catches regressions in the SLOC −
        // (PLOC ∪ CLOC) union math when PLOC and CLOC line-sets
        // overlap.
        check_metrics::<RubyParser>(
            "def foo  # entry\n  pool = 0\n\n  server = -42  # negative\n\n  ok = false\nend\n",
            "foo.rb",
            |metric| {
                assert_eq!(metric.loc.blank(), 2);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_cloc() {
        // 3 comment lines.
        check_metrics::<RubyParser>(
            "# one\n# two\n# three\ndef foo\nend\n",
            "foo.rb",
            |metric| {
                assert_eq!(metric.loc.cloc(), 3);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_lloc() {
        // expected: 3 logical lines = `def` (Method) + `if` (If) +
        // `while` (While). Bare expression-statements (assignments,
        // calls) are intentionally NOT counted.
        check_metrics::<RubyParser>(
            "def foo(a)\n  if a\n    a += 1\n  end\n  while a > 0\n    a -= 1\n  end\nend\n",
            "foo.rb",
            |metric| {
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_no_call_lloc() {
        // expected: 1 logical line (the surrounding `def`). The bare
        // method calls `puts 'hello'` and `puts 'world'` are
        // intentionally NOT counted — there is no expression_statement
        // wrapper to disambiguate them from sub-expressions.
        check_metrics::<RubyParser>(
            "def foo\n  puts 'hello'\n  puts 'world'\nend\n",
            "foo.rb",
            |metric| {
                assert_eq!(metric.loc.lloc(), 1);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_no_assignment_lloc() {
        // Same rationale as `ruby_no_call_lloc`. expected: 1 lloc
        // (the `def`); raw assignments aren't counted.
        check_metrics::<RubyParser>(
            "def foo\n  a = 1\n  b = 2\n  c = a + b\nend\n",
            "foo.rb",
            |metric| {
                assert_eq!(metric.loc.lloc(), 1);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_modifier_lloc() {
        // Postfix modifier forms each count as one logical line. A
        // `return … if …` parses as an `IfModifier` wrapping a `Return`;
        // both fire the LLOC arm so the modifier line contributes +2.
        // expected: def(1) + if_modifier(1) + inner return(1)
        // + while_modifier(1) + rescue_modifier(1) = 5.
        check_metrics::<RubyParser>(
            "def foo(a)\n  return a if a.nil?\n  a -= 1 while a > 0\n  parse(a) rescue nil\nend\n",
            "foo.rb",
            |metric| {
                assert_eq!(metric.loc.lloc(), 5);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_class_lloc() {
        // expected: 1 class + 1 module + 2 methods = 4.
        check_metrics::<RubyParser>(
            "module M\n  class C\n    def foo\n    end\n    def bar\n    end\n  end\nend\n",
            "foo.rb",
            |metric| {
                assert_eq!(metric.loc.lloc(), 4);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_begin_rescue_lloc() {
        // expected: 1 def + 1 begin = 2. Rescue clauses are part of
        // the begin construct and not separately counted; the bare
        // expression body lines are not statements.
        check_metrics::<RubyParser>(
            "def foo\n  begin\n    risky\n  rescue StandardError\n    nil\n  end\nend\n",
            "foo.rb",
            |metric| {
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_nested_defs_lloc() {
        // Each `Method` declaration contributes one logical line.
        // expected: outer `def` + inner `def` = 2.
        check_metrics::<RubyParser>(
            "def outer\n  def inner\n    1\n  end\nend\n",
            "foo.rb",
            |metric| {
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_no_block_body_lloc() {
        // A top-level `[1,2,3].each do |x| puts x end` produces zero
        // logical lines: the surrounding `.each` is a `Call` (not in
        // the LLOC arm), the `DoBlock` is a closure (also not a
        // statement), and the `puts x` inside is another call. This
        // pins the documented expression-statement exclusion.
        check_metrics::<RubyParser>(
            "[1, 2, 3].each do |x|\n  puts x\nend\n",
            "foo.rb",
            |metric| {
                assert_eq!(metric.loc.lloc(), 0);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_no_lambda_body_lloc() {
        // `add = ->(a, b) { a + b }` produces zero logical lines for
        // the same reason as `ruby_no_block_body_lloc`: assignments,
        // calls, and lambda bodies are intentionally not statements
        // in this impl.
        check_metrics::<RubyParser>("add = ->(a, b) {\n  a + b\n}\n", "foo.rb", |metric| {
            assert_eq!(metric.loc.lloc(), 0);
        });
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_heredoc_lloc_and_blank() {
        // A `<<~TXT` heredoc contributes: SLOC = every line in the file
        // (including the heredoc body); LLOC = just the surrounding `def`.
        // #778: the heredoc-body rows (`one`, `two`) hold real string text,
        // so they are credited to PLOC like Python's multi-line strings
        // (#415) rather than mislabelled as blank. Every row is now code.
        // expected: sloc = 7, ploc = 7, lloc = 1, blank = 0.
        check_metrics::<RubyParser>(
            "def foo\n  msg = <<~TXT\n    one\n    two\n  TXT\n  msg\nend\n",
            "foo.rb",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_semicolon_multistatement_lloc_undercount() {
        // Documented limitation: Ruby has no `expression_statement`
        // wrapper, so `;`-separated multi-statement lines collapse to
        // a single LLOC bump (the surrounding `def`). A future
        // statement-counter that walks BlockBody children would
        // change this — pin the current behaviour so the regression
        // is visible.
        check_metrics::<RubyParser>(
            "def foo\n  a = 1; b = 2; a + b\nend\n",
            "foo.rb",
            |metric| {
                assert_eq!(metric.loc.lloc(), 1);
            },
        );
    }

    #[cfg(feature = "ruby")]
    #[test]
    fn ruby_ploc_skips_comments_and_blanks() {
        // PLOC counts physical instruction lines: code-bearing lines
        // only. Comments and blanks are excluded.
        check_metrics::<RubyParser>("# header\n\ndef foo\n  a = 1\nend\n", "foo.rb", |metric| {
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.cloc(), 1);
            assert_eq!(metric.loc.blank(), 1);
        });
    }

    // -----------------------------------------------------------------
    // Issue #195: nested-function/closure LLOC tests across languages.
    // Mirrors the prior art for Rust (`rust_function_in_loop_lloc`,
    // `rust_closure_expression_lloc`), Mozjs (`mozjs_nested_function_loc`),
    // Bash (`bash_nested_function_loc`), and TypeScript
    // (`typescript_nested_functions_loc`, `tsx_nested_functions_loc`).
    // -----------------------------------------------------------------

    #[cfg(feature = "python")]
    #[test]
    fn python_nested_def_lloc() {
        // Nested `def`: the inner function declaration plus the outer
        // body's `return inner()` are both LLOC; the outer `def` header
        // and the inner `return 1` belong to their own function spaces.
        check_metrics::<PythonParser>(
            "def outer():\n    def inner():\n        return 1\n    return inner()\n",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_lambda_in_def_lloc() {
        // `lambda x: x + 1` is an expression, not a Python `function_definition`,
        // so it does not start a new function space. The two LLOC come from
        // the assignment `f = lambda ...` and the `return f(2)` statement.
        check_metrics::<PythonParser>(
            "def outer():\n    f = lambda x: x + 1\n    return f(2)\n",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.sloc(), 3);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_match_statement_lloc() {
        // `match` (PEP 634) is a control-flow statement that must add one
        // LLOC like `if`/`try`, plus each `return` in a case body (#462).
        // Its `case_clause` children add nothing, mirroring how
        // `elif_clause`/`else_clause` are absent from the LLOC arm: the
        // construct counts once and the statements inside count via their
        // own arms. Here: match(1) + two `return`s = 3.
        check_metrics::<PythonParser>(
            "def f(x):\n    match x:\n        case 1: return 1\n        case _: return 0\n",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.lloc(), 3);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_match_lloc_matches_if_else() {
        // Parity with the equivalent two-branch `if`/`else`: both have the
        // construct keyword (1) plus two `return` bodies (2), so each must
        // report an identical LLOC of 3. The match form previously
        // undercounted (2) because `match_statement` was absent from the
        // LLOC arm (#462). `check_metrics` takes a non-capturing `fn`, so
        // the shared expectation is pinned to the same literal in both
        // closures rather than threaded through a captured variable.
        check_metrics::<PythonParser>(
            "def f(x):\n    if x == 1: return 1\n    else: return 0\n",
            "foo.py",
            |metric| assert_eq!(metric.loc.lloc(), 3),
        );
        check_metrics::<PythonParser>(
            "def f(x):\n    match x:\n        case 1: return 1\n        case _: return 0\n",
            "foo.py",
            |metric| assert_eq!(metric.loc.lloc(), 3),
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_type_alias_lloc() {
        // A `type` alias (PEP 695) is a leaf statement, counted like an
        // assignment. `type Alias = int` followed by `x = 1` is two LLOC;
        // before #462 the alias fell through to the `_` arm and the file
        // reported only 1.
        check_metrics::<PythonParser>("type Alias = int\nx = 1\n", "foo.py", |metric| {
            assert_eq!(metric.loc.lloc(), 2);
            insta::assert_json_snapshot!(metric.loc);
        });
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_local_class_in_method_lloc() {
        // A `class` declared inside a method body produces its own function
        // space, so the outer method's LLOC only sees `return new Local().v();`
        // and the body of `v()` contributes the second LLOC.
        check_metrics::<JavaParser>(
            "class Foo {\n    int bar() {\n        class Local {\n            int v() { return 1; }\n        }\n        return new Local().v();\n    }\n}\n",
            "foo.java",
            |metric| {
                assert_eq!(metric.loc.sloc(), 8);
                assert_eq!(metric.loc.ploc(), 8);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "java")]
    #[test]
    fn java_lambda_in_method_lloc() {
        // Java lambdas are expressions; the two LLOC come from the
        // `IntUnaryOperator f = x -> x + 1;` declaration and the
        // `f.applyAsInt(3);` expression statement.
        check_metrics::<JavaParser>(
            "class Foo {\n    void bar() {\n        java.util.function.IntUnaryOperator f = x -> x + 1;\n        f.applyAsInt(3);\n    }\n}\n",
            "foo.java",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_blank() {
        // Blank lines + simple statements. Newlines act as the
        // statement terminator; PLOC counts the two declaration lines.
        check_metrics::<GroovyParser>("int x = 1\n\n\nint y = 2", "foo.groovy", |metric| {
            assert_eq!(metric.loc.sloc(), 4);
            assert_eq!(metric.loc.ploc(), 2);
            assert_eq!(metric.loc.lloc(), 2);
            assert_eq!(metric.loc.blank(), 2);
        });
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_no_zero_blank() {
        // A single line with no blanks: blank() == 0.
        check_metrics::<GroovyParser>("int x = 1", "foo.groovy", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_cloc_line_comments() {
        check_metrics::<GroovyParser>(
            "// first comment
            int x = 1
            // second comment
            int y = 2",
            "foo.groovy",
            |metric| {
                assert_eq!(metric.loc.cloc(), 2);
                assert_eq!(metric.loc.ploc(), 2);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_cloc_block_comment() {
        check_metrics::<GroovyParser>(
            "/* multi
               line
               comment */
            int x = 1",
            "foo.groovy",
            |metric| {
                // Block comment spans 3 lines → cloc == 3.
                assert_eq!(metric.loc.cloc(), 3);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_cloc_groovydoc_comment() {
        // Groovy `/** … */` `groovydoc_comment` counts as CLOC. The
        // `Loc` arm already handled it; this pins it alongside the
        // restored `is_comment` parity (#697).
        check_metrics::<GroovyParser>(
            "/** groovydoc */
class A {
  int x = 1
}",
            "foo.groovy",
            |metric| {
                assert_eq!(metric.loc.cloc(), 1);
                assert_eq!(metric.loc.ploc(), 3);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_simple_lloc() {
        // One LLOC per simple expression statement.
        check_metrics::<GroovyParser>(
            "int a = 1
            int b = 2
            int c = 3",
            "foo.groovy",
            |metric| {
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_no_local_variable_declaration_in_for_lloc() {
        // The variable declaration inside a classic `for` init slot
        // does NOT count as an LLOC (it's an expression part of the
        // for-loop). Same gating as Java's `java_for_lloc`.
        // Multi-assignment declarations (`def (a, b) = l`) and
        // `yield return` statements outside a `for` init each count as
        // one LLOC; a `multi_assignment_declaration` in a `for` init
        // is skipped just like `local_variable_declaration`.
        check_metrics::<GroovyParser>(
            "for (int i = 0; i < 10; i++) {
                println(i)
            }
            for (def (a, b) = [1, 2]; a < b; a++) {
                def (x, y) = [a, b]
                yield return x + y
            }",
            "foo.groovy",
            |metric| {
                // for-statement × 2 (2) + `println(i)` (1) +
                // `def (x, y) = …` (1) + `yield return …` (1) = 5.
                assert_eq!(metric.loc.lloc(), 5);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_lambda_in_method_lloc() {
        // Closures contain a statement list — the dekobon grammar wraps
        // a single-expression body in `expression_statement` rather than
        // emitting the expression directly (as Java's `lambda_expression`
        // does), so a one-line closure body counts as its own LLOC.
        // Declaration `def f = …` (1) + closure body `x + 1` (1) +
        // call `f(3)` (1) = 3.
        check_metrics::<GroovyParser>(
            "class Foo {
                void bar() {
                    def f = { x -> x + 1 }
                    f(3)
                }
            }",
            "foo.groovy",
            |metric| {
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    /// A labelled block, Groovy's spelling of an anonymous code block,
    /// parses as `labeled_statement (expression_statement (closure))`:
    /// the braces are a grouping, as Java's `block` is, and the wrapper
    /// is no statement of its own. The bare-`Closure` carve-out still
    /// meets this shape; the grammar now parses an `else { … }` branch
    /// as a `block`, so `groovy_general_loc` no longer reaches the
    /// carve-out.
    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_labelled_block_wrapper_is_not_a_logical_line() {
        check_metrics::<GroovyParser>(
            "void f() {
                scope: {
                    a()
                }
            }",
            "foo.groovy",
            |metric| {
                // expected: the call `a()` (1) = 1. Neither the label nor
                // the `expression_statement` wrapping the braces counts;
                // counting the wrapper gives 2.
                assert_eq!(metric.loc.lloc(), 1);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_try_lloc() {
        // try-statement counts as one LLOC; the catch body's
        // statements count separately.
        check_metrics::<GroovyParser>(
            "void f() {
                try {
                    risky()
                } catch (Exception e) {
                    handle(e)
                }
            }",
            "foo.groovy",
            |metric| {
                // try(1) + risky() expr-stmt(1) + handle() expr-stmt(1) = 3
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_class_loc() {
        // Source-file-level totals across multiple methods.
        check_metrics::<GroovyParser>(
            "class A {
                void f() {
                    int x = 1
                }
                void g() {
                    int y = 2
                }
            }",
            "foo.groovy",
            |metric| {
                // 8 lines of non-comment content: `class A {`, two
                // `void` headers, two `int … = …` body statements,
                // three closing braces.
                assert_eq!(metric.loc.ploc(), 8);
                assert_eq!(metric.loc.cloc(), 0);
                // Two expression-statement LLOCs (`int x = 1`,
                // `int y = 2`).
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_partial_parse_recovers_unit() {
        // Malformed input parses with ERROR but still emits a Unit
        // root via `spaces.rs` fallback (lesson 9). The single
        // source line is counted as SLOC even when the parse fails
        // mid-expression.
        check_metrics::<GroovyParser>("def x = (((", "foo.groovy", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_sloc() {
        // Mirrors `java_sloc`: basic per-line count across a mix of
        // statements and a blank line.
        check_metrics::<GroovyParser>(
            "int a = 1
            int b = 2

            int c = 3",
            "foo.groovy",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 3);
                assert_eq!(metric.loc.blank(), 1);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_single_ploc() {
        // Mirrors `java_single_ploc`: one non-blank, non-comment
        // line of code => ploc == 1.
        check_metrics::<GroovyParser>("int x = 42", "foo.groovy", |metric| {
            assert_eq!(metric.loc.ploc(), 1);
            assert_eq!(metric.loc.cloc(), 0);
        });
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_multi_ploc() {
        // Multiple statements on separate lines all contribute to
        // PLOC. Mirrors `java_multi_ploc`.
        check_metrics::<GroovyParser>(
            "int a = 1
            int b = 2
            int c = 3
            int d = 4",
            "foo.groovy",
            |metric| {
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 4);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_single_statement_lloc() {
        // A single expression statement contributes one LLOC.
        // Mirrors `java_single_statement_lloc`.
        check_metrics::<GroovyParser>("println 'hi'", "foo.groovy", |metric| {
            assert_eq!(metric.loc.lloc(), 1);
        });
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_for_lloc() {
        // The classical `for` statement itself counts as one LLOC;
        // the body's `println(i)` adds another. The init-slot
        // var-decl adds nothing: it is the `for_statement`'s `init`
        // field (same rule as `java_for_lloc`).
        check_metrics::<GroovyParser>(
            "for (int i = 0; i < 100; i++) {
                println(i)
            }",
            "foo.groovy",
            |metric| {
                // ForStatement(1) + println-expr(1) = 2
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
    }

    /// The declaration in a classic `for` header is part of the
    /// `for_statement`, which counts its own logical line, so it adds
    /// none: typed or `def`, one declarator or two, it is the statement's
    /// `init` field. A declaration in a closure the header holds is not
    /// that field. It is a statement of the closure and counts, where the
    /// carve-out that asked for an enclosing `for_statement` dropped it
    /// with the header's own (#1887).
    ///
    /// expected: `for` 1 = 1, for each of the first three spellings;
    /// `for` 1 + `int y = 1` 1 = 2 for the closure, whose `def c` adds
    /// nothing.
    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_for_header_declaration_is_not_a_logical_line() {
        check_metrics::<GroovyParser>(
            "def f() { for (int i = 0; i < 2; i++) { } }",
            "foo.groovy",
            |metric| assert_eq!(metric.loc.lloc(), 1),
        );
        check_metrics::<GroovyParser>(
            "def f() { for (def i = 0; i < 2; i++) { } }",
            "foo.groovy",
            |metric| assert_eq!(metric.loc.lloc(), 1),
        );
        check_metrics::<GroovyParser>(
            "def f() { for (int i = 0, j = 2; i < j; i++) { } }",
            "foo.groovy",
            |metric| assert_eq!(metric.loc.lloc(), 1),
        );
        check_metrics::<GroovyParser>(
            "def f() { for (def c = { int y = 1 }; false; ) { } }",
            "foo.groovy",
            |metric| assert_eq!(metric.loc.lloc(), 2),
        );
    }

    /// A declaration in a closure is a statement wherever the closure
    /// sits. As part of a brace-less `for` body the closure puts no
    /// `block` between the declaration and the `for_statement`, and a
    /// carve-out that asked for an enclosing `for_statement` took the
    /// declaration for the header's and dropped it (#1887: 2 where the
    /// braced spelling counts 3).
    ///
    /// expected: `for` 1 + the `xs.each { … }` call 1 + `int y = 1` 1 = 3,
    /// with or without braces around the `for` body.
    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_braceless_for_body_declaration_counts() {
        check_metrics::<GroovyParser>(
            "def f(xs) { for (int i = 0; i < 2; i++) xs.each { int y = 1 } }",
            "foo.groovy",
            |metric| assert_eq!(metric.loc.lloc(), 3),
        );
        check_metrics::<GroovyParser>(
            "def f(xs) { for (int i = 0; i < 2; i++) { xs.each { int y = 1 } } }",
            "foo.groovy",
            |metric| assert_eq!(metric.loc.lloc(), 3),
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_foreach_lloc() {
        // `for (item in list)` parses as `enhanced_for_statement` —
        // counts as one LLOC.
        check_metrics::<GroovyParser>(
            "for (item in items) {
                println(item)
            }",
            "foo.groovy",
            |metric| {
                // EnhancedForStatement(1) + println(1) = 2
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_while_lloc() {
        // `while` itself is one LLOC; each body statement adds
        // another. Mirrors `java_while_lloc`.
        check_metrics::<GroovyParser>(
            "int i = 0
            while (i < 10) {
                i++
                println(i)
            }",
            "foo.groovy",
            |metric| {
                // int i = 0 (1) + while (1) + i++ (1) + println (1) = 4
                assert_eq!(metric.loc.lloc(), 4);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_do_while_lloc() {
        // `do…while` is one LLOC plus its body. Mirrors
        // `java_do_while_lloc`.
        check_metrics::<GroovyParser>(
            "int i = 0
            do {
                i++
            } while (i < 5)",
            "foo.groovy",
            |metric| {
                // int i = 0 (1) + do (1) + i++ (1) = 3
                assert_eq!(metric.loc.lloc(), 3);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_continue_lloc() {
        // `continue` is an LLOC. Same gating as `java_continue_lloc`.
        check_metrics::<GroovyParser>(
            "for (int i = 0; i < 10; i++) {
                if (i == 5) {
                    continue
                }
                println(i)
            }",
            "foo.groovy",
            |metric| {
                // for(1) + if(1) + continue(1) + println(1) = 4
                assert_eq!(metric.loc.lloc(), 4);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_expressions_lloc() {
        // A bag of expression statements: each independent
        // expr-stmt is one LLOC. Mirrors `java_expressions_lloc`.
        check_metrics::<GroovyParser>(
            "int a = 1
            a = 2
            a += 3
            println(a)
            doSomething()",
            "foo.groovy",
            |metric| {
                // 5 expression-statement lines.
                assert_eq!(metric.loc.lloc(), 5);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_throw_lloc() {
        // `throw` is one LLOC via the `ThrowStatement` arm.
        check_metrics::<GroovyParser>(
            "throw new RuntimeException('bad')",
            "foo.groovy",
            |metric| {
                assert_eq!(metric.loc.lloc(), 1);
            },
        );
    }

    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_general_loc() {
        // Comprehensive mix: class + method + control flow.
        // Mirrors `java_general_loc`'s coverage shape.
        //
        // LLOC = 4, fully attributable:
        //   IfStatement (the outer if/else):     +1
        //   `println(x)`     (JuxtFunctionCall):  +1
        //   `println 'neg'` (JuxtFunctionCall):  +1
        //   `return`        (ReturnStatement):   +1
        // The else-branch's `expression_statement (closure)`
        // wrapper does NOT count — see the bare-Closure carve-out
        // in `impl Loc for GroovyCode::compute`.
        check_metrics::<GroovyParser>(
            "class A {
                void f(int x) {
                    if (x > 0) {
                        println(x)
                    } else {
                        println 'neg'
                    }
                    return
                }
            }",
            "foo.groovy",
            |metric| {
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
            },
        );
    }

    /// Groovy's row of `multiline_string_ploc_consistent_across_languages`
    /// (#778), for both triple-quoted spellings: the interior row of a
    /// `"""…"""` and of a `'''…'''` literal is code. Each literal's
    /// `string_fragment` is one node from the opening quotes to the
    /// closing ones, so no node starts on the interior row and only the
    /// `string_literal` arm credits it. The middle row is empty, as in
    /// that table.
    #[cfg(feature = "groovy")]
    #[test]
    fn groovy_multiline_string_interior_rows_are_ploc() {
        // expected: three rows — the opening quotes', the empty interior
        // one and the closing quotes' — all code. Left to the catch-all,
        // a literal credits its opening row alone and the interior row
        // reads blank: ploc 2, blank 1.
        #[allow(clippy::needless_pass_by_value)]
        fn assert_three_code_rows(metric: crate::CodeMetrics) {
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        }
        check_metrics::<GroovyParser>(
            "def s = \"\"\"line1\n\nline3\"\"\"",
            "foo.groovy",
            assert_three_code_rows,
        );
        check_metrics::<GroovyParser>(
            "def s = '''line1\n\nline3'''",
            "foo.groovy",
            assert_three_code_rows,
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_local_function_in_method_lloc() {
        // C# local functions (`int Inner(int x) { ... }` inside `Bar()`)
        // open their own function space, so the outer method sees only
        // `return Inner(2);` plus the inner body's `return x + 1;`.
        check_metrics::<CsharpParser>(
            "class Foo {\n    int Bar() {\n        int Inner(int x) { return x + 1; }\n        return Inner(2);\n    }\n}\n",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "csharp")]
    #[test]
    fn csharp_lambda_in_method_lloc() {
        // C# lambdas are expressions: the two LLOC come from the
        // `Func<int,int> f = x => x + 1;` declaration and the `f(3);` call.
        check_metrics::<CsharpParser>(
            "class Foo {\n    void Bar() {\n        System.Func<int, int> f = x => x + 1;\n        f(3);\n    }\n}\n",
            "foo.cs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_lambda_in_function_lloc() {
        // C++11 lambdas are expressions. The outer function `bar()` produces
        // two LLOC for the body: `auto f = [](int x) { return x + 1; };` and
        // `return f(2);`. The lambda's inner `return x + 1;` is part of the
        // lambda body inside the same function space (lambdas do not open a
        // new FuncSpace in this implementation), so it adds a third LLOC.
        // Closes the parity gap with #195 (which covered 11 other
        // languages but omitted C++).
        check_metrics::<CppParser>(
            "int bar() {\n    auto f = [](int x) { return x + 1; };\n    return f(2);\n}\n",
            "foo.cpp",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "javascript")]
    #[test]
    fn javascript_nested_function_lloc() {
        // Nested function_declaration: 4 LLOC = outer's `return inner();`,
        // inner's `return 1;`, plus the two function declarations
        // themselves (the JS Checker counts function declarations as LLOC).
        check_metrics::<JavascriptParser>(
            "function outer() {\n    function inner() {\n        return 1;\n    }\n    return inner();\n}\n",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "javascript")]
    #[test]
    fn javascript_arrow_function_lloc() {
        // The arrow function `(x) => x + 1` is an expression: the LLOC
        // come from `const inner = ...;` and `return inner(2);`.
        check_metrics::<JavascriptParser>(
            "function outer() {\n    const inner = (x) => x + 1;\n    return inner(2);\n}\n",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_lambda_literal_in_fun_lloc() {
        // A lambda literal (`{ x -> x + 1 }`) assigned to a `val` plus the
        // following call yields two LLOC at the outer function.
        check_metrics::<KotlinParser>(
            "fun outer() {\n    val f: (Int) -> Int = { x -> x + 1 }\n    f(3)\n}\n",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_local_fun_in_fun_lloc() {
        // Kotlin's local `fun inner(...)` is also a function_declaration,
        // so it opens its own space; the outer LLOC reduces to `inner(3)`,
        // and the inner body contributes the second LLOC.
        check_metrics::<KotlinParser>(
            "fun outer() {\n    fun inner(x: Int): Int { return x + 1 }\n    inner(3)\n}\n",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "kotlin")]
    #[test]
    fn kotlin_object_expression_in_fun_lloc() {
        // An `object : Runnable { ... }` expression with an overridden
        // method whose body invokes `println("hi")`. LLOC: `val r = ...`,
        // the override's body call, and the outer `r.run()` call = 3.
        check_metrics::<KotlinParser>(
            "fun outer() {\n    val r = object : Runnable { override fun run() { println(\"hi\") } }\n    r.run()\n}\n",
            "foo.kt",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "go")]
    #[test]
    fn go_function_literal_initializer_lloc() {
        // `inner := func(x int) int { return x + 1 }` — the function
        // literal opens its own space; LLOC visible on the outer space:
        // the assignment + `return inner(2)` = 2, plus the literal's
        // `return x + 1` body = 3 aggregated.
        check_metrics::<GoParser>(
            "package main\nfunc outer() int {\n    inner := func(x int) int { return x + 1 }\n    return inner(2)\n}\n",
            "foo.go",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_anonymous_function_in_function_lloc() {
        // Anonymous function `function ($x) { return $x + 1; }`: outer
        // sees the assignment + `return $f(2);`, the closure body adds
        // `return $x + 1;` for 3 LLOC aggregated.
        check_metrics::<PhpParser>(
            "<?php\nfunction outer() {\n    $f = function ($x) { return $x + 1; };\n    return $f(2);\n}\n",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "php")]
    #[test]
    fn php_arrow_function_in_function_lloc() {
        // The `fn ($x) => $x + 1` arrow function is an expression; the
        // outer function sees only its assignment and the `return $f(2);`.
        check_metrics::<PhpParser>(
            "<?php\nfunction outer() {\n    $f = fn ($x) => $x + 1;\n    return $f(2);\n}\n",
            "foo.php",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_nested_local_function_lloc() {
        // Two nested `local function` declarations: outer + inner both
        // count as `function_declaration` LLOC, plus the two `return`
        // statements = 4 aggregated.
        check_metrics::<LuaParser>(
            "local function outer()\n    local function inner()\n        return 1\n    end\n    return inner()\nend\n",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "lua")]
    #[test]
    fn lua_function_expression_in_local_decl_lloc() {
        // `local f = function (x) return x + 1 end` — the function
        // expression is its own space; aggregated LLOC: outer
        // declaration, the inner expression's declaration, the inner
        // `return x + 1`, and the outer `return f(2)` = 4.
        check_metrics::<LuaParser>(
            "local function outer()\n    local f = function (x) return x + 1 end\n    return f(2)\nend\n",
            "foo.lua",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_apply_closure_lloc() {
        // `apply $f 2` is a regular Tcl command, not a separate function
        // space — tree-sitter-tcl does not model `apply { ... }` as a
        // closure construct distinct from any other command. We assert
        // the observed LLOC (proc, set, apply, plus the nested `expr`
        // command substitution inside the lambda body) so any future
        // change to lambda-body counting is caught here.
        check_metrics::<TclParser>(
            "proc outer {} {\n    set f [list x {return [expr {$x + 1}]}]\n    apply $f 2\n}\n",
            "foo.tcl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_anonymous_sub_in_sub_lloc() {
        // Anonymous sub `sub { ... }` opens its own function space; the
        // outer LLOC counts the `my $f = ...;` declaration plus
        // `return $f->(2);`, and the anonymous sub contributes
        // `return $_[0] + 1;` for 2 LLOC.
        //
        // NOTE: a prior LLOC for this construct exists as
        // `perl_lloc_anonymous_function` (top-level form) — this test
        // asserts the same shape *inside* another sub, exercising space
        // nesting.
        check_metrics::<PerlParser>(
            "sub outer {\n    my $f = sub { return $_[0] + 1 };\n    return $f->(2);\n}\n",
            "foo.pl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 2);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "perl")]
    #[test]
    fn perl_named_sub_in_sub_lloc() {
        // Perl `sub` declarations are not LLOC (see
        // `perl_lloc_function_definition_not_counted`); inside `outer`,
        // only `return inner();` is LLOC, and `inner`'s `return 1` is in
        // its own space contributing one more aggregated LLOC.
        // Total aggregated LLOC: 1.
        //
        // Observation: lloc=1, not 2. Perl LLOC is anchored on `;`
        // tokens whose parent is `SourceFile` or `Block` (see
        // `PerlCode::compute` in this file). The bare `return 1` inside
        // `sub inner { ... }` has no trailing `;`, so it does not bump
        // LLOC. The outer `return inner();` carries the only SEMI.
        // This is intentional Perl behaviour and not a bug — Perl
        // requires `;` between statements; a single trailing statement
        // before `}` is syntactically optional. Asserted as-is.
        check_metrics::<PerlParser>(
            "sub outer {\n    sub inner { return 1 }\n    return inner();\n}\n",
            "foo.pl",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 1);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    #[cfg(feature = "elixir")]
    #[test]
    fn elixir_fn_inside_def_lloc() {
        // `fn x -> x + 1 end` inside a `def`: defmodule + def +
        // `f = fn ...` + `f.(2)` = 4 own LLOC for the Unit space, plus
        // the anonymous fn body `x + 1` = 1 nested, aggregated 5.
        check_metrics::<ElixirParser>(
            "defmodule Foo do\n  def outer do\n    f = fn x -> x + 1 end\n    f.(2)\n  end\nend\n",
            "foo.ex",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
                insta::assert_json_snapshot!(metric.loc);
            },
        );
    }

    /// Regression for #437: `Loc` min/max must fold each nested function
    /// space's *own* min/max, not its aggregate value, so the smallest
    /// (and largest) leaf function propagates to the root. Before the fix,
    /// merge folded `other.sloc()` and a guarded `compute_minmax` skipped
    /// containers, so `sloc_min` reflected only top-level spaces.
    ///
    /// Layout: Unit (whole file) -> class C -> two methods of *different*
    /// sizes. The smaller method is the global minimum; the file/class
    /// spans are larger; `sloc_min` must be the small leaf, not the class
    /// or unit span. Verified against the pre-fix code by reverting the
    /// merge/compute_minmax change (it reports the unit span instead).
    #[cfg(feature = "rust")]
    #[test]
    fn rust_nested_min_max_propagates() {
        check_metrics::<RustParser>(
            "struct C;\nimpl C {\n    fn small(&self) {\n        let _ = 1;\n    }\n    fn big(&self) {\n        let _ = 1;\n        let _ = 2;\n        let _ = 3;\n    }\n}\n",
            "c.rs",
            |metric| {
                // Spaces: Unit + impl C + small() + big().
                // small() spans 3 rows (signature .. closing brace),
                // big() spans 5 rows. The Unit/impl spans are larger
                // still. sloc_min must be the smallest leaf (3), not the
                // top-level span; sloc_max must be the largest space.
                let loc = &metric.loc;
                assert!(
                    loc.sloc_min() <= loc.sloc(),
                    "sloc_min {} must not exceed unit sloc {}",
                    loc.sloc_min(),
                    loc.sloc()
                );
                assert_eq!(loc.sloc_min(), 3, "smallest leaf method span");
                assert_eq!(loc.sloc_max(), loc.sloc(), "largest space is the unit");
                // The smallest leaf has one statement; min must reflect it.
                assert_eq!(loc.lloc_min(), 1);
            },
        );
    }

    /// Java sibling of `rust_nested_min_max_propagates` (#437). The
    /// `java_class_loc` snapshot above showed the bug directly: a class
    /// with methods reported `sloc_min == sloc` (the unit span). Here we
    /// assert the smallest method propagates.
    #[cfg(feature = "java")]
    #[test]
    fn java_nested_min_max_propagates() {
        check_metrics::<JavaParser>(
            "public class C {\n  void small() {\n    int x = 1;\n  }\n  void big() {\n    int a = 1;\n    int b = 2;\n    int c = 3;\n  }\n}\n",
            "C.java",
            |metric| {
                // Spaces: Unit + class C + small() + big().
                let loc = &metric.loc;
                assert!(loc.sloc_min() <= loc.sloc());
                assert_eq!(loc.sloc_min(), 3, "smallest leaf method span");
                assert_eq!(loc.sloc_max(), loc.sloc());
                assert_eq!(loc.lloc_min(), 1);
            },
        );
    }

    /// Python sibling of `rust_nested_min_max_propagates` (#437). Python
    /// nesting is class -> method, mirroring the worked example in the
    /// issue (file -> class C -> method m).
    #[cfg(feature = "python")]
    #[test]
    fn python_nested_min_max_propagates() {
        check_metrics::<PythonParser>(
            "class C:\n    def small(self):\n        x = 1\n    def big(self):\n        a = 1\n        b = 2\n        c = 3\n",
            "c.py",
            |metric| {
                // Spaces: Unit + class C + small() + big().
                let loc = &metric.loc;
                assert!(loc.sloc_min() <= loc.sloc());
                assert_eq!(loc.sloc_min(), 2, "smallest leaf method span");
                assert_eq!(loc.sloc_max(), loc.sloc());
                assert_eq!(loc.lloc_min(), 1);
            },
        );
    }

    /// `blank()` is `sloc - ploc - only_comment_lines`, an f64 subtraction
    /// that can go negative when a space's physical and comment line
    /// attribution overlaps its span row count. It must clamp at 0 so the
    /// serialized value is never negative (#437).
    ///
    /// Built from a synthetic [`Stats`] rather than a parsed fixture: the
    /// current grammars do not emit a parsed space whose root `sloc` is
    /// smaller than `ploc + only_comment_lines`, so a source fixture cannot
    /// drive the subtraction negative and would pass against the pre-clamp
    /// code (proving nothing). Setting `sloc = ploc = only_comment_lines = 1`
    /// yields a pre-clamp `blank` of `1 - 1 - 1 = -1`; reverting the
    /// `.max(0.0)` makes this assertion fail with `-1`.
    #[test]
    fn blank_clamps_negative_to_zero() {
        let mut stats = Stats::default();
        // A single-row span ending mid-line => sloc() of 1 row.
        stats.sloc.start = 0;
        // End row 0 ending mid-line, so that row counts: sloc() == 1.
        stats.sloc.end_line = 1;
        // ploc() is the cardinality of the physical-line set => 1.
        stats.ploc.lines.insert(0);
        // One comment-only line on the same single row.
        stats.cloc.only_comment_line_starts.insert(0);

        // Pre-clamp this is 1 - 1 - 1 = -1.
        assert_eq!(stats.sloc(), 1);
        assert_eq!(stats.ploc(), 1);
        assert_eq!(
            stats.blank(),
            0,
            "blank() must clamp the negative subtraction to 0"
        );
    }

    /// A physical line shared by two *sibling* function spaces must
    /// count once in the parent that merges them.
    ///
    /// This is the semantics `Ploc::merge` / `Cloc::merge` encode, and
    /// the reason the per-space line stores are sets rather than
    /// counters. It is asserted here across four language families —
    /// Rust, the C family, the JS family, and Python's indentation-based
    /// spaces — because the merge is shared by all of them and each
    /// family reaches it through a different `Loc::compute` body.
    ///
    /// Every fixture puts both spaces on one row, so a merge that summed
    /// instead of unioning would report `ploc`/`cloc` of 2 against an
    /// `sloc` of 1 — an impossible reading that also drives `blank`
    /// negative.
    #[cfg(all(
        feature = "cpp",
        feature = "javascript",
        feature = "python",
        feature = "rust"
    ))]
    #[test]
    fn sibling_spaces_sharing_a_line_count_it_once() {
        check_metrics::<RustParser>(
            "fn a() { let x = 1; } fn b() { let y = 2; }",
            "foo.rs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 1);
                assert_eq!(metric.loc.ploc(), 1, "one physical row, two spaces");
                assert_eq!(metric.loc.blank(), 0);
            },
        );

        check_metrics::<CppParser>(
            "int a() { return 1; } int b() { return 2; }",
            "foo.cpp",
            |metric| {
                assert_eq!(metric.loc.sloc(), 1);
                assert_eq!(metric.loc.ploc(), 1, "one physical row, two spaces");
                assert_eq!(metric.loc.blank(), 0);
            },
        );

        check_metrics::<JavascriptParser>(
            "function a() { let x = 1; } function b() { let y = 2; }",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 1);
                assert_eq!(metric.loc.ploc(), 1, "one physical row, two spaces");
                assert_eq!(metric.loc.blank(), 0);
            },
        );

        // Python cannot open two spaces on one row, so the shared row is
        // the nested `def`'s: it belongs to the inner space's span and to
        // the outer space's, and the unit merges both.
        check_metrics::<PythonParser>(
            "def a():
    def b(): return 1",
            "foo.py",
            |metric| {
                assert_eq!(metric.loc.sloc(), 2);
                assert_eq!(metric.loc.ploc(), 2, "two physical rows, three spaces");
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// The same union property for comment lines: two sibling spaces that
    /// each carry a comment on the one shared row must yield `cloc == 1`.
    ///
    /// Summing rather than unioning would report `cloc == 2` against
    /// `sloc == 1`, the `cloc > sloc` state that pushes MI's comment
    /// ratio above 1 (the failure mode of issue #461,
    /// here across the space merge rather than within one space).
    #[cfg(all(feature = "cpp", feature = "rust"))]
    #[test]
    fn sibling_spaces_sharing_a_comment_line_count_it_once() {
        check_metrics::<CppParser>(
            "int a() { /*x*/ return 1; } int b() { /*y*/ return 2; }",
            "foo.cpp",
            |metric| {
                assert_eq!(metric.loc.sloc(), 1);
                assert_eq!(metric.loc.cloc(), 1, "one comment row, two spaces");
                assert!(
                    metric.loc.cloc() <= metric.loc.sloc(),
                    "cloc must never exceed sloc"
                );
            },
        );

        check_metrics::<RustParser>(
            "fn a() { /*x*/ let p = 1; } fn b() { /*y*/ let q = 2; }",
            "foo.rs",
            |metric| {
                assert_eq!(metric.loc.sloc(), 1);
                assert_eq!(metric.loc.cloc(), 1, "one comment row, two spaces");
                assert!(
                    metric.loc.cloc() <= metric.loc.sloc(),
                    "cloc must never exceed sloc"
                );
            },
        );
    }

    /// A row inside a chain of nested spaces is folded upward once per
    /// level, and must still count once at the top.
    ///
    /// Fifteen levels rather than two: at one level a union and a sum
    /// agree whenever the sets happen to be disjoint, and the point of
    /// #1109 is the repeated fold. The body row belongs to every level's
    /// span, so a merge that accumulated would report `ploc == 15`.
    #[cfg(feature = "rust")]
    #[test]
    fn a_row_folded_through_nested_spaces_counts_once() {
        const DEPTH: usize = 15;
        let source = format!(
            "{}let x = 1;{}",
            "fn f() { ".repeat(DEPTH),
            "} ".repeat(DEPTH)
        );

        check_metrics::<RustParser>(&source, "foo.rs", |metric| {
            assert_eq!(metric.loc.sloc(), 1);
            assert_eq!(metric.loc.ploc(), 1, "one physical row, {DEPTH} spaces");
            assert_eq!(metric.loc.ploc_max(), 1);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    /// Two inline block comments on a single code line must count as a
    /// single comment line, not one per comment node. Pre-fix this
    /// reported `cloc = 2` (one increment per node) for a one-line
    /// construct, violating `cloc <= sloc`/`cloc <= ploc` and pushing
    /// the MI comment ratio above 1 (issue #461). Reverting
    /// the per-line de-dup in `add_code_comment_line` makes the
    /// `cloc == 1` assertions fail with `2`.
    #[cfg(feature = "cpp")]
    #[test]
    fn cloc_multiple_block_comments_one_line_cpp() {
        check_metrics::<CppParser>(
            "int f(int /*a*/, int /*b*/) { return 1; }",
            "foo.cpp",
            |metric| {
                assert_eq!(metric.loc.cloc(), 1, "two inline comments => 1 cloc");
                assert!(
                    metric.loc.cloc() <= metric.loc.sloc(),
                    "cloc must not exceed sloc"
                );
                assert!(
                    metric.loc.cloc() <= metric.loc.ploc(),
                    "cloc must not exceed ploc for a single-line construct"
                );
            },
        );
    }

    /// Sibling-language coverage: `add_cloc_lines` is shared across
    /// every block-comment language, so the Rust path must behave
    /// identically to C++ (issue #461).
    #[cfg(feature = "rust")]
    #[test]
    fn cloc_multiple_block_comments_one_line_rust() {
        check_metrics::<RustParser>(
            "fn f(/*a*/ x: i32, /*b*/ y: i32) -> i32 { 1 }",
            "foo.rs",
            |metric| {
                assert_eq!(metric.loc.cloc(), 1, "two inline comments => 1 cloc");
                assert!(
                    metric.loc.cloc() <= metric.loc.sloc(),
                    "cloc must not exceed sloc"
                );
            },
        );
    }

    /// Guard against over-de-dup: a single multi-line block comment
    /// must still contribute one comment line per physical line it
    /// spans. The de-dup keys on the start row only, so the three
    /// independent continuation lines are unaffected (issue #461).
    #[cfg(feature = "cpp")]
    #[test]
    fn cloc_multiline_block_comment_counts_each_line() {
        check_metrics::<CppParser>(
            "int g() {\n  /* l1\n     l2\n     l3 */\n  return 0;\n}",
            "foo.cpp",
            |metric| {
                assert_eq!(
                    metric.loc.cloc(),
                    3,
                    "a 3-line block comment counts 3 comment lines"
                );
            },
        );
    }

    /// Two *standalone* block comments on a single physical line (no
    /// code) must count as one comment line, not one per node. #461
    /// deduped only inline co-located comments via the code-comment
    /// path; the standalone path bumped `only_comment_lines` per node,
    /// so `/*a*/ /*b*/` reported `cloc = 2` for a single line —
    /// violating `cloc <= sloc`. Reverting the per-line set in
    /// `add_only_comment_lines` makes the `cloc == 1` assertion fail
    /// with `2` (verified by reverting to `only_comment_lines += …`).
    #[cfg(feature = "cpp")]
    #[test]
    fn cloc_multiple_standalone_block_comments_one_line_cpp() {
        check_metrics::<CppParser>("/*a*/ /*b*/", "foo.cpp", |metric| {
            assert_eq!(
                metric.loc.cloc(),
                1,
                "two standalone comments on one line => 1 cloc"
            );
            assert_eq!(metric.loc.sloc(), 1);
            assert!(
                metric.loc.cloc() <= metric.loc.sloc(),
                "cloc must not exceed sloc"
            );
        });
    }

    /// Sibling-language coverage: the standalone de-dup lives in the
    /// shared `add_only_comment_lines` helper, so Rust must match C++
    /// (issue #461 follow-up).
    #[cfg(feature = "rust")]
    #[test]
    fn cloc_multiple_standalone_block_comments_one_line_rust() {
        check_metrics::<RustParser>("/*a*/ /*b*/", "foo.rs", |metric| {
            assert_eq!(
                metric.loc.cloc(),
                1,
                "two standalone comments on one line => 1 cloc"
            );
            assert_eq!(metric.loc.sloc(), 1);
            assert!(
                metric.loc.cloc() <= metric.loc.sloc(),
                "cloc must not exceed sloc"
            );
        });
    }

    /// File-level guard: a comment-only physical line followed by a
    /// real code line still counts the comment line once and never
    /// exceeds sloc, even after the per-space merge that previously
    /// summed `code_comment_lines` (and double-counted a boundary line)
    /// rather than reading the per-line set. Three standalone comments
    /// share line 1, so the whole file has exactly one comment line.
    #[cfg(feature = "cpp")]
    #[test]
    fn cloc_standalone_comments_then_code_no_double_count() {
        check_metrics::<CppParser>("/*a*/ /*b*/ /*c*/\nint x = 1;\n", "foo.cpp", |metric| {
            assert_eq!(metric.loc.sloc(), 2);
            assert_eq!(
                metric.loc.cloc(),
                1,
                "only line 1 carries comments => 1 cloc"
            );
            assert!(
                metric.loc.cloc() <= metric.loc.sloc(),
                "cloc must not exceed sloc"
            );
        });
    }

    #[cfg(feature = "irules")]
    #[test]
    fn irules_multiline_quoted_word_credits_every_row_to_ploc() {
        // Regression test for #1260, the dialect half of the Tcl fix: a
        // `quoted_word` carries no child per row, so its interior rows
        // reached neither PLOC nor CLOC and
        // `blank = sloc - ploc - cloc` claimed them.
        //
        // expected: 6 rows — `when HTTP_REQUEST {`,
        // `    set msg "line one`, `line two`, `line three"`,
        // `    log local0. $msg`, `}` — all code, none blank. lloc 3 for
        // the handler, the `set` and the `log` command.
        check_metrics::<IrulesParser>(
            "when HTTP_REQUEST {\n    set msg \"line one\nline two\nline three\"\n    log local0. $msg\n}",
            "foo.irule",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 6);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );

        // expected: 3 rows whose middle row is empty *inside* the literal —
        // `set msg "one`, ``, `three"` — code, not blank.
        check_metrics::<IrulesParser>("set msg \"one\n\nthree\"", "foo.irule", |metric| {
            assert_eq!(metric.loc.sloc(), 3);
            assert_eq!(metric.loc.ploc(), 3);
            assert_eq!(metric.loc.cloc(), 0);
            assert_eq!(metric.loc.blank(), 0);
        });
    }

    /// Interior blank lines are counted as BLANK and excluded from PLOC.
    /// sloc 6 (every line) / ploc 4 (4 code lines) / lloc 3 (handler + 2
    /// `set`s) / cloc 0 / blank 2.
    ///
    /// Also the dialect's half of the #1260 carve-out: the handler body is
    /// a `braced_word`, which the grammar parses as a script, so its blank
    /// rows stay blank — only `quoted_word` is routed to PLOC.
    #[cfg(feature = "irules")]
    #[test]
    fn irules_blank() {
        check_metrics::<IrulesParser>(
            "when X {\n\n    set x 1\n\n    set y 2\n}\n",
            "foo.irule",
            |metric| {
                assert_eq!(metric.loc.sloc(), 6);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 2);
            },
        );
    }

    /// A handler body with no blank lines reports zero BLANK. lloc 3 =
    /// handler + `set` + `log` command.
    #[cfg(feature = "irules")]
    #[test]
    fn irules_no_zero_blank() {
        check_metrics::<IrulesParser>(
            "when HTTP_REQUEST {\n    set x 1\n    log local0. $x\n}\n",
            "foo.irule",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 3);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// `#`-prefixed comment lines are counted as CLOC (iRules has no block
    /// comments, so each comment node spans exactly one line).
    ///
    /// expected: rows 0-2 are comment-only, row 3 is the sole code row.
    /// `ploc` and `sloc` are asserted, not just `cloc`/`blank`: without
    /// them this test passed all the way through #1135, which credited
    /// each of the three comment rows to PLOC as well (`ploc == 4`,
    /// `cloc + ploc == 7` against `sloc == 4`).
    #[cfg(feature = "irules")]
    #[test]
    fn irules_cloc() {
        check_metrics::<IrulesParser>(
            "# a\n# b\n# c\nwhen X { set x 1 }\n",
            "foo.irule",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 1);
                assert_eq!(metric.loc.cloc(), 3);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// LLOC counts each statement once: handler header, `if`, `set`, and the
    /// generic `log` command = 4. The `switch_arm` headers are not counted
    /// (their bodies' commands are), verified in `irules_switch_lloc`.
    #[cfg(feature = "irules")]
    #[test]
    fn irules_lloc() {
        check_metrics::<IrulesParser>(
            "when X {\n    if { $a } {\n        set x 1\n    }\n    log local0. done\n}\n",
            "foo.irule",
            |metric| {
                assert_eq!(metric.loc.lloc(), 4);
            },
        );
    }

    /// A command inside `[...]` (`command_substitution`) is a sub-expression,
    /// not a top-level statement, so it does not add to LLOC. Here lloc 2 =
    /// handler + `set`; the inner `expr` is NOT counted. Removing the
    /// `CommandSubstitution` guard would push lloc to 3 — this is the loc
    /// gating-decision regression test.
    #[cfg(feature = "irules")]
    #[test]
    fn irules_no_command_substitution_lloc() {
        check_metrics::<IrulesParser>(
            "when X {\n    set y [expr { 1 + 2 }]\n}\n",
            "foo.irule",
            |metric| {
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
    }

    /// `switch` counts once; each arm's *body* command counts, but the
    /// `switch_arm` pattern/body pair itself is not a logical line. lloc 4 =
    /// handler + `switch` + two `set`s (one per arm body).
    #[cfg(feature = "irules")]
    #[test]
    fn irules_switch_lloc() {
        check_metrics::<IrulesParser>(
            "when X {\n    switch $h {\n        a { set r 1 }\n        b { set r 2 }\n    }\n}\n",
            "foo.irule",
            |metric| {
                assert_eq!(metric.loc.lloc(), 4);
            },
        );
    }

    /// A `proc` definition and its `return` command are each one logical
    /// line: lloc 2.
    #[cfg(feature = "irules")]
    #[test]
    fn irules_proc_lloc() {
        check_metrics::<IrulesParser>(
            "proc f { a } {\n    return $a\n}\n",
            "foo.irule",
            |metric| {
                assert_eq!(metric.loc.lloc(), 2);
            },
        );
    }

    /// Objective-C blank-line accounting: two code lines separated by
    /// blank lines.
    #[cfg(feature = "objc")]
    #[test]
    fn objc_blank() {
        check_metrics::<ObjcParser>(
            "

            int a = 42;

            int b = 43;

            ",
            "foo.m",
            |metric| {
                assert_eq!(metric.loc.blank(), 1);
                insta::assert_json_snapshot!(metric.loc, @r#"
                {
                  "sloc": 3,
                  "ploc": 2,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 1,
                  "dloc": 0,
                  "sloc_average": 3.0,
                  "ploc_average": 2.0,
                  "lloc_average": 2.0,
                  "cloc_average": 0.0,
                  "blank_average": 1.0,
                  "dloc_average": 0.0,
                  "sloc_min": 3,
                  "sloc_max": 3,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 2,
                  "ploc_max": 2,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 1,
                  "blank_max": 1,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#);
            },
        );
    }

    /// Objective-C comment accounting: a block comment and a line
    /// comment each contribute to `cloc`.
    #[cfg(feature = "objc")]
    #[test]
    fn objc_cloc() {
        check_metrics::<ObjcParser>(
            "/* Block comment
            still the block */
            // Line comment
            int a = 42; // trailing",
            "foo.m",
            |metric| {
                insta::assert_json_snapshot!(metric.loc, @r#"
                {
                  "sloc": 4,
                  "ploc": 1,
                  "lloc": 1,
                  "cloc": 4,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 4.0,
                  "ploc_average": 1.0,
                  "lloc_average": 1.0,
                  "cloc_average": 4.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 4,
                  "sloc_max": 4,
                  "cloc_min": 4,
                  "cloc_max": 4,
                  "ploc_min": 1,
                  "ploc_max": 1,
                  "lloc_min": 1,
                  "lloc_max": 1,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#);
            },
        );
    }

    /// Objective-C logical-line accounting: a method whose body has three
    /// statements. The `method_definition` opens a function space but is
    /// not itself a logical line; each statement adds one.
    #[cfg(feature = "objc")]
    #[test]
    fn objc_lloc() {
        check_metrics::<ObjcParser>(
            "@implementation Foo
- (int)bar {
    int a = 1;
    int b = 2;
    return a + b;
}
@end
",
            "foo.m",
            |metric| {
                // expected: decl `int a` (1) + decl `int b` (1) +
                // `return` (1) = 3.
                assert_eq!(metric.loc.lloc(), 3);
                insta::assert_json_snapshot!(metric.loc, @r#"
                {
                  "sloc": 7,
                  "ploc": 7,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 2.3333333333333335,
                  "ploc_average": 2.3333333333333335,
                  "lloc_average": 1.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 5,
                  "sloc_max": 7,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 5,
                  "ploc_max": 7,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#);
            },
        );
    }

    /// Objective-C for-header gating: the `int i = 0` declaration in a
    /// classic `for` init slot is part of the `for` statement's logical
    /// line and must NOT add a second one (mirrors the C / C++ gate).
    /// Reverting the declaration's loop-header gate would push lloc from
    /// 2 to 3.
    #[cfg(feature = "objc")]
    #[test]
    fn objc_no_declaration_in_for_header_lloc() {
        check_metrics::<ObjcParser>(
            "@implementation Foo
- (void)bar {
    for (int i = 0; i < 10; ++i) {
        [self use:i];
    }
}
@end
",
            "foo.m",
            |metric| {
                // expected: for-statement (1) + body expression
                // `[self use:i]` (1) = 2. The header `int i = 0`
                // declaration is gated out; without the gate this is 3.
                assert_eq!(metric.loc.lloc(), 2);
                insta::assert_json_snapshot!(metric.loc, @r#"
                {
                  "sloc": 7,
                  "ploc": 7,
                  "lloc": 2,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 2.3333333333333335,
                  "ploc_average": 2.3333333333333335,
                  "lloc_average": 0.6666666666666666,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 5,
                  "sloc_max": 7,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 5,
                  "ploc_max": 7,
                  "lloc_min": 2,
                  "lloc_max": 2,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#);
            },
        );
    }

    #[cfg(feature = "objc")]
    #[test]
    fn objc_at_directives_lloc() {
        // The only ObjC-specific LLOC work the impl does beyond the C
        // inheritance: `@synchronized` is a dedicated `synchronized_statement`
        // node (counts as a logical line), but `@autoreleasepool` emits
        // only a keyword token with no wrapping node, so its *header* adds
        // nothing and only its inner statements count.
        check_metrics::<ObjcParser>(
            "@implementation Foo
- (void)bar {
    @synchronized (self) {
        [self use];
    }
    @autoreleasepool {
        [self use];
    }
}
@end
",
            "foo.m",
            |metric| {
                // expected: @synchronized statement (1) + its body
                // `[self use]` (1) + the @autoreleasepool body `[self use]`
                // (1) = 3. The `@autoreleasepool` header contributes no
                // logical line (it has no node); if it did, this would be 4.
                assert_eq!(metric.loc.lloc(), 3);
                insta::assert_json_snapshot!(metric.loc, @r#"
                {
                  "sloc": 10,
                  "ploc": 10,
                  "lloc": 3,
                  "cloc": 0,
                  "blank": 0,
                  "dloc": 0,
                  "sloc_average": 3.3333333333333335,
                  "ploc_average": 3.3333333333333335,
                  "lloc_average": 1.0,
                  "cloc_average": 0.0,
                  "blank_average": 0.0,
                  "dloc_average": 0.0,
                  "sloc_min": 8,
                  "sloc_max": 10,
                  "cloc_min": 0,
                  "cloc_max": 0,
                  "ploc_min": 8,
                  "ploc_max": 10,
                  "lloc_min": 3,
                  "lloc_max": 3,
                  "blank_min": 0,
                  "blank_max": 0,
                  "dloc_min": 0,
                  "dloc_max": 0
                }
                "#);
            },
        );
    }

    /// Analyses `source` byte-for-byte as Rust.
    ///
    /// Goes through `metrics_verbatim` rather than `check_metrics`
    /// because the #1051 cases end at EOF; see that helper for why.
    #[cfg(feature = "rust")]
    fn rust_loc(source: &[u8]) -> Stats {
        metrics_verbatim(crate::LANG::Rust, source, crate::MetricsOptions::default()).loc
    }

    /// #1051: a Rust doc comment ending at EOF has no trailing newline for
    /// the scanner to consume, so its `LineComment` node ends on its own
    /// start row and discounting a row underflowed. On row 0 that panicked
    /// (debug: the subtraction; release: a hash-table capacity overflow in
    /// `add_only_comment_lines`). On any later row release did not crash —
    /// it silently reported one `cloc` too few.
    #[cfg(feature = "rust")]
    #[test]
    fn rust_doc_comment_at_eof_does_not_underflow() {
        // `end == start == 0` — underflowed at the subtraction itself.
        // expected: the sole row is one comment-only line, no code.
        let outer = rust_loc(b"/// x");
        assert_eq!(outer.cloc(), 1);
        assert_eq!(outer.ploc(), 0);

        let inner = rust_loc(b"//! x");
        assert_eq!(inner.cloc(), 1);
        assert_eq!(inner.ploc(), 0);

        // `end == start > 0` — the subtraction succeeded but drove `end`
        // below `start`. Release silently counted `cloc == 0` here.
        // expected: row 0 is code, row 1 is comment-only.
        let after_code = rust_loc(b"fn f(){}\n/// x");
        assert_eq!(after_code.cloc(), 1);
        assert_eq!(after_code.ploc(), 1);

        // Two doc comments, the second at EOF: both rows are comment-only.
        // Pre-fix release reported 1 here, not 2.
        assert_eq!(rust_loc(b"/// a\n/// b").cloc(), 2);

        // A doc comment sharing its row with code. `let` is not valid at
        // file scope, but tree-sitter parses it as a clean `let_declaration`
        // + `line_comment`, which is the only way to reach the
        // comment-after-code branch (no *valid* Rust puts `///` after code).
        let trailing = rust_loc(b"let x = 1; /// d");
        assert_eq!(trailing.cloc(), 1);
        assert_eq!(trailing.ploc(), 1);
    }

    /// A doc comment at EOF must count exactly like a plain line comment at
    /// EOF. The `DocComment` adjustment exists only to discount the newline
    /// the scanner consumes; at EOF there is none to discount, so the two
    /// shapes are indistinguishable for LOC purposes.
    #[cfg(feature = "rust")]
    #[test]
    fn rust_doc_comment_at_eof_matches_plain_comment() {
        let plain = rust_loc(b"// x");
        // Pin the baseline absolutely too: parity alone would still hold if
        // both sides moved together, and would then read as a regression
        // when the un-newline-terminated `sloc` accounting is corrected.
        assert_eq!(plain.cloc(), 1);
        assert_eq!(plain.ploc(), 0);

        for doc in [&b"/// x"[..], &b"//! x"[..]] {
            let doc = rust_loc(doc);
            assert_eq!(doc.cloc(), plain.cloc());
            assert_eq!(doc.ploc(), plain.ploc());
            assert_eq!(doc.sloc(), plain.sloc());
            assert_eq!(doc.blank(), plain.blank());
        }
    }

    /// The newline-terminated path must stay unchanged by the #1051 guard.
    /// A `DocComment` node really does span one row more than it renders
    /// whenever the scanner consumed a newline, and that row must still be
    /// excluded — otherwise the guard would silently become a no-op and
    /// inflate CLOC for every doc-commented Rust file.
    #[cfg(feature = "rust")]
    #[test]
    fn rust_doc_comment_with_trailing_newline_still_discounts_the_row() {
        // expected: one rendered comment row, not two.
        assert_eq!(rust_loc(b"/// x\n").cloc(), 1);
        // expected: two consecutive doc comments are two rows, not four.
        assert_eq!(rust_loc(b"/// a\n/// b\n").cloc(), 2);

        // The common real-world shape: doc comment attached to an item.
        // expected: row 0 comment-only, row 1 code.
        let documented = rust_loc(b"/// doc\nfn f() {}\n");
        assert_eq!(documented.cloc(), 1);
        assert_eq!(documented.ploc(), 1);
    }

    /// CRLF is the boundary the guard must *not* fire on. `\r` is ordinary
    /// content to `process_line_doc_content`, so it consumes the following
    /// `\n` and the node does span an extra row — the discount is still
    /// owed. A lone trailing `\r` at EOF is the opposite case. Without this,
    /// a future grammar bump that stops consuming the newline would leave
    /// every LF test passing while the discount silently became dead code.
    #[cfg(feature = "rust")]
    #[test]
    fn rust_doc_comment_crlf_still_discounts_the_row() {
        // Newline consumed despite the `\r`: discount applies.
        assert_eq!(rust_loc(b"/// x\r\n").cloc(), 1);
        // expected: row 0 code, row 1 comment-only.
        let after_code = rust_loc(b"fn f(){}\r\n/// x");
        assert_eq!(after_code.cloc(), 1);
        assert_eq!(after_code.ploc(), 1);
        // Lone `\r`, then EOF: no newline consumed, so no discount is owed.
        assert_eq!(rust_loc(b"/// x\r").cloc(), 1);
    }

    /// One-line, deliberately un-newline-terminated source, one entry per
    /// language whose `Loc` implementation is not a documented no-op.
    ///
    /// `sloc` is computed once, in the shared [`Sloc`], from the unit
    /// span the grammar hands us — so the only per-language variable is
    /// where each grammar puts the root node's end position. #1067 was
    /// possible precisely because that position was assumed rather than
    /// read, so the sweep is exhaustive rather than a sample: a future
    /// grammar whose root does *not* run to end-of-input has to show up
    /// here rather than silently lose a row.
    ///
    /// `Preproc` and `Ccomment` are excluded, but not because they are
    /// exempt from the rule. Their `Loc` impls are no-ops
    /// (`implement_metric_trait!(Loc, PreprocCode, CcommentCode)`, #188),
    /// so the *node-accumulated* sub-metrics are 0 by design — yet
    /// `sloc` is not node-accumulated: the walker anchors every Unit's
    /// row span at finalization, their synthetic Unit root included, so
    /// they carry a real span and drift with #1067 exactly as the
    /// languages below do. What they cannot join is the second sweep, whose final
    /// `mi != 0` assertion is unreachable with `ploc == 0`. They get
    /// their own check in
    /// `no_op_loc_grammars_still_count_their_unterminated_row`.
    #[cfg(any(
        feature = "bash",
        feature = "c",
        feature = "c-family-helpers",
        feature = "cpp",
        feature = "csharp",
        feature = "elixir",
        feature = "go",
        feature = "groovy",
        feature = "irules",
        feature = "java",
        feature = "javascript",
        feature = "kotlin",
        feature = "lua",
        feature = "mozcpp",
        feature = "mozjs",
        feature = "objc",
        feature = "perl",
        feature = "php",
        feature = "python",
        feature = "ruby",
        feature = "rust",
        feature = "tcl",
        feature = "typescript",
    ))]
    const UNTERMINATED_ONE_LINERS: &[(crate::LANG, &[u8])] = &[
        (crate::LANG::Rust, b"fn main() {}"),
        (crate::LANG::C, b"int main(void) { return 0; }"),
        (crate::LANG::Cpp, b"int main() { return 0; }"),
        (crate::LANG::Mozcpp, b"int main() { return 0; }"),
        (crate::LANG::Objc, b"int main(void) { return 0; }"),
        (crate::LANG::Csharp, b"class C { void M() {} }"),
        (crate::LANG::Java, b"class C { void m() {} }"),
        (crate::LANG::Kotlin, b"fun main() {}"),
        (crate::LANG::Groovy, b"def f() {}"),
        (crate::LANG::Go, b"package main"),
        (crate::LANG::Javascript, b"function f() {}"),
        (crate::LANG::Mozjs, b"function f() {}"),
        (crate::LANG::Typescript, b"function f(): void {}"),
        (crate::LANG::Tsx, b"function f() {}"),
        (crate::LANG::Python, b"def f(): pass"),
        (crate::LANG::Ruby, b"def f; end"),
        (crate::LANG::Php, b"<?php function f() {}"),
        (crate::LANG::Perl, b"sub f { return 1; }"),
        (crate::LANG::Bash, b"f() { echo hi; }"),
        (crate::LANG::Lua, b"function f() end"),
        (crate::LANG::Tcl, b"proc f {} {}"),
        (crate::LANG::Irules, b"proc f {} {}"),
        (crate::LANG::Elixir, b"defmodule M do end"),
    ];

    /// #1067: `Sloc::sloc()` derived the unit's row count as `end - start`,
    /// which is only right when a trailing newline pushes the root node's
    /// end onto a phantom extra row. Source that stops mid-line — anything
    /// not newline-terminated — lost its final row, so a one-line file
    /// reported `sloc == 0`.
    ///
    /// Uses [`metrics_verbatim`], not `check_metrics`: the latter trims and
    /// re-appends a trailing newline, which makes this entire input class
    /// unreachable and the test vacuous (the same blind spot that hid
    /// #1051).
    #[cfg(all(
        feature = "bash",
        feature = "c",
        feature = "cpp",
        feature = "csharp",
        feature = "elixir",
        feature = "go",
        feature = "groovy",
        feature = "irules",
        feature = "java",
        feature = "javascript",
        feature = "kotlin",
        feature = "lua",
        feature = "mozcpp",
        feature = "mozjs",
        feature = "objc",
        feature = "perl",
        feature = "php",
        feature = "python",
        feature = "ruby",
        feature = "rust",
        feature = "tcl",
        feature = "typescript",
    ))]
    #[test]
    fn unterminated_one_line_file_reports_one_source_line() {
        for (lang, source) in UNTERMINATED_ONE_LINERS {
            let text = String::from_utf8_lossy(source);
            let loc = metrics_verbatim(*lang, source, MetricsOptions::default()).loc;
            assert_eq!(loc.sloc(), 1, "{lang:?} sloc for {text:?}");
            // The largest space can never be bigger than the file itself.
            assert_eq!(loc.sloc_max(), 1, "{lang:?} sloc_max for {text:?}");
            // The invariant documented on `Stats::with_cloc_sloc`: every
            // physical line is code, comment, both, or blank, so the code
            // and comment-only tallies cannot together exceed the row
            // count. `sloc == 0` broke it for any unterminated file whose
            // last line carried content.
            assert!(
                loc.cloc() + loc.ploc() <= loc.sloc(),
                "{lang:?}: cloc {} + ploc {} exceeds sloc {} for {text:?}",
                loc.cloc(),
                loc.ploc(),
                loc.sloc(),
            );
        }
    }

    /// The two grammars whose `Loc` impl is the macro's no-op still get a
    /// `sloc`, so they drift with #1067 like everything else.
    ///
    /// Their root is not a `SpaceKind::Unit`, so `metrics_inner` pushes a
    /// synthetic Unit, whose row span `anchor_unit_sloc_span` fills in at
    /// finalization — a span the no-op `compute` never touches but
    /// `Sloc::sloc()` still measures.
    /// Before #1067 an unterminated one-liner measured `0` rows here too.
    /// Kept apart from [`UNTERMINATED_ONE_LINERS`] only because the
    /// `mi != 0` half of the sweep below cannot hold with `ploc == 0`.
    #[cfg(any(
        feature = "c",
        feature = "c-family-helpers",
        feature = "cpp",
        feature = "mozcpp"
    ))]
    #[test]
    fn no_op_loc_grammars_still_count_their_unterminated_row() {
        for (lang, source) in [
            (crate::LANG::Preproc, &b"#define A 1"[..]),
            (crate::LANG::Ccomment, &b"/* c */"[..]),
        ] {
            let bare = metrics_verbatim(lang, source, MetricsOptions::default()).loc;
            assert_eq!(bare.sloc(), 1, "{lang:?} unterminated sloc");
            let mut terminated = source.to_vec();
            terminated.push(b'\n');
            let terminated = metrics_verbatim(lang, &terminated, MetricsOptions::default()).loc;
            assert_eq!(
                bare.sloc(),
                terminated.sloc(),
                "{lang:?} sloc must not depend on the trailing newline"
            );
            // The node-accumulated sub-metrics are the ones #188 zeroes.
            assert_eq!((bare.ploc(), bare.cloc(), bare.lloc()), (0, 0, 0));
        }
    }

    /// A backslash-continued `#define` body is one `PreprocArg` node
    /// spanning every continuation row, so each of those rows is PLOC.
    ///
    /// The four C-family `Loc` impls carry an identical arm for this
    /// (`tree-sitter-cpp` does not expand macros — see the comment at
    /// each site), and until #1229 only C++'s copy was exercised: the
    /// other three were the sole uncovered lines in that PR. They are
    /// deliberate clones, so a fixture for one is a fixture for all
    /// four, and `Mozcpp` in particular owns no file extension and can
    /// only be reached by naming the language.
    ///
    /// Measured, and confirmed discriminating by deleting the arm from
    /// all four modules: `ploc` is 4 with it and 3 without, the lost row
    /// being the macro's last continuation line. `sloc` is 5 (three
    /// macro rows, one blank, one `main`) and `lloc` is 1 — the single
    /// `return` statement — since a `#define` declares no statement.
    ///
    /// This fixture pins how *many* rows the arm credits, not where it
    /// stops: its body closes on `(b))`, so the node's end column is
    /// above 0 and the raw end row and `Node::end_line() - 1` name the
    /// same last row. The bound is pinned separately by
    /// [`a_dangling_macro_continuation_does_not_credit_the_row_below`].
    #[cfg(any(feature = "c", feature = "cpp", feature = "mozcpp", feature = "objc"))]
    #[test]
    fn a_continued_macro_body_counts_every_row_it_spans() {
        // Rows: 0-2 are the macro, 3 is blank, 4 is `main`.
        const CONTINUED_MACRO: &[u8] =
            b"#define SUM(a, b) \\\n    ((a) + \\\n     (b))\n\nint main(void) { return SUM(1, 2); }\n";

        // One row per language, each gated on its own feature: an
        // ungated table constructs a parser for a language the build
        // disabled and panics `LanguageDisabled`, which reads as a
        // defect in whatever was being changed rather than as a
        // configuration that cannot run this test (#1446).
        const LANGS: &[crate::LANG] = &[
            #[cfg(feature = "c")]
            crate::LANG::C,
            #[cfg(feature = "cpp")]
            crate::LANG::Cpp,
            #[cfg(feature = "mozcpp")]
            crate::LANG::Mozcpp,
            #[cfg(feature = "objc")]
            crate::LANG::Objc,
        ];
        crate::test_support::assert_fixtures_present(LANGS);

        for &lang in LANGS {
            let loc = metrics_verbatim(lang, CONTINUED_MACRO, MetricsOptions::default()).loc;
            assert_eq!(
                loc.ploc(),
                4,
                "{lang:?}: every continuation row of the macro body is code"
            );
            assert_eq!(loc.sloc(), 5, "{lang:?} sloc");
            assert_eq!(loc.lloc(), 1, "{lang:?} lloc");
            assert_eq!(loc.cloc(), 0, "{lang:?} cloc");
            assert_eq!(loc.blank(), 1, "{lang:?} blank");
        }
    }

    /// Where the `PreprocArg` arm stops: a macro body whose last
    /// continuation is a *dangling* backslash produces a node ending at
    /// column 0 of the row below, and that row is not part of the span.
    ///
    /// `Node::end_line` is what encodes the rule, so the arm derives its
    /// last row from `add_string_interior_ploc` rather than from the raw
    /// `end_row()`, which over-reads by one on exactly this shape
    /// (#1423). Every other multi-row PLOC path already went through the
    /// helper; these four arms were the last open-coded copies.
    ///
    /// Measured with `bca dump`, not read off the source text: the
    /// `preproc_arg` runs from row 0 column 10 to row 2 column 0. Rows
    /// are 0 `#define`, 1 the continuation, 2 the blank row the trailing
    /// backslash runs into, 3 `int x;`. So `ploc` is {0, 1, 3} = 3 and
    /// `blank` is 1. The raw end row credited row 2 as well, reporting
    /// `ploc 4, blank 0`.
    ///
    /// Two parts of the fixture are load-bearing rather than scenery:
    ///
    /// - **`int x;` after the macro.** `clamp_line_sets_to_span` already
    ///   drops a PLOC row past the space's own last row, so a fixture
    ///   ending on the macro reports the corrected numbers under either
    ///   spelling and discriminates nothing.
    /// - **The `    2 \` continuation row.** Nothing but the arm's
    ///   interior insert credits row 1 — `preproc_def` contributes only
    ///   its own start row — so `ploc == 3` fails if that row is ever
    ///   trimmed out of the fixture, per the fixture-decay rule in
    ///   `docs/development/testing.md`. The `blank == 1` half has no such
    ///   anchor available: deleting the dangling backslash also stops
    ///   row 2 being credited, so a revert of the bound is the only
    ///   evidence that half discriminates, and it was run.
    #[cfg(any(feature = "c", feature = "cpp", feature = "mozcpp", feature = "objc"))]
    #[test]
    fn a_dangling_macro_continuation_does_not_credit_the_row_below() {
        // Rows: 0-1 are the macro, 2 is the blank row its trailing
        // backslash runs into, 3 is `int x;`.
        const DANGLING_CONTINUATION: &[u8] = b"#define A 1 \\\n    2 \\\n\nint x;\n";

        // Gated per row for the reason
        // `a_continued_macro_body_counts_every_row_it_spans` gives.
        const LANGS: &[crate::LANG] = &[
            #[cfg(feature = "c")]
            crate::LANG::C,
            #[cfg(feature = "cpp")]
            crate::LANG::Cpp,
            #[cfg(feature = "mozcpp")]
            crate::LANG::Mozcpp,
            #[cfg(feature = "objc")]
            crate::LANG::Objc,
        ];
        crate::test_support::assert_fixtures_present(LANGS);

        for &lang in LANGS {
            let loc = metrics_verbatim(lang, DANGLING_CONTINUATION, MetricsOptions::default()).loc;
            assert_eq!(
                loc.ploc(),
                3,
                "{lang:?}: the row a dangling continuation ends *at* is not code"
            );
            assert_eq!(
                loc.blank(),
                1,
                "{lang:?}: that row is blank, not part of the macro body"
            );
            assert_eq!(loc.sloc(), 4, "{lang:?} sloc");
            assert_eq!(loc.lloc(), 1, "{lang:?} lloc");
            assert_eq!(loc.cloc(), 0, "{lang:?} cloc");
        }
    }

    /// Whether the last line ends in a newline is a formatting detail, not
    /// a property of the code — no LOC sub-metric, and therefore no MI
    /// value, may depend on it. This is the invariant #1067 violated, and
    /// it pins the fix from both sides: the newline-terminated path (the
    /// one every in-tree harness exercises) must not move either.
    ///
    /// **The invariant is now unconditional.** It used to be scoped to
    /// source containing a token: whitespace-only input collapsed most
    /// grammars' roots to a zero-width node at end-of-input, leaving
    /// `sloc` no span to measure, so `b"  "` reported one row and
    /// `b"  \n"` reported none (#1087). #1247 anchored the unit's `sloc`
    /// span to the span the unit reports, which removed that dependence
    /// on where the root node happens to start. The whitespace-only class
    /// is swept separately — it cannot ride this test, whose closing
    /// `assert_ne!` requires a non-zero MI — in
    /// [`whitespace_only_input_is_uniform_across_grammars`].
    #[cfg(all(
        feature = "bash",
        feature = "c",
        feature = "cpp",
        feature = "csharp",
        feature = "elixir",
        feature = "go",
        feature = "groovy",
        feature = "irules",
        feature = "java",
        feature = "javascript",
        feature = "kotlin",
        feature = "lua",
        feature = "mozcpp",
        feature = "mozjs",
        feature = "objc",
        feature = "perl",
        feature = "php",
        feature = "python",
        feature = "ruby",
        feature = "rust",
        feature = "tcl",
        feature = "typescript",
    ))]
    #[test]
    fn trailing_newline_does_not_change_loc_or_mi() {
        for (lang, source) in UNTERMINATED_ONE_LINERS {
            let text = String::from_utf8_lossy(source);
            let bare = metrics_verbatim(*lang, source, MetricsOptions::default());
            let mut newline_terminated = source.to_vec();
            newline_terminated.push(b'\n');
            let terminated =
                metrics_verbatim(*lang, &newline_terminated, MetricsOptions::default());

            assert_eq!(
                bare.loc.sloc(),
                terminated.loc.sloc(),
                "{lang:?} sloc {text:?}"
            );
            assert_eq!(
                bare.loc.ploc(),
                terminated.loc.ploc(),
                "{lang:?} ploc {text:?}"
            );
            assert_eq!(
                bare.loc.cloc(),
                terminated.loc.cloc(),
                "{lang:?} cloc {text:?}"
            );
            assert_eq!(
                bare.loc.lloc(),
                terminated.loc.lloc(),
                "{lang:?} lloc {text:?}"
            );
            assert_eq!(
                bare.loc.blank(),
                terminated.loc.blank(),
                "{lang:?} blank {text:?}"
            );
            // The MI knock-on: `mi::Stats::is_empty` short-circuits to
            // 0.0 on an empty size term, so before the fix every unterminated
            // one-liner reported MI 0 while its newline-terminated twin
            // reported a real score. Inputs are now identical, so the
            // three formulas agree bit-for-bit.
            assert_eq!(
                bare.mi.original(),
                terminated.mi.original(),
                "{lang:?} mi {text:?}"
            );
            assert_eq!(
                bare.mi.sei(),
                terminated.mi.sei(),
                "{lang:?} mi.sei {text:?}"
            );
            assert_eq!(
                bare.mi.visual_studio(),
                terminated.mi.visual_studio(),
                "{lang:?} mi.visual_studio {text:?}",
            );
            assert_ne!(bare.mi.original(), 0.0, "{lang:?} mi must not be zeroed");
        }
    }

    /// The second #1067 symptom: `b"fn f(){}\n/// x"` reported `sloc == 1`
    /// with `ploc == 1` *and* `cloc == 1`, so `cloc + ploc > sloc`. The
    /// file has two rows; only the missing one made the sums disagree.
    #[cfg(feature = "rust")]
    #[test]
    fn unterminated_trailing_comment_upholds_the_cloc_ploc_invariant() {
        // expected: row 0 is code, row 1 is comment-only, nothing blank.
        let loc = rust_loc(b"fn f(){}\n/// x");
        assert_eq!(loc.sloc(), 2);
        assert_eq!(loc.ploc(), 1);
        assert_eq!(loc.cloc(), 1);
        assert_eq!(loc.blank(), 0);
    }

    /// Degenerate inputs, pinned so the end-column rule in
    /// `Node::end_line` cannot drift into fabricating rows for files
    /// that have none.
    #[cfg(feature = "rust")]
    #[test]
    fn degenerate_inputs_report_their_real_row_count() {
        // No bytes, no rows.
        assert_eq!(rust_loc(b"").sloc(), 0);
        // One row of whitespace, unterminated: the root node is empty but
        // sits at column 3, so the row is real and counts as blank.
        let spaces = rust_loc(b"   ");
        assert_eq!(spaces.sloc(), 1);
        assert_eq!(spaces.blank(), 1);
        // Newline-terminated whitespace was the #1087 carve-out: most
        // grammars collapse the root to a zero-width node at end-of-input
        // (`(1, 0)..(1, 0)` for `"\n"`), so the measured span had no rows
        // left to attribute and `sloc` was 0 for a file that plainly has
        // one. #1247 retired that: the unit's `sloc` span is now anchored
        // to the span the unit *reports*, which #1195 already anchored at
        // line 1, so a collapsed root no longer costs the file its rows.
        let one = rust_loc(b"\n");
        assert_eq!((one.sloc(), one.ploc(), one.blank()), (1, 0, 1));
        let two = rust_loc(b"\n\n");
        assert_eq!((two.sloc(), two.ploc(), two.blank()), (2, 0, 2));
    }

    /// Every grammar whose `Loc` behaviour this module owns, including the
    /// two whose `compute` is the `implement_metric_trait!` no-op.
    ///
    /// [`UNTERMINATED_ONE_LINERS`] carries a fixture per language because
    /// its sweeps need parseable code; the whitespace-only sweep needs
    /// only the language, and must not omit `Preproc`/`Ccomment` — their
    /// synthetic Unit root is anchored like any other, so they carry a
    /// real span and answer the #1087/#1247 question too.
    #[cfg(any(
        feature = "bash",
        feature = "c",
        feature = "c-family-helpers",
        feature = "cpp",
        feature = "csharp",
        feature = "elixir",
        feature = "go",
        feature = "groovy",
        feature = "irules",
        feature = "java",
        feature = "javascript",
        feature = "kotlin",
        feature = "lua",
        feature = "mozcpp",
        feature = "mozjs",
        feature = "objc",
        feature = "perl",
        feature = "php",
        feature = "python",
        feature = "ruby",
        feature = "rust",
        feature = "tcl",
        feature = "typescript",
    ))]
    fn all_loc_grammars() -> impl Iterator<Item = crate::LANG> {
        UNTERMINATED_ONE_LINERS
            .iter()
            .map(|(lang, _)| *lang)
            .chain([crate::LANG::Preproc, crate::LANG::Ccomment])
    }

    /// #1087 accepted whitespace-only source as the one input class where
    /// a trailing newline moved `sloc` — twenty grammars collapse the root
    /// to a zero-width node at end-of-input, so `"  "` reported one row
    /// and `"  \n"` reported none, while five grammars (Elixir, Tcl,
    /// iRules, Preproc, Ccomment) kept the span and were newline-
    /// independent already. This sweep was written to pin both halves.
    ///
    /// #1247 removed the premise. The carve-out was a consequence of
    /// measuring the unit's `sloc` span from the root node's first token;
    /// once that span is anchored to the one the unit *reports* (#1195
    /// anchored the reported span at line 1), a collapsed root no longer
    /// erases the file's rows and every grammar answers alike. The sweep
    /// stays, with the split list retired: it now pins the *absence* of a
    /// per-grammar difference, which is the property a future grammar bump
    /// or walker change could still break.
    ///
    /// The unterminated side is unchanged and was always uniform: every
    /// grammar reports the row, as one blank line.
    #[cfg(all(
        feature = "bash",
        feature = "c",
        any(
            feature = "c",
            feature = "c-family-helpers",
            feature = "cpp",
            feature = "mozcpp"
        ),
        feature = "cpp",
        feature = "csharp",
        feature = "elixir",
        feature = "go",
        feature = "groovy",
        feature = "irules",
        feature = "java",
        feature = "javascript",
        feature = "kotlin",
        feature = "lua",
        feature = "mozcpp",
        feature = "mozjs",
        feature = "objc",
        feature = "perl",
        feature = "php",
        feature = "python",
        feature = "ruby",
        feature = "rust",
        feature = "tcl",
        feature = "typescript",
    ))]
    #[test]
    fn whitespace_only_input_is_uniform_across_grammars() {
        // Spaces and tabs both, so a grammar that lexes one as extra and
        // the other as an error token cannot hide behind the sweep.
        for bare in [&b"  "[..], b"\t\t"] {
            let mut newline_terminated = bare.to_vec();
            newline_terminated.push(b'\n');
            for lang in all_loc_grammars() {
                let text = String::from_utf8_lossy(bare);
                let unterminated = metrics_verbatim(lang, bare, MetricsOptions::default()).loc;
                let terminated =
                    metrics_verbatim(lang, &newline_terminated, MetricsOptions::default()).loc;

                assert_eq!(
                    (unterminated.sloc(), unterminated.blank()),
                    (1, 1),
                    "{lang:?}: unterminated {text:?} is one blank row for every grammar"
                );

                assert_eq!(
                    (terminated.sloc(), terminated.blank()),
                    (1, 1),
                    "{lang:?}: newline-terminated {text:?} is the same one blank \
                     row — whether the grammar collapses its root at \
                     end-of-input is no longer observable in loc (#1247)"
                );

                // Whitespace is never code and never a comment, whichever
                // side of the carve-out the grammar sits on. This is the
                // assertion #1135 broke for Tcl and iRules, whose row
                // terminator used to land in their PLOC catch-all.
                for loc in [&unterminated, &terminated] {
                    assert_eq!(
                        (loc.ploc(), loc.cloc(), loc.lloc()),
                        (0, 0, 0),
                        "{lang:?}: whitespace is neither code nor comment"
                    );
                }
            }
        }
    }

    /// #1247: the unit anchors its *reported* span at line 1 (#1195) but
    /// measured its `sloc` span from the root node's first token, so blank
    /// rows above that token counted in neither `sloc` nor `blank` — while
    /// byte-identical rows one line lower counted in both.
    ///
    /// Swept across four grammars because the per-language `Loc` impls
    /// mirror each other. Tcl is in the list because it was already
    /// *right*: its row terminator is a token child of the root, so the
    /// root already started at row 0 and Tcl reported `sloc 4` for the
    /// Rust fixture's `sloc 1`. A per-language fix would have had to know
    /// which grammars were which; the walker-level anchor does not, and
    /// Tcl is the case that catches one being applied twice.
    ///
    /// `space_verbatim`, not `check_metrics`: the shim trims leading and
    /// trailing newlines, which deletes this test's entire subject.
    #[cfg(all(feature = "c", feature = "python", feature = "rust", feature = "tcl"))]
    #[test]
    fn leading_blank_rows_count_in_the_units_sloc_and_blank() {
        #[cfg(any(feature = "c", feature = "python", feature = "rust", feature = "tcl"))]
        const LEADING_BLANKS: u64 = 3;
        for (lang, body, ploc) in [
            (crate::LANG::Rust, &b"fn a() {}\n"[..], 1),
            (crate::LANG::Python, b"def a():\n    pass\n", 2),
            (crate::LANG::C, b"int f() { return 0; }\n", 1),
            (crate::LANG::Tcl, b"puts hi\n", 1),
        ] {
            let mut source = vec![b'\n'; LEADING_BLANKS as usize];
            source.extend_from_slice(body);
            let space = space_verbatim(lang, &source, MetricsOptions::default());
            let loc = &space.metrics.loc;
            assert_eq!(
                (loc.sloc(), loc.ploc(), loc.cloc(), loc.blank()),
                (LEADING_BLANKS + ploc, ploc, 0, LEADING_BLANKS),
                "{lang:?}: the leading rows are blank, not absent"
            );
            // The disagreement the issue is named for: the unit's own
            // reported span and its `sloc` are two spellings of one
            // number, and were not before.
            assert_eq!(
                loc.sloc() as usize,
                space.end_line - space.start_line + 1,
                "{lang:?}: sloc equals the rows of the unit's reported span"
            );
        }
    }

    /// The two controls from #1247's evidence table. Both were already
    /// correct, and both are how the inconsistency was visible at all: a
    /// comment on line 1 flipped a byte-identical file from `sloc 1` to
    /// `sloc 4`, because comments are in the tree and blank rows are not.
    /// A fix that reached past the unit would move one of these.
    #[cfg(feature = "rust")]
    #[test]
    fn interior_blanks_and_leading_comments_are_unmoved_by_the_anchor() {
        // expected: rows 1 and 3 are code, row 2 is blank.
        let interior = rust_loc(b"fn a() {}\n\nfn b() {}\n");
        assert_eq!(
            (
                interior.sloc(),
                interior.ploc(),
                interior.cloc(),
                interior.blank()
            ),
            (3, 2, 0, 1)
        );
        // expected: row 1 is comment-only, rows 2-3 blank, row 4 code.
        let leading_comment = rust_loc(b"// c\n\n\nfn a() {}\n");
        assert_eq!(
            (
                leading_comment.sloc(),
                leading_comment.ploc(),
                leading_comment.cloc(),
                leading_comment.blank()
            ),
            (4, 1, 1, 2)
        );
    }

    /// The anchor is gated on `SpaceKind::Unit`, and that gate is the
    /// entire separation between "the file starts at line 1" and "every
    /// space starts at line 1". Asserted on the nested space's `sloc` as
    /// well as its span, because only the `sloc` half is new.
    #[cfg(feature = "rust")]
    #[test]
    fn the_unit_anchor_does_not_reach_nested_spaces() {
        let space = space_verbatim(
            crate::LANG::Rust,
            b"\n\n\nfn a() {\n    let x = 1;\n}\n",
            MetricsOptions::default(),
        );
        assert_eq!((space.start_line, space.end_line), (1, 6));
        assert_eq!(space.metrics.loc.sloc(), 6, "the file has six rows");
        let nested = &space.spaces[0];
        assert_eq!((nested.start_line, nested.end_line), (4, 6));
        assert_eq!(
            nested.metrics.loc.sloc(),
            3,
            "the function's own three rows, not the file's six"
        );
        assert_eq!(nested.metrics.loc.blank(), 0, "the function has no blanks");
    }

    /// `Sloc::exclude_span` records each pruned subtree's rows and
    /// `sloc()` subtracts their cardinality from the enclosing span, so
    /// widening that span at the top could in principle desynchronise
    /// the two. It cannot: the rows the anchor adds are above the first
    /// token, and no pruned subtree can overlap them. Pinned rather than
    /// argued, since the failure mode is a silent `saturating_sub` clamp
    /// to 0 rather than a panic (#722, #1247, #1417).
    #[cfg(feature = "rust")]
    #[test]
    fn exclude_tests_pruning_composes_with_the_unit_anchor() {
        // Rows 1-3 blank, 4 `fn a`, 5 blank, 6 `#[test]`, 7-9 `fn t`.
        let source = b"\n\n\nfn a() {}\n\n#[test]\nfn t() {\n    assert!(true);\n}\n";
        let kept = metrics_verbatim(
            crate::LANG::Rust,
            source,
            MetricsOptions::default().with_exclude_tests(true),
        )
        .loc;
        // The prune takes the `fn t` item's rows 7-9 and, since #1431,
        // the `#[test]` sibling on row 6 that marks it. What the anchor
        // decides is the other end: `blank` is 4 rather than 1, because
        // rows 1-3 are now inside the span the pruning subtracts from.
        assert_eq!(
            (kept.sloc(), kept.ploc(), kept.cloc(), kept.blank()),
            (5, 1, 0, 4),
            "the four pruned rows leave; the three leading blanks stay"
        );

        let unpruned = rust_loc(source);
        assert_eq!(
            (unpruned.sloc(), unpruned.ploc(), unpruned.blank()),
            (9, 5, 4),
            "the same file unpruned — the anchor is what makes both blank counts 4"
        );
    }

    /// Analyses `source` as Rust with `exclude_tests` on, byte-for-byte.
    /// `check_metrics` cannot express this: it trims and re-appends the
    /// trailing newline (destroying the row structure these fixtures are
    /// about) and its macro hard-binds `MetricsOptions`.
    ///
    /// Gated to match its three callers below, so a build without the
    /// Rust grammar has neither the tests nor an unused helper (#1446).
    #[cfg(feature = "rust")]
    fn rust_loc_pruned(source: &[u8]) -> Stats {
        metrics_verbatim(
            crate::LANG::Rust,
            source,
            crate::MetricsOptions::default().with_exclude_tests(true),
        )
        .loc
    }

    /// #1417: `Sloc::exclude_span` recorded each pruned subtree's whole
    /// span as a *count*, so a row a retained sibling also occupies was
    /// subtracted anyway and `sloc` fell below `ploc`. Both one-liner
    /// spellings from the issue reported `sloc 0, ploc 1` — one row of
    /// code in a zero-row file.
    ///
    /// The pruned and unpruned readings are identical here, and that is
    /// the clearest statement of why: the whole row survives the prune,
    /// because `fn a()` is on it. `sloc 1` for a file that is more than
    /// half test code reads as under-subtraction and is not — nothing
    /// on that row can be removed without removing `fn a()` with it.
    ///
    /// A second, separate cause used to add a row here and is worth not
    /// confusing with this one: `should_skip_subtree` matched only the
    /// *item*, and a `#[cfg(test)]` / `#[test]` attribute is an
    /// `AttributeItem` sibling of it, so the attribute was walked
    /// normally and Rust's catch-all credited its start row to PLOC — a
    /// file that was 100% test code still reported `ploc 1` (#1431, now
    /// fixed). These fixtures put the attribute on the shared row, so
    /// that fix changes neither reading: what holds row 0 here is
    /// `fn a()`, not the attribute.
    #[cfg(feature = "rust")]
    #[test]
    fn a_pruned_item_sharing_a_row_with_retained_code_keeps_the_row() {
        for source in [
            &b"fn a() {} #[cfg(test)] mod t { #[test] fn x() {} }\n"[..],
            &b"#[cfg(test)] mod t { #[test] fn x() {} } fn a() {}\n"[..],
        ] {
            let text = String::from_utf8_lossy(source);
            let pruned = rust_loc_pruned(source);
            assert_eq!(
                (pruned.sloc(), pruned.ploc(), pruned.cloc(), pruned.blank()),
                (1, 1, 0, 0),
                "pruned {text:?}"
            );

            let kept = rust_loc(source);
            assert_eq!(
                (kept.sloc(), kept.ploc(), kept.cloc(), kept.blank()),
                (1, 1, 0, 0),
                "unpruned {text:?} — the prune can remove no row here"
            );
        }
    }

    /// The discriminator against the alternative fix #1417 rejected:
    /// clamping the excluded *count* to `span - |retained rows|`.
    ///
    /// On `shared_row` the truth is `sloc 3, ploc 2, blank 1`; before
    /// the fix it read `sloc 2, blank 0`; and the clamp reads
    /// `min(1, 3 - 2) = 1`, so `sloc 2, blank 0` — no improvement at
    /// all. It buys `ploc <= sloc` by moving the error into `blank`,
    /// which is the outcome #1398's rationale warns against. Measured
    /// against the built binary before the set-based fix landed, not
    /// reasoned about. Without this fixture the fix is indistinguishable
    /// from that alternative.
    ///
    /// `own_rows` is the control, in the same test because the two must
    /// not be confusable: it genuinely excludes rows — both of the
    /// pruned item's own, since #1431 took the attribute with it — where
    /// `shared_row` excludes none, so a fix cannot buy the invariant by
    /// under-subtracting in the ordinary rustfmt layout.
    ///
    /// **`shared_row` has no fixture-decay anchor, and none exists.**
    /// The rule in `docs/development/testing.md` asks for a second axis
    /// only the excluded construct contributes to, so that trimming it
    /// out of the fixture fails this test rather than quietly hollowing
    /// it. Deleting `#[cfg(test)] mod t {}` from row 0 leaves all four
    /// numbers at `(3, 2, 0, 1)` — measured, 0 of 3,390 lib tests fail
    /// — and that is not an oversight but the claim restated: a pruned
    /// item whose only row a retained sibling also occupies is *by
    /// definition* metrically indistinguishable from not being there.
    /// Every candidate axis collapses the same way. The unpruned
    /// reading is also `(3, 2, 0, 1)`, because `mod t {}` adds no row
    /// of its own; the space tree matches too, because the prune
    /// removes the space the construct would have opened. The coverage
    /// here is the production perturbation, which was run: this test is
    /// among the failures for dropping the `ploc` subtraction, for
    /// widening `exclude_span`'s bound by one, and for both `subtract`
    /// mutations. `own_rows` is anchored in the ordinary way — trim its
    /// pruned `mod` and `sloc 2` fails.
    #[cfg(feature = "rust")]
    #[test]
    fn a_blank_row_does_not_absorb_a_phantom_exclusion() {
        // Row 0 `fn a` and the pruned `mod t`, row 1 blank, row 2 `fn b`.
        let shared_row = rust_loc_pruned(b"fn a() {} #[cfg(test)] mod t {}\n\nfn b() {}\n");
        assert_eq!(
            (
                shared_row.sloc(),
                shared_row.ploc(),
                shared_row.cloc(),
                shared_row.blank()
            ),
            (3, 2, 0, 1),
            "nothing is excluded: row 0 carries `fn a`"
        );

        // Row 0 `fn a`, row 1 blank, row 2 `#[cfg(test)]`, row 3 the
        // pruned `mod t` — rows 2 and 3 are both the prune's to take,
        // the attribute along with the item it marks (#1431).
        let own_rows = rust_loc_pruned(b"fn a() {}\n\n#[cfg(test)]\nmod t { #[test] fn x() {} }\n");
        assert_eq!(
            (
                own_rows.sloc(),
                own_rows.ploc(),
                own_rows.cloc(),
                own_rows.blank()
            ),
            (2, 1, 0, 1),
            "two of four rows excluded; only `fn a` and the blank stay"
        );
    }

    /// The *comment* half of the settle, which the fixtures above cannot
    /// reach because every one of them has `cloc 0`.
    ///
    /// `Stats::settle_excluded_rows` subtracts three sets from the
    /// pruned rows — `ploc.lines` and both `Cloc` sets — and only the
    /// first was covered: deleting **both** comment subtractions failed
    /// 0 of 3,388 lib tests, while deleting the `ploc` one failed 3. A
    /// comment sharing a row with a pruned item is retained text on that
    /// row exactly as code would be, so the row must survive the prune.
    #[cfg(feature = "rust")]
    #[test]
    fn a_comment_sharing_a_pruned_items_row_keeps_that_row() {
        // Row 0 `#[cfg(test)]`, row 1 the pruned `mod t` and a trailing
        // comment. Both rows are pruned — the attribute since #1431 —
        // but row 1 holds retained text, so only row 0 is the prune's to
        // take. `sloc 1` against `sloc 0` is exactly the comment
        // subtraction: without it both rows go and a file with a
        // surviving comment reports no lines at all.
        let loc = rust_loc_pruned(b"#[cfg(test)]\nmod t {} // note\n");
        assert_eq!(loc.sloc(), 1, "the comment row survives the prune");
        assert_eq!(loc.cloc(), 1, "the trailing comment is still counted");
        assert_eq!(loc.ploc(), 0, "no production code is left on either row");
        assert!(
            loc.ploc() <= loc.sloc(),
            "ploc {} must not exceed sloc {}",
            loc.ploc(),
            loc.sloc()
        );
    }

    /// The non-unit half of the same off-by-one. tree-sitter-perl's
    /// `function_definition` swallows the newline after the closing brace
    /// of a file's **last** `sub`, so that node's span ends at column 0 of
    /// a row it does not occupy. The old unconditional `+ 1` credited that
    /// row, inflating the last sub of every Perl file by one line — here,
    /// reporting a 3-row `sub` as 4.
    #[cfg(feature = "perl")]
    #[test]
    fn perl_last_sub_does_not_absorb_the_trailing_newline() {
        // Two identical 3-row subs; only the second hits the quirk.
        let space = space_verbatim(
            crate::LANG::Perl,
            b"sub f {\n    return 1;\n}\nsub g {\n    return 2;\n}\n",
            MetricsOptions::default(),
        );
        assert_eq!(space.metrics.loc.sloc(), 6, "the file has six rows");
        let subs: Vec<u64> = space
            .spaces
            .iter()
            .map(|child| child.metrics.loc.sloc())
            .collect();
        assert_eq!(subs, vec![3, 3], "both subs occupy three rows");
    }

    /// #1398, whose mechanism [`Stats::clamp_line_sets_to_span`]
    /// documents: a recovery token starting one row past end-of-input
    /// reached a catch-all's leaf branch and became a line of code, so
    /// `ploc` came out one above `sloc`.
    ///
    /// The assertion is exact equality with the *unchanged* `sloc`, in
    /// both directions. `ploc <= sloc` alone would also be satisfied by
    /// a clamp wide enough to delete real code rows, and every fixture
    /// here is all-code, so `ploc == sloc` is the only passing value.
    ///
    /// Each row additionally asserts the tree still holds a node past
    /// the file's last row. Without that anchor every fixture decays
    /// into an ordinary all-code file the moment someone edits the
    /// source string, and `ploc == sloc` is then true of any
    /// well-formed input — measured: replacing all fifteen fixtures
    /// with well-formed sources of the same row count leaves this test
    /// green. The phantom node *is* the subject, so it is the axis to
    /// anchor on (`docs/development/testing.md`, "Perturb the fixture as
    /// well as the production line").
    ///
    /// Writing that anchor as `has_error()` — the obvious choice — is
    /// wrong, and finding out why is worth the paragraph: Ruby's
    /// `x = <<~DOC\na\n` parses with **no error node at all**, and
    /// still gets a zero-width `heredoc_end` at `(3, 1)` of a two-row
    /// file. A grammar need not report failure to hand back a span it
    /// cannot honour, which is half of why this defect survived.
    ///
    /// `metrics_verbatim`, not `check_metrics`, for a duller reason
    /// than #1051's: a `LANG`-keyed table cannot dispatch the generic
    /// `check_metrics::<T>` shim, and that shim's `fn` callback returns
    /// nothing. Every fixture here is already a fixed point of the
    /// trailing-newline normalisation, so — measured — a
    /// `check_metrics` twin of any of these rows fails against unfixed
    /// code too. This is *not* the EOF class both harnesses hide.
    #[cfg(any(
        feature = "bash",
        feature = "c",
        feature = "cpp",
        feature = "elixir",
        feature = "groovy",
        feature = "lua",
        feature = "mozcpp",
        feature = "objc",
        feature = "perl",
        feature = "ruby",
    ))]
    #[test]
    fn a_recovery_token_past_the_span_is_not_a_code_row() {
        // Every fixture that reproduced the defect, one row per
        // language, as `(language, source, rows the file has, ploc
        // before #1398)`. That last column is what makes this a
        // regression test rather than a restatement of the fixed
        // behaviour: a reviewer can see which row the assertion is
        // about, and it is one above `sloc` in every case.
        //
        // Four unrelated recovery shapes are represented, which is the
        // argument for one clamp over ten per-arm skips: a heredoc
        // whose terminator never arrives (Bash, Perl, Ruby), an
        // unterminated string delimiter (Elixir, Lua, Groovy), an
        // unclosed bracket (Ruby's `%w[`), and a dangling line
        // continuation (the C family, where the `\` splices a row that
        // is not there).
        const FIXTURES: &[(crate::LANG, &[u8], u64, u64)] = &[
            #[cfg(feature = "bash")]
            (crate::LANG::Bash, b"cat <<DOC\na\n", 2, 3),
            #[cfg(feature = "c")]
            (crate::LANG::C, b"int x = \\\n", 1, 2),
            #[cfg(feature = "cpp")]
            (crate::LANG::Cpp, b"int x = \\\n", 1, 2),
            #[cfg(feature = "mozcpp")]
            (crate::LANG::Mozcpp, b"int x = \\\n", 1, 2),
            #[cfg(feature = "objc")]
            (crate::LANG::Objc, b"int x = \\\n", 1, 2),
            // The issue's reproduction spells this `x = "abc\n\n\n`;
            // the trailing blank rows never reach the parser, because
            // `normalize_line_endings` collapses a run of trailing
            // newlines to one before any file-based caller sees it.
            #[cfg(feature = "elixir")]
            (crate::LANG::Elixir, b"x = \"abc\n", 1, 2),
            #[cfg(feature = "elixir")]
            (crate::LANG::Elixir, b"x = \"\"\"\nabc\n", 2, 3),
            #[cfg(feature = "elixir")]
            (crate::LANG::Elixir, b"x = ~s(\n", 1, 2),
            // Not a truncation, and the only row here reachable from a
            // file nobody cut short: Elixir comments with `#`, so a
            // C-style block comment is a whole-line parse failure. The
            // shape reaches the same phantom row, which is the point —
            // "malformed" is not a synonym for "truncated".
            #[cfg(feature = "elixir")]
            (crate::LANG::Elixir, b"/* block */\n", 1, 2),
            #[cfg(feature = "groovy")]
            (crate::LANG::Groovy, b"def x = \"\"\"abc\n", 1, 2),
            #[cfg(feature = "lua")]
            (crate::LANG::Lua, b"x = \"abc\n", 1, 2),
            #[cfg(feature = "lua")]
            (crate::LANG::Lua, b"x = 'abc\n", 1, 2),
            #[cfg(feature = "perl")]
            (crate::LANG::Perl, b"my $x = <<DOC;\na\n", 2, 3),
            #[cfg(feature = "ruby")]
            (crate::LANG::Ruby, b"x = <<~DOC\na\n", 2, 3),
            #[cfg(feature = "ruby")]
            (crate::LANG::Ruby, b"x = %w[\n", 1, 2),
        ];

        crate::test_support::assert_fixtures_present(FIXTURES);
        for &(lang, source, rows, ploc_before_1398) in FIXTURES {
            let text = String::from_utf8_lossy(source);
            // The anchor: the tree still contains a node starting past
            // the file's last row. That node *is* this test's subject,
            // so an edit that repaired the fixture — or a grammar bump
            // that stopped emitting the phantom — fails here rather
            // than leaving the metric assertions true for an unrelated
            // reason.
            //
            // Not `has_error()`, which would be the obvious anchor and
            // is wrong: `x = <<~DOC\na\n` parses **cleanly** in Ruby,
            // phantom `heredoc_end` at `(3, 1)` and all. A clean parse
            // is not evidence of an in-span tree, which is half of why
            // this defect went unnoticed.
            let ast = crate::Ast::parse(crate::Source::new(lang, source))
                .expect("an enabled language parses, error tree or not");
            let mut stack = vec![ast.root_node()];
            let mut phantom = None;
            while let Some(node) = stack.pop() {
                if node.start_row() as u64 >= rows {
                    phantom = Some(node.start_row());
                    break;
                }
                stack.extend(node.children());
            }
            assert!(
                phantom.is_some(),
                "{lang:?}: {text:?} no longer produces a node past row {rows}, \
                 so it no longer exercises #1398"
            );

            let loc = metrics_verbatim(lang, source, MetricsOptions::default()).loc;
            assert_eq!(loc.sloc(), rows, "{lang:?}: {text:?} occupies {rows} rows");
            assert_eq!(
                loc.ploc(),
                rows,
                "{lang:?}: every row of {text:?} is code and no row past it is \
                 (was {ploc_before_1398} before #1398)"
            );
            // One-sided, unlike the two above: every fixture is all
            // code, so this cannot catch a clamp that over-reaches into
            // the comment sets — an over-reach can only leave 0 at 0.
            // What it does pin is the other direction, a future change
            // that files the phantom row as a *comment* instead. The
            // CLOC half of the clamp is covered by
            // `an_unterminated_pod_block_does_not_comment_a_row_past_eof`,
            // which is its only guard.
            assert_eq!((loc.cloc(), loc.blank()), (0, 0), "{lang:?}: {text:?}");
        }
    }

    /// The `span == 0` arm of [`Stats::clamp_line_sets_to_span`] clears
    /// both line sets, so its precondition — that no walk arrives here
    /// holding a row — is the thing worth pinning. Nothing else can:
    /// the two assertions at the end of that function compare against
    /// `span`, which the clear forces to `0 <= 0` whatever it destroyed.
    ///
    /// This test used to assert the clearing itself, seeding row 0
    /// because it is the one row a `(0, 0)` spelling would wrongly keep.
    /// That is now covered a layer down by
    /// `line_set::tests::retain_range_inverted_empties_the_set`, which
    /// seeds `[0, 1, 400]` and asserts row 0 specifically is gone — so
    /// the seed here is free to become what it always described: the
    /// state the guard exists to reject.
    ///
    /// A fixture cannot reach this branch with a populated set at all —
    /// `span == 0` needs a space opened on a genuinely zero-width node
    /// at column 0, and every `is_func_space` matches compound
    /// productions — so seeding `Stats` directly is the only shape that
    /// can (`docs/development/testing.md`, "Pair any end-to-end test with a
    /// direct unit test on the function whose contract is verified").
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "zero-span space reached the clamp holding")]
    fn a_zero_span_holding_rows_trips_the_guard() {
        let mut stats = Stats::default();
        // The empty file's span: `0..0`, covering no row at all.
        stats.init_unit_span(0, 0);
        stats.ploc.lines.insert(0);
        assert_eq!((stats.sloc(), stats.ploc()), (0, 1));

        stats.clamp_line_sets_to_span();
    }

    /// The companion to the guard above: an *empty* zero-span space is
    /// the state every real walk arrives in, and it must pass through
    /// the clamp untouched rather than trip the assertion.
    #[test]
    fn a_zero_span_without_rows_clamps_cleanly() {
        let mut stats = Stats::default();
        stats.init_unit_span(0, 0);

        stats.clamp_line_sets_to_span();

        assert_eq!(
            (stats.sloc(), stats.ploc(), stats.cloc()),
            (0, 0, 0),
            "a span of no rows retains no row"
        );
    }

    /// The phantom row lands on whichever space was open when the
    /// recovery token was visited, so the contract has to hold per
    /// space and not only on the file. Elixir's unterminated `do` block
    /// is the case that separates the two: before #1398 the `defmodule`
    /// space reported `ploc 2` against its own `sloc 1`, and so did the
    /// unit, and a unit-only clamp would have left the nested space
    /// wrong while the file read as fixed.
    ///
    /// `space_verbatim`, not `metrics_verbatim`: the claim is about the
    /// nested space, whose numbers the root aggregate unions away.
    #[cfg(feature = "elixir")]
    #[test]
    fn the_clamp_reaches_a_nested_space_not_only_the_unit() {
        let space = space_verbatim(
            crate::LANG::Elixir,
            b"defmodule M do\n",
            MetricsOptions::default(),
        );
        assert_eq!(
            (space.metrics.loc.sloc(), space.metrics.loc.ploc()),
            (1, 1),
            "the unit is one row, all code"
        );
        let module = space
            .spaces
            .first()
            .expect("the `defmodule` opens a space even unterminated");
        assert_eq!(module.name.as_deref(), Some("M"));
        assert_eq!(
            (module.metrics.loc.sloc(), module.metrics.loc.ploc()),
            (1, 1),
            "the module's own space is one row too — `ploc` was 2 before #1398"
        );
    }

    /// The same phantom row reaches CLOC, which has its own contract:
    /// `cloc > sloc` pushes MI's comments percentage above 100%, the
    /// defect #461 fixed for co-located comments and left open for a
    /// comment node ending past end-of-input. An unterminated Perl POD
    /// block is the reproduction the #1398 sweep turned up — two rows,
    /// `cloc 3`.
    ///
    /// Pinned alongside the PLOC sweep because the clamp covers all
    /// three line sets in one pass; without this row the CLOC half of
    /// `Stats::clamp_line_sets_to_span` has no test.
    #[cfg(feature = "perl")]
    #[test]
    fn an_unterminated_pod_block_does_not_comment_a_row_past_eof() {
        let loc =
            metrics_verbatim(crate::LANG::Perl, b"=pod\nabc\n", MetricsOptions::default()).loc;
        // expected: both rows are POD, so both are comment-only and
        // neither is code or blank. `cloc` was 3 before #1398.
        assert_eq!((loc.sloc(), loc.cloc()), (2, 2));
        assert_eq!((loc.ploc(), loc.blank()), (0, 0));
    }

    /// #1135: Tcl and its iRules dialect are the only grammars here that
    /// surface the row terminator as a token child of the root. `LF`'s
    /// start row is the row it *terminates*, so the `_` catch-all in
    /// their `Loc` impls inserted that row into PLOC — turning every
    /// comment-only and whitespace-only row into a line of code.
    ///
    /// A wholly empty row never showed the defect: the `LF` that starts
    /// on it is the one tree-sitter collapses at end-of-input. A row of
    /// *whitespace* does, and trailing whitespace on an otherwise blank
    /// line is ordinary in real source — which is what makes the two
    /// spellings' disagreement the sharpest assertion here.
    ///
    /// Uses [`metrics_verbatim`] so the fixtures reach the parser
    /// byte-for-byte; `check_metrics` rewrites the trailing newline.
    #[cfg(all(feature = "irules", feature = "tcl"))]
    #[test]
    fn tcl_family_does_not_count_terminator_rows_as_code() {
        for lang in [crate::LANG::Tcl, crate::LANG::Irules] {
            // Three rows: code, whitespace-only, code.
            let padded = metrics_verbatim(
                lang,
                b"proc f {} {}\n   \nproc g {} {}\n",
                MetricsOptions::default(),
            )
            .loc;
            assert_eq!(padded.sloc(), 3, "{lang:?} sloc");
            assert_eq!(padded.ploc(), 2, "{lang:?} ploc");
            assert_eq!(padded.blank(), 1, "{lang:?} blank");

            // Whether a blank row carries spaces is not a property of the
            // code, so the empty-row spelling must agree exactly. Pre-fix
            // this side stayed correct while the padded side reported
            // `ploc 3 / blank 0`.
            let empty = metrics_verbatim(
                lang,
                b"proc f {} {}\n\nproc g {} {}\n",
                MetricsOptions::default(),
            )
            .loc;
            assert_eq!(
                (padded.sloc(), padded.ploc(), padded.blank()),
                (empty.sloc(), empty.ploc(), empty.blank()),
                "{lang:?}: trailing whitespace on a blank row must not make it code"
            );

            // The comment-only half of the same defect. It escaped
            // `unterminated_one_line_file_reports_one_source_line`
            // because that sweep's fixtures are one-liners with no
            // comment row. The cross-language version of this case is
            // `a_comment_row_is_never_counted_as_code`; the two rows here
            // stay so the Tcl-family regression reads in one place.
            let commented = metrics_verbatim(
                lang,
                b"# lead-in\nproc f {} {}\n",
                MetricsOptions::default(),
            )
            .loc;
            assert_eq!(commented.sloc(), 2, "{lang:?} commented sloc");
            assert_eq!(commented.ploc(), 1, "{lang:?} commented ploc");
            assert_eq!(commented.cloc(), 1, "{lang:?} commented cloc");
            assert_eq!(commented.blank(), 0, "{lang:?} commented blank");
        }
    }

    /// The comment spellings to sweep for each language: the line form
    /// every language has, then the block and doc forms where one exists.
    ///
    /// Nothing here needs to be exhaustive per language — the defect this
    /// guards against is a stray *token* inside (or terminating) a
    /// comment node reaching a PLOC catch-all, which any one spelling of
    /// a comment exposes. The block and doc entries are there because
    /// those nodes have child tokens the line form does not.
    #[cfg(any(
        feature = "bash",
        feature = "c",
        feature = "cpp",
        feature = "csharp",
        feature = "elixir",
        feature = "go",
        feature = "groovy",
        feature = "irules",
        feature = "java",
        feature = "javascript",
        feature = "kotlin",
        feature = "lua",
        feature = "mozcpp",
        feature = "mozjs",
        feature = "objc",
        feature = "perl",
        feature = "php",
        feature = "python",
        feature = "ruby",
        feature = "rust",
        feature = "tcl",
        feature = "typescript",
    ))]
    fn comment_spellings(lang: crate::LANG) -> &'static [&'static str] {
        use crate::LANG::*;
        match lang {
            Python | Ruby | Bash | Elixir | Tcl | Irules | Perl => &["# c"],
            Lua => &["-- c", "--[[ c ]]"],
            Php => &["# c", "/* c */", "/** c */"],
            Rust => &["// c", "/* c */", "/// c"],
            _ => &["// c", "/* c */"],
        }
    }

    /// The entries of [`comment_spellings`] that are documentation to
    /// the language's own tool, and so bill a `dloc` row as well as a
    /// `cloc` one (#1597). Only two of the spellings above are doc
    /// markers anywhere; the full per-tool table lives in `dloc.rs`.
    #[cfg(any(
        feature = "bash",
        feature = "c",
        feature = "cpp",
        feature = "csharp",
        feature = "elixir",
        feature = "go",
        feature = "groovy",
        feature = "irules",
        feature = "java",
        feature = "javascript",
        feature = "kotlin",
        feature = "lua",
        feature = "mozcpp",
        feature = "mozjs",
        feature = "objc",
        feature = "perl",
        feature = "php",
        feature = "python",
        feature = "ruby",
        feature = "rust",
        feature = "tcl",
        feature = "typescript",
    ))]
    fn doc_comment_spellings(lang: crate::LANG) -> &'static [&'static str] {
        use crate::LANG::*;
        match lang {
            Php => &["/** c */"],
            Rust => &["/// c"],
            _ => &[],
        }
    }

    /// A comment-only row is never a physical line of code — in any
    /// language, in any comment spelling, on either side of the code.
    ///
    /// Two separate defects broke this, both by letting a token reach the
    /// `_` catch-all that ends `stats.ploc.lines.insert(start)`. In Tcl
    /// and iRules it was the row terminator, whose start row is the row
    /// it terminates (#1135). In Perl it was the `#` *inside* the
    /// `comments` node, which additionally tripped
    /// `check_comment_ends_on_code_line` into reclassifying the row from
    /// comment-only to code-and-comment (#1137).
    ///
    /// Neither was visible to the per-language `*_cloc` tests — several
    /// assert `cloc` and `blank` and leave `ploc` unpinned — nor to
    /// `unterminated_one_line_file_reports_one_source_line`, whose
    /// fixtures carry no comment row at all. Since the failure mode is
    /// structural rather than language-specific, the sweep is per
    /// language rather than a sample.
    #[cfg(all(
        feature = "bash",
        feature = "c",
        feature = "cpp",
        feature = "csharp",
        feature = "elixir",
        feature = "go",
        feature = "groovy",
        feature = "irules",
        feature = "java",
        feature = "javascript",
        feature = "kotlin",
        feature = "lua",
        feature = "mozcpp",
        feature = "mozjs",
        feature = "objc",
        feature = "perl",
        feature = "php",
        feature = "python",
        feature = "ruby",
        feature = "rust",
        feature = "tcl",
        feature = "typescript",
    ))]
    #[test]
    fn a_comment_row_is_never_counted_as_code() {
        for (lang, code) in UNTERMINATED_ONE_LINERS {
            // PHP is the one language whose code fixture must open the
            // file: outside `<?php` every row is inline HTML, so a
            // comment placed before it is not a comment at all.
            let must_lead = *lang == crate::LANG::Php;
            for &comment in comment_spellings(*lang) {
                let orders: &[bool] = if must_lead { &[false] } else { &[true, false] };
                for &comment_first in orders {
                    let mut src = Vec::new();
                    let (first, second): (&[u8], &[u8]) = if comment_first {
                        (comment.as_bytes(), code)
                    } else {
                        (code, comment.as_bytes())
                    };
                    src.extend_from_slice(first);
                    src.push(b'\n');
                    src.extend_from_slice(second);
                    src.push(b'\n');

                    let loc = metrics_verbatim(*lang, &src, MetricsOptions::default()).loc;
                    let text = String::from_utf8_lossy(&src);
                    assert_eq!(loc.sloc(), 2, "{lang:?} sloc for {text:?}");
                    assert_eq!(
                        loc.ploc(),
                        1,
                        "{lang:?} ploc for {text:?} — the comment row is not code"
                    );
                    assert_eq!(loc.cloc(), 1, "{lang:?} cloc for {text:?}");
                    assert_eq!(loc.blank(), 0, "{lang:?} blank for {text:?}");
                    // A comment row is a documentation row exactly when its
                    // spelling is a doc marker to the language's tool, or —
                    // in Go and Ruby — when it sits directly above a doc
                    // target (#1597). `doc_comment_spellings` says which of
                    // the spellings above are markers, and this sweep pins
                    // both answers for every grammar at once; `dloc.rs` has
                    // the per-tool pitfalls. Go's `package main` and Ruby's
                    // `def f; end` are doc targets, so a comment directly
                    // above either is a lead comment and documentation by
                    // position; after the code it is a dangling comment and
                    // is not. Rust and PHP bind a doc comment to the
                    // declaration after it (#1613), so one at the end of the
                    // file is not one.
                    let positional =
                        comment_first && matches!(lang, crate::LANG::Go | crate::LANG::Ruby);
                    let bound_dangling =
                        !comment_first && matches!(lang, crate::LANG::Rust | crate::LANG::Php);
                    let expected = u64::from(
                        (doc_comment_spellings(*lang).contains(&comment) && !bound_dangling)
                            || positional,
                    );
                    assert_eq!(
                        loc.dloc(),
                        expected,
                        "{lang:?} dloc for {text:?} — a doc marker, or a Go / Ruby lead comment"
                    );
                }
            }
        }
    }

    /// A `var` / `let` / `const` declaration is an executable statement and
    /// counts one LLOC, the same as Java's `LocalVariableDeclaration` and
    /// Rust's `let` (#1283 — before the fix a declarations-only file
    /// reported `lloc 0`). The fourth row is one `variable_declaration`
    /// carrying two declarators, so it counts once, not twice. The fifth row
    /// is a `using_declaration` — the grammar's third executable declaration
    /// kind, which TypeScript and TSX do not have.
    #[cfg(feature = "javascript")]
    #[test]
    fn javascript_declaration_lloc() {
        check_metrics::<JavascriptParser>(
            "var a = 1;\nlet b = 2;\nconst c = 3;\nvar d = 4, e = 5;\nusing r = open();\n",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// The classic `for (var i = 0; …)` header is part of the `ForStatement`,
    /// which already counts its own LLOC, so the header declaration must not
    /// add a second one. `for (const x of …)` and `for (var k in …)` need no
    /// carve-out at all: the grammar inlines the `const` / `var` keyword into
    /// `for_in_statement` and emits no declaration node — they are here so a
    /// carve-out wrongly widened to `ForInStatement` still has an input that
    /// notices. `var s = i;` in the loop *body* is a real logical line: the
    /// `StatementBlock` stops the ancestor walk (#1283).
    ///
    /// expected: for-statement 1 + body declaration 1 + for-of 1 + for-in 1 = 4
    #[cfg(feature = "javascript")]
    #[test]
    fn javascript_for_header_declaration_not_double_counted() {
        check_metrics::<JavascriptParser>(
            "function f(arr, obj) {\n    for (var i = 0; i < 3; i++) {\n        var s = i;\n    }\n    for (const x of arr) {}\n    for (var k in obj) {}\n}\n",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// `export const a = 1;` is one logical line, not two: the declaration
    /// nests inside the `ExportStatement`, whose arm already counted the row.
    /// The declaration inside the exported function body still counts — the
    /// `StatementBlock` stops the ancestor walk before the `ExportStatement`
    /// is reached (#1283).
    ///
    /// expected: 4 export statements + the `const c = 4;` in `f`'s body = 5
    #[cfg(feature = "javascript")]
    #[test]
    fn javascript_exported_declaration_counts_once() {
        check_metrics::<JavascriptParser>(
            "export const a = 1;\nexport let b = 2;\nexport default 3;\nexport function f() { const c = 4; }\n",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// A `var` / `let` / `const` declaration is an executable statement and
    /// counts one LLOC, the same as Java's `LocalVariableDeclaration` and
    /// Rust's `let` (#1283 — before the fix a declarations-only file
    /// reported `lloc 0`). The fourth row is one `variable_declaration`
    /// carrying two declarators, so it counts once, not twice. The fifth row
    /// is a `using_declaration` — the grammar's third executable declaration
    /// kind, which TypeScript and TSX do not have.
    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_declaration_lloc() {
        check_metrics::<MozjsParser>(
            "var a = 1;\nlet b = 2;\nconst c = 3;\nvar d = 4, e = 5;\nusing r = open();\n",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 5);
                assert_eq!(metric.loc.ploc(), 5);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// The classic `for (var i = 0; …)` header is part of the `ForStatement`,
    /// which already counts its own LLOC, so the header declaration must not
    /// add a second one. `for (const x of …)` and `for (var k in …)` need no
    /// carve-out at all: the grammar inlines the `const` / `var` keyword into
    /// `for_in_statement` and emits no declaration node — they are here so a
    /// carve-out wrongly widened to `ForInStatement` still has an input that
    /// notices. `var s = i;` in the loop *body* is a real logical line: the
    /// `StatementBlock` stops the ancestor walk (#1283).
    ///
    /// expected: for-statement 1 + body declaration 1 + for-of 1 + for-in 1 = 4
    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_for_header_declaration_not_double_counted() {
        check_metrics::<MozjsParser>(
            "function f(arr, obj) {\n    for (var i = 0; i < 3; i++) {\n        var s = i;\n    }\n    for (const x of arr) {}\n    for (var k in obj) {}\n}\n",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// `export const a = 1;` is one logical line, not two: the declaration
    /// nests inside the `ExportStatement`, whose arm already counted the row.
    /// The declaration inside the exported function body still counts — the
    /// `StatementBlock` stops the ancestor walk before the `ExportStatement`
    /// is reached (#1283).
    ///
    /// expected: 4 export statements + the `const c = 4;` in `f`'s body = 5
    #[cfg(feature = "mozjs")]
    #[test]
    fn mozjs_exported_declaration_counts_once() {
        check_metrics::<MozjsParser>(
            "export const a = 1;\nexport let b = 2;\nexport default 3;\nexport function f() { const c = 4; }\n",
            "foo.js",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// A `var` / `let` / `const` declaration is an executable statement and
    /// counts one LLOC, the same as Java's `LocalVariableDeclaration` and
    /// Rust's `let` (#1283 — before the fix a declarations-only file
    /// reported `lloc 0`). The fourth row is one `variable_declaration`
    /// carrying two declarators, so it counts once, not twice.
    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_declaration_lloc() {
        check_metrics::<TypescriptParser>(
            "var a: number = 1;\nlet b = 2;\nconst c = 3;\nvar d = 4, e = 5;\n",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// The classic `for (var i = 0; …)` header is part of the `ForStatement`,
    /// which already counts its own LLOC, so the header declaration must not
    /// add a second one. `for (const x of …)` and `for (var k in …)` need no
    /// carve-out at all: the grammar inlines the `const` / `var` keyword into
    /// `for_in_statement` and emits no declaration node — they are here so a
    /// carve-out wrongly widened to `ForInStatement` still has an input that
    /// notices. `var s = i;` in the loop *body* is a real logical line: the
    /// `StatementBlock` stops the ancestor walk (#1283).
    ///
    /// expected: for-statement 1 + body declaration 1 + for-of 1 + for-in 1 = 4
    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_for_header_declaration_not_double_counted() {
        check_metrics::<TypescriptParser>(
            "function f(arr, obj) {\n    for (var i = 0; i < 3; i++) {\n        var s = i;\n    }\n    for (const x of arr) {}\n    for (var k in obj) {}\n}\n",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// `export const a = 1;` is one logical line, not two: the declaration
    /// nests inside the `ExportStatement`, whose arm already counted the row.
    /// The declaration inside the exported function body still counts — the
    /// `StatementBlock` stops the ancestor walk before the `ExportStatement`
    /// is reached (#1283).
    ///
    /// expected: 4 export statements + the `const c = 4;` in `f`'s body = 5
    ///
    /// The TypeScript spelling also pins `export declare const …`, where an
    /// `ambient_declaration` sits between the export and the declaration: the
    /// carve-out walks the ancestor chain rather than checking the parent, so
    /// it still sees the enclosing `ExportStatement`.
    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_exported_declaration_counts_once() {
        check_metrics::<TypescriptParser>(
            "export const a: number = 1;\nexport declare const b: string;\nexport default 3;\nexport function f(): void { const c = 4; }\n",
            "foo.ts",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// A `var` / `let` / `const` declaration is an executable statement and
    /// counts one LLOC, the same as Java's `LocalVariableDeclaration` and
    /// Rust's `let` (#1283 — before the fix a declarations-only file
    /// reported `lloc 0`). The fourth row is one `variable_declaration`
    /// carrying two declarators, so it counts once, not twice.
    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_declaration_lloc() {
        check_metrics::<TsxParser>(
            "var a: number = 1;\nlet b = 2;\nconst c = 3;\nvar d = 4, e = 5;\n",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// The classic `for (var i = 0; …)` header is part of the `ForStatement`,
    /// which already counts its own LLOC, so the header declaration must not
    /// add a second one. `for (const x of …)` and `for (var k in …)` need no
    /// carve-out at all: the grammar inlines the `const` / `var` keyword into
    /// `for_in_statement` and emits no declaration node — they are here so a
    /// carve-out wrongly widened to `ForInStatement` still has an input that
    /// notices. `var s = i;` in the loop *body* is a real logical line: the
    /// `StatementBlock` stops the ancestor walk (#1283).
    ///
    /// expected: for-statement 1 + body declaration 1 + for-of 1 + for-in 1 = 4
    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_for_header_declaration_not_double_counted() {
        check_metrics::<TsxParser>(
            "function f(arr, obj) {\n    for (var i = 0; i < 3; i++) {\n        var s = i;\n    }\n    for (const x of arr) {}\n    for (var k in obj) {}\n}\n",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 7);
                assert_eq!(metric.loc.ploc(), 7);
                assert_eq!(metric.loc.lloc(), 4);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// `export const a = 1;` is one logical line, not two: the declaration
    /// nests inside the `ExportStatement`, whose arm already counted the row.
    /// The declaration inside the exported function body still counts — the
    /// `StatementBlock` stops the ancestor walk before the `ExportStatement`
    /// is reached (#1283).
    ///
    /// expected: 4 export statements + the `const c = 4;` in `f`'s body = 5
    ///
    /// The TypeScript spelling also pins `export declare const …`, where an
    /// `ambient_declaration` sits between the export and the declaration: the
    /// carve-out walks the ancestor chain rather than checking the parent, so
    /// it still sees the enclosing `ExportStatement`.
    #[cfg(feature = "typescript")]
    #[test]
    fn tsx_exported_declaration_counts_once() {
        check_metrics::<TsxParser>(
            "export const a: number = 1;\nexport declare const b: string;\nexport default 3;\nexport function f(): void { const c = 4; }\n",
            "foo.tsx",
            |metric| {
                assert_eq!(metric.loc.sloc(), 4);
                assert_eq!(metric.loc.ploc(), 4);
                assert_eq!(metric.loc.lloc(), 5);
                assert_eq!(metric.loc.cloc(), 0);
                assert_eq!(metric.loc.blank(), 0);
            },
        );
    }

    /// A brace-less `for` body is a declaration with the *same* parent as
    /// the header, so a carve-out keyed on the enclosing kind alone
    /// dropped it (#1283 review): `for (…) var s = i;` counted one
    /// logical line where the braced spelling and `for (…) x++;` count
    /// two. The header is identified by the `initializer` field instead.
    /// The nested spelling — a `switch` as the brace-less body — is the
    /// same miss one level down.
    ///
    /// expected: for 1 + body declaration 1 = 2; for 1 + switch 1 +
    /// case declaration 1 = 3.
    #[cfg(all(feature = "javascript", feature = "mozjs", feature = "typescript"))]
    #[test]
    fn js_family_braceless_for_body_declaration_counts() {
        #[cfg(any(feature = "javascript", feature = "mozjs", feature = "typescript"))]
        const BODY: &str = "for (var i = 0; i < 3; i++) var s = i;\n";
        #[cfg(any(feature = "javascript", feature = "mozjs", feature = "typescript"))]
        const NESTED: &str = "for (let i = 0; i < 2; i++) switch (i) { case 0: let y = 1; }\n";
        check_metrics::<JavascriptParser>(BODY, "foo.js", |m| assert_eq!(m.loc.lloc(), 2));
        check_metrics::<MozjsParser>(BODY, "foo.js", |m| assert_eq!(m.loc.lloc(), 2));
        check_metrics::<TypescriptParser>(BODY, "foo.ts", |m| assert_eq!(m.loc.lloc(), 2));
        check_metrics::<TsxParser>(BODY, "foo.tsx", |m| assert_eq!(m.loc.lloc(), 2));
        check_metrics::<JavascriptParser>(NESTED, "foo.js", |m| assert_eq!(m.loc.lloc(), 3));
        check_metrics::<MozjsParser>(NESTED, "foo.js", |m| assert_eq!(m.loc.lloc(), 3));
        check_metrics::<TypescriptParser>(NESTED, "foo.ts", |m| assert_eq!(m.loc.lloc(), 3));
        check_metrics::<TsxParser>(NESTED, "foo.tsx", |m| assert_eq!(m.loc.lloc(), 3));
    }

    /// Ambient declarations execute nothing — `declare const x: T;` has
    /// no initializer to run — so they are no logical line, whether the
    /// `declare` is top-level or the declaration sits inside a
    /// `declare namespace` / `declare module` body (#1283 review: only
    /// the `export declare` spelling was carved out, so a `.d.ts` file
    /// reported one LLOC per `declare const`).
    ///
    /// expected: 0 — every row is ambient.
    #[cfg(feature = "typescript")]
    #[test]
    fn typescript_ambient_declarations_are_not_logical_lines() {
        const SRC: &str = "declare const VERSION: string;\ndeclare let mutable: number;\ndeclare namespace NS { const inner: number; }\ndeclare module \"m\" { let y: string; }\n";
        check_metrics::<TypescriptParser>(SRC, "foo.ts", |m| assert_eq!(m.loc.lloc(), 0));
        check_metrics::<TsxParser>(SRC, "foo.tsx", |m| assert_eq!(m.loc.lloc(), 0));
    }
}
