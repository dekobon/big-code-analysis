//! The error a budgeted source operation stops with.

use std::convert::Infallible;

/// Source evidence failures, distinct from text availability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SourceError {
    /// Active collection cancellation; no successful partial result is returned.
    Cancelled,
    /// Empty, reversed or out-of-buffer spelling.
    InvalidRange,
    /// No requested bytes were included in the parse.
    Excluded,
    /// A node belongs to another tree handle.
    ForeignTree,
    /// The held tree matches but canonical node context does not.
    NoncanonicalNode,
}

impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Cancelled => "documentation source operation cancelled",
            Self::InvalidRange => "documentation source range is invalid",
            Self::Excluded => "documentation source range is excluded",
            Self::ForeignTree => "documentation node belongs to another tree",
            Self::NoncanonicalNode => "documentation node is not canonical",
        })
    }
}

impl std::error::Error for SourceError {}

impl From<Infallible> for SourceError {
    fn from(never: Infallible) -> Self {
        match never {}
    }
}
