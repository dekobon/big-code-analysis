//! The candidate view, legacy or source, through which the rules read a comment.

use super::{PublicRules, SourceRules};
use crate::node::WordSlot;
use crate::source::SourceContext;
use crate::work::budget::{NoBudget, WorkBudget, infallible};
use crate::{Ancestors, Checker, Node};

// Separate slots are necessary even on one visited node: Java's empty marker
// answers differently before the same Last selector runs.
#[derive(Clone, Copy)]
pub(crate) enum CandidateView<'s> {
    Legacy,
    Source(&'s SourceContext<'s>),
}

impl CandidateView<'_> {
    pub(crate) fn marker_with_budget<R: SourceRules, B: WorkBudget>(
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
            Self::Legacy => WordSlot::LegacyDocMarker,
            Self::Source(_) => WordSlot::SourceDocMarker,
        };
        Ok(ancestors.try_classified(slot, node, || {
            marker_reads::record();
            Ok(u8::from(match self {
                Self::Legacy => R::Checker::is_doc_comment(node, code),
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
            Self::Legacy => Ok(true),
            Self::Source(context) => context.covers_with_budget(span, budget),
        }
    }

    pub(crate) fn marker<T: Checker>(self, node: &Node, code: &[u8], ancestors: Ancestors) -> bool {
        infallible(self.marker_with_budget::<PublicRules<T>, _>(node, code, ancestors, &NoBudget))
    }
}

pub(crate) fn legacy_marker<T: Checker>(node: &Node, code: &[u8], ancestors: Ancestors) -> bool {
    CandidateView::Legacy.marker::<T>(node, code, ancestors)
}

// The result cannot reveal extra marker reads.
crate::observation::counter!(marker_reads, cfg(any(test, feature = "test-support")));
