//! The search behind the first recovery node, or other node the grammar may
//! misread, for what it may hide from the walk: POD for Perl, a declaring
//! command for Tcl and iRules. Each dialect brings its own test of the bytes.

use std::ops::Range;

use super::*;

/// A search of the bytes behind the first recovery node, or other node the
/// grammar may misread, for what that node may hide from the walk. The bytes
/// are read once, in order, between the nodes the walk reads. The first find
/// gives the file one assessment on the node that started the search, and
/// the search ends.
#[derive(Debug, Default)]
pub(super) struct UnreadSearch {
    node: Option<NodeId>,
    reason: &'static str,
    unread: Option<usize>,
}

impl UnreadSearch {
    /// Starts the search at `at` for `node`, unless a search has started.
    pub(super) fn start(&mut self, node: NodeId, at: usize, reason: &'static str) {
        if self.node.is_none() {
            *self = Self {
                node: Some(node),
                reason,
                unread: Some(at),
            };
        }
    }

    /// The bytes still to search before `span`, while the search runs; the
    /// next call goes on behind `span`.
    pub(super) fn advance(&mut self, span: &Range<usize>) -> Option<Range<usize>> {
        let from = self.unread?;
        self.unread = Some(from.max(span.end));
        Some(from..span.start)
    }

    /// Ends the search at a find: the node and the reason of the assessment.
    fn found(&mut self) -> (Option<NodeId>, &'static str) {
        self.unread = None;
        (self.node, self.reason)
    }
}

impl<'s> Builder<'s> {
    /// Records pending work that belongs to the file: owner 0.
    pub(super) fn file_pending(
        &mut self,
        node: Option<NodeEvidence<'s>>,
        axis: AssessmentAxis,
        reason: &'static str,
        document: Option<DocumentId>,
    ) {
        let assessment = self.assess(Assessment {
            axis,
            reason,
            node,
            document,
        });
        self.index
            .assessment_referrers
            .push(OwnerSet::One(OwnerId(0)), assessment);
        self.index.assessments_by_owner[0].push(assessment);
    }

    /// Ends the search for what the grammar may hide at a find, with one
    /// assessment for the file.
    pub(super) fn hidden_found(&mut self) {
        let (node, reason) = self.hidden.found();
        let node = node.map(|id| self.index.canonical.nodes[id.0].evidence);
        self.file_pending(node, AssessmentAxis::Occurrence, reason, None);
    }
}
