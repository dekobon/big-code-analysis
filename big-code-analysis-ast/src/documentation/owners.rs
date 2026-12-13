//! Semantic owners and profile-qualified associations.

use super::owner_sets::AssociationOwners;
use super::{DocumentId, NodeEvidence, OwnerId, Profile, SourcePieces};

/// A semantic source owner; none of these variants implies a metric space.
#[derive(Debug)]
#[non_exhaustive]
pub enum Owner<'s> {
    /// A concrete declaration, including explicitly written constructors.
    Node(NodeEvidence<'s>),
    /// A location-backed field, parameter, property or binding.
    Slot(Slot<'s>),
    /// The file represented by this parse root.
    File(NodeEvidence<'s>),
    /// One logical declaration with ordered recovered pieces or explicit clauses.
    Group(OwnerGroup<'s>),
}

/// A source slot that need not have its own syntax node.
#[derive(Debug)]
#[non_exhaustive]
pub struct Slot<'s> {
    pub(super) enclosing: OwnerId,
    pub(super) role: SlotRole,
    pub(super) ordinal: usize,
    pub(super) source: SourcePieces<'s>,
}

impl<'s> Slot<'s> {
    /// The slot's semantic role, independent of grammar kind IDs.
    #[must_use]
    pub fn role(&self) -> SlotRole {
        self.role
    }

    /// Zero-based ordinal within that enclosing owner's role.
    #[must_use]
    pub fn ordinal(&self) -> usize {
        self.ordinal
    }

    /// Included source spelling identifying this slot.
    #[must_use]
    pub fn source(&self) -> &SourcePieces<'s> {
        &self.source
    }
}

/// Location-backed owner roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SlotRole {
    /// Named or positional field.
    Field,
    /// Property, including promoted constructor parameters.
    Property,
    /// Binding or declared constant.
    Binding,
}

/// One contributing declaration piece, not an envelope across intervening code.
#[derive(Debug)]
#[non_exhaustive]
pub struct OwnerPiece<'s> {
    pub(super) source: SourcePieces<'s>,
    pub(super) node: Option<NodeEvidence<'s>>,
}

impl<'s> OwnerPiece<'s> {
    /// Included source spelling of this piece.
    #[must_use]
    pub fn source(&self) -> &SourcePieces<'s> {
        &self.source
    }

    /// Exact syntax evidence when present.
    #[must_use]
    pub fn node(&self) -> Option<NodeEvidence<'s>> {
        self.node
    }
}

/// One source-written declaration group, without synthesized arities or symbols.
#[derive(Debug)]
#[non_exhaustive]
pub struct OwnerGroup<'s> {
    pub(super) scope: NodeEvidence<'s>,
    pub(super) pieces: Vec<OwnerPiece<'s>>,
}

impl<'s> OwnerGroup<'s> {
    /// Lexical enclosing context used to qualify this group.
    #[must_use]
    pub fn scope(&self) -> NodeEvidence<'s> {
        self.scope
    }

    /// Ordered explicit heads, clauses or recovered declaration pieces.
    #[must_use]
    pub fn pieces(&self) -> &[OwnerPiece<'s>] {
        &self.pieces
    }
}

/// Attachment disposition. A resolved set asserts every retained owner;
/// alternatives preserve uncertainty and assert none of them individually.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Resolution {
    /// Every listed qualifying owner is resolved.
    Resolved,
    /// Available candidates with an explicit reason resolution failed.
    Unresolved(UnresolvedReason),
}

pub use crate::recognition::UnresolvedReason;

/// Known publication eligibility under a convention, separate from attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Publication {
    /// Known eligible under the named profile/context.
    Eligible,
    /// Source docs exist but the named profile excludes publication.
    Ineligible,
    /// Not enough context to decide, or runtime existence is unknown.
    Unknown,
}

/// A named attachment convention: the profile whose contract attached the
/// documentation. It is neither an inferred language nor an invitation to mix
/// profiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Convention(pub(super) Profile);

impl Convention {
    /// The profile's stable identifier ([`Profile::name`]), such as
    /// `bca-php-source` or `kdoc`.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.0.name()
    }

    /// The profile whose contract this is.
    #[must_use]
    pub fn profile(&self) -> Profile {
        self.0
    }
}

/// An attachment edge/set sharing its document with any other associations.
#[derive(Debug)]
#[non_exhaustive]
pub struct Association<'s> {
    pub(super) document: DocumentId,
    pub(super) owners: AssociationOwners,
    pub(super) resolution: Resolution,
    pub(super) convention: Convention,
    pub(super) binding: Option<NodeEvidence<'s>>,
    pub(super) lexical_scope: NodeEvidence<'s>,
    pub(super) publication: Publication,
}

impl<'s> Association<'s> {
    /// Number of resolved owners or uncertain candidates, as distinguished by
    /// [`Association::resolution()`]. This is the qualifying subset, not all
    /// syntactic targets.
    #[must_use]
    pub fn owner_count(&self) -> usize {
        self.owners.count()
    }

    /// Resolved set versus uncertain alternatives; never an existence boolean.
    #[must_use]
    pub fn resolution(&self) -> Resolution {
        self.resolution
    }

    /// Convention responsible for selection and attachment.
    #[must_use]
    pub fn convention(&self) -> Convention {
        self.convention
    }

    /// Original wrapper seen by binding, such as `export` or an annotation.
    #[must_use]
    pub fn binding(&self) -> Option<NodeEvidence<'s>> {
        self.binding
    }

    /// Lexical containing scope, independently of normalized semantic owners.
    #[must_use]
    pub fn lexical_scope(&self) -> NodeEvidence<'s> {
        self.lexical_scope
    }

    /// Known publication result under the convention and supplied context.
    #[must_use]
    pub fn publication(&self) -> Publication {
        self.publication
    }
}
