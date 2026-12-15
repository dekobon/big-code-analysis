//! The candidate view, LOC or source, through which the rules read a comment.

use super::{CheckerRules, RecognitionRules};
use crate::node::WordSlot;
use crate::source::SourceContext;
use crate::work::budget::{NoBudget, WorkBudget, infallible};
use crate::{Ancestors, Checker, Node};

/// Selects documentation candidates for LOC accounting or source extraction.
// Separate slots are necessary even on one visited node: Java's empty marker
// answers differently before the same Last selector runs.
#[derive(Clone, Copy)]
pub(crate) enum CandidateView<'s> {
    /// The supported LOC metric's candidate rules, without source-range filtering.
    Loc,
    /// Source-extraction candidate rules restricted to the context's included ranges.
    Source(&'s SourceContext<'s>),
}

impl CandidateView<'_> {
    pub(crate) fn marker_with_budget<R: RecognitionRules, B: WorkBudget>(
        self,
        node: &Node,
        code: &[u8],
        ancestors: Ancestors,
        budget: &B,
    ) -> Result<bool, B::Error> {
        if !self.covers_with_budget(node.start_byte()..node.end_byte(), budget)? {
            return Ok(false);
        }
        let slot = match self {
            Self::Loc => WordSlot::LocDocMarker,
            Self::Source(_) => WordSlot::SourceDocMarker,
        };
        Ok(ancestors.try_classified(slot, node, || {
            marker_reads::record();
            Ok(u8::from(match self {
                Self::Loc => R::Checker::is_doc_comment(node, code),
                Self::Source(_) => R::marker(node, code, budget)?,
            }))
        })? != 0)
    }
    pub(crate) fn covers_with_budget<B: WorkBudget>(
        self,
        span: std::ops::Range<usize>,
        budget: &B,
    ) -> Result<bool, B::Error> {
        match self {
            Self::Loc => Ok(true),
            Self::Source(context) => context.covers_with_budget(span, budget),
        }
    }

    pub(crate) fn marker<T: Checker>(self, node: &Node, code: &[u8], ancestors: Ancestors) -> bool {
        infallible(self.marker_with_budget::<CheckerRules<T>, _>(node, code, ancestors, &NoBudget))
    }
}

pub(crate) fn loc_marker<T: Checker>(node: &Node, code: &[u8], ancestors: Ancestors) -> bool {
    CandidateView::Loc.marker::<T>(node, code, ancestors)
}

// The result cannot reveal extra marker reads.
crate::observation::counter!(marker_reads, cfg(any(test, feature = "test-support")));
