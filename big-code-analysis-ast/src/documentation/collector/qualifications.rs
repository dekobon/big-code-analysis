//! Store semantic provenance once, then prepare document/owner adjacency in order.

use super::*;
use crate::documentation::names::NameResolver;
use crate::documentation::qualifications::{QualificationSet, Qualified};
crate::observation::counter!(memberships, cfg(any(test, feature = "test-support")));

impl<'s> Builder<'s> {
    /// The records of every candidate a resolution returned, one per reason
    /// of its qualification, in one pass over the name index's candidates.
    pub(super) fn candidate_qualifications(
        &mut self,
        resolver: &NameResolver,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        for (candidate, reached) in resolver.candidates() {
            budget.step()?;
            if !reached {
                continue;
            }
            let node =
                self.index.canonical.nodes[self.index.owner_nodes[candidate.owner.0].0].evidence;
            let of = Qualified::Candidate(candidate.owner);
            self.qualify(of, node, candidate.qualification, budget)?;
        }
        Ok(())
    }

    pub(super) fn reference_qualifications(
        &mut self,
        document: DocumentId,
        node: NodeEvidence<'s>,
        qualification: QualificationSet,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        self.qualify(Qualified::Reference(document), node, qualification, budget)
    }

    /// One qualification record of `of` for each reason of the set.
    fn qualify(
        &mut self,
        of: Qualified,
        node: NodeEvidence<'s>,
        qualification: QualificationSet,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        for (rank, reason) in qualification.reasons() {
            budget.step()?;
            self.index
                .qualifications
                .push(Qualification::new(of, reason, rank, node));
        }
        Ok(())
    }

    /// Orders the records by node range, then candidates before references,
    /// then the owner's or the document's position, then reason; files each
    /// candidate record on its owner and its owner's node, and each
    /// reference record on its document.
    pub(super) fn order_qualifications(
        &mut self,
        document_ranks: &[usize],
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let mut keys = Vec::new();
        for (ordinal, qualification) in self.index.qualifications.iter().enumerate() {
            budget.step()?;
            let (subject, position) = match qualification.of {
                Qualified::Candidate(owner) => (0, owner.0),
                Qualified::Reference(document) => (1, document_ranks[document.0]),
            };
            keys.push((
                qualification.node.node().start_byte(),
                qualification.node.node().end_byte(),
                subject,
                position,
                qualification.rank,
                ordinal,
            ));
        }
        for (_, _, _, _, _, ordinal) in super::super::ordering::ordered(keys, budget)? {
            budget.step()?;
            let id = QualificationId(ordinal);
            self.index.qualifications_ordered.push(id);
            match self.index.qualifications[ordinal].of {
                Qualified::Candidate(owner) => {
                    self.index.qualifications_by_owner[owner.0].push(id);
                    memberships::record();
                    self.index.canonical.nodes[self.index.owner_nodes[owner.0].0]
                        .qualifications
                        .push(id);
                    memberships::record();
                }
                Qualified::Reference(document) => {
                    self.index.qualifications_by_document[document.0].push(id);
                    memberships::record();
                }
            }
        }
        Ok(())
    }
}
