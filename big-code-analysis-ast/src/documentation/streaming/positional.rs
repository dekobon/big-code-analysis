//! Positional run evidence over the same final-member scan as legacy LOC.

use crate::lang_helpers::doc_comment::{self, PositionalRun};
use crate::{Ancestors, Checker, Node};

use super::super::{NodeEvidence, SourceContext, SourceError, SourcePieces, UnresolvedReason};
use super::markers::CandidateView;
use crate::documentation::budget::{NoBudget, WorkBudget};
use crate::documentation::recognition::{PublicRules, SourceRules};

pub use doc_comment::{members_materialized, positional_runs_collected};
crate::observation::counter!(evidence_built, cfg(any(test, feature = "test-support")));

/// Why the final comment cannot defer to another member.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunEnd {
    /// Another non-comment token follows, including missing and ERROR tokens.
    Token,
    /// A blank source row separates this run from the next sibling.
    BlankLine,
    /// The language's long-comment terminator ends the run.
    Terminator,
    /// No further parsed sibling exists. `SourceRun::suffix_gap` distinguishes
    /// unknown excluded source from a complete scope ending.
    EndOfScope,
    /// Excluded bytes interrupt the run or the following token.
    ExcludedGap,
}

/// Content-based selection, independent of a concrete declaration owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenerReason {
    /// An explicit directive opens documentation without requiring a target.
    Explicit,
    /// LDoc's first qualifying file block is module documentation.
    FirstFile,
    /// A tagged LDoc block supplies its own structural evidence.
    Tagged,
    /// A marked LDoc block precedes a supported item.
    FollowingItem,
}

/// How a language's native source profile reads comment runs by position
/// (`Checker::SOURCE_POSITIONAL`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PositionalDocs {
    /// The profile reads no positional comment runs.
    Off,
    /// A run documents only when its content opens it: an LDoc block, an
    /// shdoc tag.
    OpenerOnly,
    /// A run also documents the supported target it sits directly above,
    /// as go/doc and YARD read one.
    Adjacent,
}

/// Selection of a positional run under the native source convention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunSelection {
    /// An ordinary run documents a supported candidate: the sibling below it
    /// or, for YARD, the statement whose row a lone trailing comment shares.
    FollowingTarget,
    /// The opener, rather than bare adjacency, makes this documentation.
    Opener(OpenerReason),
    /// No native attachment was established.
    Unattached,
}

/// Completed run context for language content predicates. All members are
/// siblings on the caller's actual chain, in source order.
pub struct RunContext<'r, 't> {
    /// Complete ordered comment run, before directive filtering.
    pub members: &'r [Node<'t>],
    /// Next sibling where the run can document it, before candidate
    /// classification: on the next row, on any later row for LDoc, and up to
    /// two rows below for YARD.
    pub below: Option<Node<'t>>,
    /// Included-range context over the actual parsed buffer.
    pub source: &'r SourceContext<'t>,
}

impl<'t> RunContext<'_, 't> {
    /// Actual parsed buffer.
    #[must_use]
    pub fn code(&self) -> &'t [u8] {
        self.source.bytes()
    }
}

/// A source request. Rejected runs and directive-only members are independently
/// opt-in; the legacy path constructs neither this request nor source evidence.
pub struct SourceRequest<'r, 's> {
    /// Exact borrowed parse context.
    pub context: &'r SourceContext<'s>,
    /// Retain runs that have no native attachment.
    pub retain_unbound: bool,
    /// Retain recognized non-prose directives in their original order.
    pub retain_directives: bool,
    /// Receives a completed run at its final comment visit.
    pub sink: &'r mut dyn FnMut(SourceRun<'s>),
}

/// Positional binding evidence; owner normalization remains language-specific.
#[derive(Debug)]
pub struct SourceRun<'s> {
    /// Retained physical occurrences, in source order.
    pub members: Vec<RunMember<'s>>,
    /// Native selection reason, never a concrete owner assertion.
    pub selection: RunSelection,
    /// Supported candidate the run documents (see
    /// [`RunSelection::FollowingTarget`]), even when an opener selects a virtual
    /// or file document instead. Adapters must inspect `selection` before binding.
    pub target: Option<NodeEvidence<'s>>,
    /// Immediate following sibling, including a non-target or recovery token.
    pub following: Option<NodeEvidence<'s>>,
    /// Immediate lexical container from the walk's chain.
    pub containing: Option<NodeEvidence<'s>>,
    /// Preceding token when known. Never fabricated across excluded source.
    pub code_before: Option<NodeEvidence<'s>>,
    /// Excluded source before this run may make composition incomplete.
    pub prefix_gap: bool,
    /// Excluded source remains after parsed sibling exhaustion. Independently
    /// known selection survives, but composition or attachment is incomplete.
    pub suffix_gap: bool,
    /// Why the run ended.
    pub end: RunEnd,
    /// An excluded gap or recovery boundary prevented a certain decision.
    pub uncertainty: Option<UnresolvedReason>,
}

/// A comment occurrence; raw bytes need not be valid UTF-8.
#[derive(Debug)]
pub struct RunMember<'s> {
    /// Exact canonical syntax identity and grammar-owned span.
    pub node: NodeEvidence<'s>,
    /// Included comment spelling, without a line-comment LF/CRLF terminator.
    /// May extend one byte beyond `node` to preserve an included lone CR that
    /// the grammar left outside the comment node.
    pub source: SourcePieces<'s>,
    /// Whether the language excludes this member from documentation prose.
    pub directive: bool,
    /// Whether this occurrence contributes prose under the native selection.
    /// Trailing prefixes and directives remain evidence only.
    pub selected: bool,
}

/// Stream native positional evidence at a comment visit. Ordinary extras that
/// are comments join; every other token, including an extra ERROR, stops a run.
/// No generic leading-comment inference is enabled here.
///
/// # Errors
/// Rejects foreign parse context or invalid source ranges before emitting a run.
pub fn source_comment<'s, T: Checker>(
    comment: &Node<'s>,
    ancestors: Ancestors<'s, '_>,
    request: &mut SourceRequest<'_, 's>,
) -> Result<(), SourceError> {
    source_comment_with_budget::<PublicRules<T>, _>(comment, ancestors, request, &NoBudget)
}

pub(in crate::documentation) fn source_comment_with_budget<'s, R: SourceRules, B: WorkBudget>(
    comment: &Node<'s>,
    ancestors: Ancestors<'s, '_>,
    request: &mut SourceRequest<'_, 's>,
    budget: &B,
) -> Result<(), SourceError> {
    // bca: suppress(nexits) -- defer or reject before canonicalizing a complete run; every identity failure precedes the sink.
    if R::Checker::SOURCE_POSITIONAL == PositionalDocs::Off {
        return Ok(());
    }
    request.context.node(comment.as_tree_sitter())?;
    let code = request.context.bytes();
    let Some(run) = doc_comment::positional_run_with_budget::<R, B>(
        comment,
        code,
        ancestors,
        CandidateView::Source(request.context),
        budget,
    )
    .map_err(Into::into)?
    else {
        return Ok(());
    };
    let collected = SourceMembers::collect::<R, B>(&run, ancestors, request.context, budget)?;
    let decision =
        SourceDecision::new::<R, B>(&run, &collected, ancestors, request.context, budget)
            .map_err(Into::into)?;
    if decision.selection == RunSelection::Unattached && !request.retain_unbound {
        return Ok(());
    }
    let members = source_members::<R, B>(&collected, decision.selection, request, budget)?;
    if !members.is_empty() {
        let canonical = |node: Node<'s>| request.context.node(node.as_tree_sitter());
        (request.sink)(SourceRun {
            members,
            selection: decision.selection,
            target: decision
                .target
                .map(|(target, _)| canonical(target))
                .transpose()?,
            following: run.next.map(canonical).transpose()?,
            containing: decision
                .scope(comment, ancestors)
                .map(canonical)
                .transpose()?,
            code_before: run.code_before.map(canonical).transpose()?,
            prefix_gap: run.prefix_gap,
            suffix_gap: run.suffix_gap,
            end: run.end,
            uncertainty: decision.uncertainty,
        });
    }
    Ok(())
}

struct SourceDecision<'t, 'c> {
    selection: RunSelection,
    /// The documented node, with its own chain.
    target: Option<(Node<'t>, Ancestors<'t, 'c>)>,
    uncertainty: Option<UnresolvedReason>,
}

struct SourceMembers<'t, 'c> {
    nodes: Vec<Node<'t>>,
    eligible_start: usize,
    prefix_placement_gap: bool,
    /// The statement that a lone comment trailing it on its row documents,
    /// with the statement's own chain.
    trailing: Option<(Node<'t>, Ancestors<'t, 'c>)>,
}

impl<'t, 'c> SourceMembers<'t, 'c> {
    fn collect<R: SourceRules, B: WorkBudget>(
        run: &PositionalRun<'t>,
        ancestors: Ancestors<'t, 'c>,
        source: &SourceContext<'t>,
        budget: &B,
    ) -> Result<Self, SourceError> {
        let nodes = run
            .materialize_with_budget(ancestors, budget)
            .map_err(Into::into)?;
        let mut eligible_start = run.first_eligible.map_or(nodes.len(), |first| {
            nodes.partition_point(|node| node.start_byte() < first.start_byte())
        });
        let prefix_placement_gap = if run.prefix_gap
            && let Some(first) = nodes.get(eligible_start)
        {
            !complete_row_prefix(first, source, budget).map_err(Into::into)?
        } else {
            false
        };
        if prefix_placement_gap {
            let mut connected_end_row = nodes[eligible_start].end_row();
            while let Some(node) = nodes.get(eligible_start)
                && node.start_row() <= connected_end_row
            {
                budget.step().map_err(Into::into)?;
                connected_end_row = connected_end_row.max(node.end_row());
                eligible_start += 1;
            }
        }
        let trailing = match nodes.as_slice() {
            [comment] if eligible_start == 1 && !run.prefix_gap => {
                R::trailing(comment, ancestors, source.bytes(), budget).map_err(Into::into)?
            }
            _ => None,
        };
        if trailing.is_some() {
            eligible_start = 0;
        }
        Ok(Self {
            nodes,
            eligible_start,
            prefix_placement_gap,
            trailing,
        })
    }
}

fn complete_row_prefix<B: WorkBudget>(
    first: &Node<'_>,
    source: &SourceContext<'_>,
    budget: &B,
) -> Result<bool, B::Error> {
    let start = first
        .start_byte()
        .saturating_sub(first.as_tree_sitter().start_position().column);
    Ok(
        source.covers_with_budget(start..first.start_byte(), budget)?
            && crate::documentation::byte_scan::position(
                &source.bytes()[start..first.start_byte()],
                |byte| !byte.is_ascii_whitespace(),
                budget,
            )?
            .is_none(),
    )
}

impl<'t, 'c> SourceDecision<'t, 'c> {
    /// The node that scopes the run: the target's parent, for a target that
    /// is the comment's sibling or an ancestor whose header holds it, else
    /// the comment's.
    fn scope(&self, comment: &Node<'t>, ancestors: Ancestors<'t, 'c>) -> Option<Node<'t>> {
        match self.target {
            Some((target, chain)) => chain.parent(&target),
            None => ancestors.parent(comment),
        }
    }

    fn new<R: SourceRules, B: WorkBudget>(
        run: &PositionalRun<'t>,
        collected: &SourceMembers<'t, 'c>,
        ancestors: Ancestors<'t, 'c>,
        source: &SourceContext<'t>,
        budget: &B,
    ) -> Result<Self, B::Error> {
        let mut decision = Self {
            selection: RunSelection::Unattached,
            target: None,
            uncertainty: (run.suffix_gap || collected.prefix_placement_gap)
                .then_some(UnresolvedReason::ExcludedGap),
        };
        if run.end == RunEnd::ExcludedGap
            || !source.covers_with_budget(run.first.start_byte()..run.last.end_byte(), budget)?
        {
            decision.uncertainty = Some(UnresolvedReason::ExcludedGap);
            return Ok(decision);
        }
        if R::detached(&run.first, &run.last, source.bytes(), budget)? {
            return Ok(decision);
        }
        if let Some((node, chain)) = collected
            .trailing
            .or_else(|| run.below.map(|below| (below, ancestors)))
            && R::target(&node, source.bytes(), chain, budget)?
        {
            decision.target = Some((node, chain));
        }
        if decision.uncertainty.is_none() {
            decision.uncertainty = run
                .next
                .filter(|n| n.has_error() || n.is_missing())
                .map(|_| UnresolvedReason::GrammarBoundary);
        }
        if collected.eligible_start == collected.nodes.len() {
            return Ok(decision);
        }
        let context = RunContext {
            members: &collected.nodes[collected.eligible_start..],
            below: run.below,
            source,
        };
        match R::opener(&context, ancestors, budget)? {
            Ok(Some(reason)) => decision.selection = RunSelection::Opener(reason),
            Ok(None)
                if R::Checker::SOURCE_POSITIONAL == PositionalDocs::Adjacent
                    && decision.target.is_some() =>
            {
                decision.selection = RunSelection::FollowingTarget;
            }
            Ok(None) => {}
            Err(reason) => decision.uncertainty = Some(reason),
        }
        Ok(decision)
    }
}

fn source_members<'s, R: SourceRules, B: WorkBudget>(
    collected: &SourceMembers<'s, '_>,
    selection: RunSelection,
    request: &SourceRequest<'_, 's>,
    budget: &B,
) -> Result<Vec<RunMember<'s>>, SourceError> {
    let mut members = Vec::new();
    for (index, node) in collected.nodes.iter().enumerate() {
        budget.step().map_err(Into::into)?;
        let ineligible = index < collected.eligible_start;
        if ineligible && !request.retain_unbound {
            continue;
        }
        let directive = request
            .context
            .covers_with_budget(node.start_byte()..node.end_byte(), budget)
            .map_err(Into::into)?
            && R::directive(node, request.context.bytes(), budget).map_err(Into::into)?;
        if directive && !request.retain_directives {
            continue;
        }
        evidence_built::record();
        members.push(RunMember {
            node: request.context.node(node.as_tree_sitter())?,
            source: request.context.pieces_with_budget(
                node.start_byte()
                    ..spelling_end(request.context, node, budget).map_err(Into::into)?,
                budget,
            )?,
            directive,
            selected: !ineligible && !directive && selection != RunSelection::Unattached,
        });
    }
    Ok(members)
}

fn spelling_end<B: WorkBudget>(
    context: &SourceContext<'_>,
    node: &Node<'_>,
    budget: &B,
) -> Result<usize, B::Error> {
    let bytes = doc_comment::node_bytes(node, context.bytes());
    // A Ruby `=begin` block ends at the end of its `=end` row, as a line
    // comment does, and its node keeps that row's CR.
    if bytes.starts_with(b"//")
        || bytes.starts_with(b"#")
        || bytes.starts_with(b"=begin")
        || (bytes.starts_with(b"--")
            && !crate::lang_helpers::doc_text::lua_long_comment_with_budget(bytes, budget)?)
    {
        super::markers::line_spelling_end(context, node, budget)
    } else {
        Ok(node.end_byte())
    }
}

#[cfg(test)]
mod tests;
