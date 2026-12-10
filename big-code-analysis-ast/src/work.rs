//! Work accounting and byte scans shared by every layer that charges a budget.

pub(crate) mod budget;
pub(crate) mod bytes;
pub(crate) mod error;

pub use error::SourceError;
