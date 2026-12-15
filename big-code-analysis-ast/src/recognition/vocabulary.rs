//! Run and opener vocabulary that the recognition rules share with the checkers.

use crate::Node;
use crate::source::SourceContext;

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

/// Why an association is not a concrete owner claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum UnresolvedReason {
    /// Mutually conditional source alternatives.
    Conditional,
    /// Several same-file matches with insufficient disambiguation.
    Ambiguous,
    /// The explicit reference has no matching source declaration in its lookup scope.
    NoMatchingTarget,
    /// Name or target requires execution.
    Dynamic,
    /// Macro expansion or quoted code does not establish a concrete owner.
    Expansion,
    /// Recovery or known grammar boundaries are insufficient.
    GrammarBoundary,
    /// Excluded source bytes prevent recognizing a continuous spelling or attachment.
    ExcludedGap,
}
