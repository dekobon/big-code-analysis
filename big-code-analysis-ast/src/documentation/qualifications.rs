//! Known source qualifications, separate from unfinished adapter assessments.
//!
//! The records are immutable and indexed by document and by owner. An ambiguous
//! association keeps each candidate's conditional and recovery facts here; a
//! pending assessment describes matching the adapter does not support.

use super::*;
crate::observation::counter!(
    qualification_reads,
    cfg(any(test, feature = "test-support"))
);

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct QualificationSet(u8);

/// The reasons a set records, each with its rank: its bit, and its order
/// among the qualifications of one candidate.
const REASONS: [(u8, UnresolvedReason); 2] = [
    (0, UnresolvedReason::Conditional),
    (1, UnresolvedReason::GrammarBoundary),
];

impl QualificationSet {
    /// Records `reason`; a reason outside [`REASONS`] is not a qualification.
    pub(super) fn insert(&mut self, reason: UnresolvedReason) {
        for (rank, known) in REASONS {
            if known == reason {
                self.0 |= 1 << rank;
            }
        }
    }

    /// The highest-ranked reason recorded.
    pub(super) fn headline(self) -> Option<UnresolvedReason> {
        self.reasons().last().map(|(_, reason)| reason)
    }

    pub(super) fn reasons(self) -> impl Iterator<Item = (u8, UnresolvedReason)> {
        REASONS
            .into_iter()
            .filter(move |(rank, _)| self.0 & (1 << rank) != 0)
    }
}

/// Whether a known source qualification describes a candidate or the reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum QualificationSubject {
    /// The named declaration candidate; consult its association before claiming it.
    Candidate,
    /// The occurrence containing the explicit documentation reference.
    Reference,
}

/// One known conditional or recovery fact about exactly one subject: a named
/// candidate owner, or one document's explicit reference. A candidate has one
/// record per reason however many references reach it, and a reference one
/// per reason. These records are available by default and do not imply
/// pending implementation.
#[derive(Debug)]
#[non_exhaustive]
pub struct Qualification<'s> {
    pub(super) subject: QualificationSubject,
    pub(super) reason: UnresolvedReason,
    pub(super) node: NodeEvidence<'s>,
    pub(super) of: Qualified,
    pub(super) rank: u8,
}

/// The one subject a qualification record describes.
#[derive(Clone, Copy, Debug)]
pub(super) enum Qualified {
    Candidate(OwnerId),
    Reference(DocumentId),
}

impl<'s> Qualification<'s> {
    /// A record of `reason`, whose rank is `rank`, about `of` at `node`.
    pub(super) fn new(
        of: Qualified,
        reason: UnresolvedReason,
        rank: u8,
        node: NodeEvidence<'s>,
    ) -> Self {
        let subject = match of {
            Qualified::Candidate(_) => QualificationSubject::Candidate,
            Qualified::Reference(_) => QualificationSubject::Reference,
        };
        Self {
            subject,
            reason,
            node,
            of,
            rank,
        }
    }

    /// Candidate provenance versus reference-context provenance.
    #[must_use]
    pub fn subject(&self) -> QualificationSubject {
        self.subject
    }

    /// Known reason; currently Conditional or GrammarBoundary.
    #[must_use]
    pub fn reason(&self) -> UnresolvedReason {
        self.reason
    }

    /// Canonical candidate declaration or reference comment.
    #[must_use]
    pub fn node(&self) -> NodeEvidence<'s> {
        self.node
    }
}

impl<'s> DocumentationIndex<'s> {
    /// Every recorded qualification once, ascending by the qualified node's
    /// start and end byte, then candidate before reference, then the
    /// subject's position (a candidate's owner in [`Facts::owners`], a
    /// reference's document in [`DocumentationIndex::documents`]), then
    /// `Conditional` before `GrammarBoundary`.
    ///
    /// Candidate records describe named owners that an explicit reference
    /// reached, not every conditional or recovered declaration of the file.
    pub fn qualifications(&self) -> impl ExactSizeIterator<Item = FactRef<'_, Qualification<'s>>> {
        self.qualification_refs(&self.qualifications_ordered)
    }

    /// The qualifications whose subject is this document's explicit
    /// reference, in their relative order in
    /// [`DocumentationIndex::qualifications`], without scanning unrelated
    /// records.
    ///
    /// Candidate qualifications are read through an association's owners
    /// ([`OwnerAssociations::qualifications`]), so an empty result says
    /// nothing about the candidates.
    ///
    /// # Errors
    /// Rejects a document handle from another index.
    pub fn document_qualifications(
        &self,
        document: FactRef<'_, Document<'s>>,
    ) -> Result<impl ExactSizeIterator<Item = FactRef<'_, Qualification<'s>>>, FactError> {
        self.facts.check_scope(document)?;
        Ok(self.qualification_refs(&self.qualifications_by_document[document.ordinal]))
    }

    /// The document whose explicit reference this qualification describes,
    /// or `None` for a candidate qualification.
    ///
    /// # Errors
    /// Rejects a qualification handle from another index, whatever its
    /// subject.
    pub fn qualified_document(
        &self,
        qualification: FactRef<'_, Qualification<'s>>,
    ) -> Result<Option<FactRef<'_, Document<'s>>>, FactError> {
        self.facts.check_scope(qualification)?;
        match qualification.get().of {
            Qualified::Reference(document) => self
                .facts
                .required(&self.facts.documents, document.0)
                .map(Some),
            Qualified::Candidate(_) => Ok(None),
        }
    }

    /// The named candidate owner this qualification describes, or `None`
    /// for a reference qualification. For a handle of this index exactly
    /// one of this and [`DocumentationIndex::qualified_document`] is `Some`.
    ///
    /// # Errors
    /// Rejects a qualification handle from another index.
    pub fn qualified_owner(
        &self,
        qualification: FactRef<'_, Qualification<'s>>,
    ) -> Result<Option<FactRef<'_, Owner<'s>>>, FactError> {
        self.facts.check_scope(qualification)?;
        match qualification.get().of {
            Qualified::Candidate(owner) => {
                self.facts.required(&self.facts.owners, owner.0).map(Some)
            }
            Qualified::Reference(_) => Ok(None),
        }
    }

    pub(super) fn qualification_refs<'i>(
        &'i self,
        ids: &'i [QualificationId],
    ) -> impl ExactSizeIterator<Item = FactRef<'i, Qualification<'s>>> {
        ids.iter().map(|&QualificationId(ordinal)| {
            qualification_reads::record();
            self.facts.at(&self.qualifications, ordinal)
        })
    }
}
