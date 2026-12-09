//! Store semantic provenance once, then prepare document/owner adjacency in order.

use super::*;
use crate::documentation::names::NamedOwner;
use crate::documentation::qualifications::QualificationSet;
crate::observation::counter!(memberships, cfg(any(test, feature = "test-support")));

impl<'s> Builder<'s> {
    pub(super) fn candidate_qualifications(
        &mut self,
        document: DocumentId,
        candidate: NamedOwner,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let node = self.index.canonical.nodes[self.index.owner_nodes[candidate.owner.0].0].evidence;
        let subject = QualificationSubject::Candidate;
        let owner = Some(candidate.owner);
        self.qualify(
            document,
            node,
            candidate.qualification,
            subject,
            owner,
            budget,
        )
    }

    pub(super) fn reference_qualifications(
        &mut self,
        document: DocumentId,
        node: NodeEvidence<'s>,
        qualification: QualificationSet,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let subject = QualificationSubject::Reference;
        self.qualify(document, node, qualification, subject, None, budget)
    }

    // One qualification record of `document` for each reason of the set.
    fn qualify(
        &mut self,
        document: DocumentId,
        node: NodeEvidence<'s>,
        qualification: QualificationSet,
        subject: QualificationSubject,
        owner: Option<OwnerId>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        for (rank, reason) in qualification.reasons() {
            budget.step()?;
            self.index.qualifications.push(Qualification {
                subject,
                reason,
                node,
                document,
                owner,
                rank,
            });
        }
        Ok(())
    }

    pub(super) fn order_qualifications(
        &mut self,
        document_ranks: &[usize],
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let mut keys = Vec::new();
        for (ordinal, qualification) in self.index.qualifications.iter().enumerate() {
            budget.step()?;
            keys.push((
                document_ranks[qualification.document.0],
                qualification.node.node().start_byte(),
                qualification.node.node().end_byte(),
                qualification.rank,
                ordinal,
            ));
        }
        for (_, _, _, _, ordinal) in super::super::ordering::ordered(keys, budget)? {
            budget.step()?;
            let qualification = &self.index.qualifications[ordinal];
            let id = QualificationId(ordinal);
            self.index.qualifications_ordered.push(id);
            self.index.qualifications_by_document[qualification.document.0].push(id);
            memberships::record();
            if let Some(owner) = qualification.owner {
                self.index.qualifications_by_owner[owner.0].push(id);
                memberships::record();
                self.index.canonical.nodes[self.index.owner_nodes[owner.0].0]
                    .qualifications
                    .push(id);
                memberships::record();
            }
        }
        Ok(())
    }
}
