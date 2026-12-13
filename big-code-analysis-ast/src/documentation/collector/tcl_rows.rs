//! The rows of Tcl and iRules source as both collectors read them: where a
//! row starts, where a comment's spelling ends, and whether a gap holds Tcl
//! blanks only.

use std::ops::Range;

use super::*;
use crate::lang_helpers::tcl_family::{comment_spelling_end, tcl_blank};

/// Where the row that holds `start` begins: after the last line end before
/// it. Tcl reads LF, CR LF and a CR alone as line ends.
pub(super) fn row_beginning(
    code: &[u8],
    start: usize,
    budget: &CollectionBudget,
) -> Result<usize, CollectionError> {
    Ok(crate::documentation::byte_scan::rposition(
        &code[..start],
        |byte| byte == b'\n' || byte == b'\r',
        budget,
    )?
    .map_or(0, |at| at + 1))
}

/// Whether only Tcl blanks ([`tcl_blank`]) stand between the last line end
/// before `start`, or the start of the source, and `start`, and the source
/// includes them. The scan back stops at the first byte that is no blank, so
/// a byte behind code on its row costs one byte read.
pub(super) fn starts_row(
    index: &DocumentationIndex<'_>,
    start: usize,
    budget: &CollectionBudget,
) -> Result<bool, CollectionError> {
    let code = index.source.bytes();
    let line_end = |byte: u8| byte == b'\n' || byte == b'\r';
    let row = match crate::documentation::byte_scan::rposition(
        &code[..start],
        |byte| line_end(byte) || !tcl_blank(byte),
        budget,
    )? {
        Some(at) if line_end(code[at]) => at + 1,
        Some(_) => return Ok(false),
        None => 0,
    };
    Ok(index.source.covers_with_budget(row..start, budget)?)
}

/// The end of the spelling of a comment `node`: without the CR of a CR LF
/// after it, when the source includes the byte after the node.
pub(super) fn spelling_end(
    index: &DocumentationIndex<'_>,
    node: tree_sitter::Node<'_>,
    budget: &CollectionBudget,
) -> Result<usize, CollectionError> {
    let end = node.end_byte();
    let code = index.source.bytes();
    if end < code.len() && index.source.covers_with_budget(end..end + 1, budget)? {
        Ok(comment_spelling_end(code, node.byte_range()))
    } else {
        Ok(end)
    }
}

/// Whether the source includes `span` and all of its bytes are Tcl blanks
/// ([`tcl_blank`]): the two sides of it stand on one row.
pub(super) fn blank_span<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    span: Range<usize>,
    budget: &B,
) -> Result<bool, B::Error> {
    Ok(index.source.covers_with_budget(span.clone(), budget)?
        && crate::documentation::byte_scan::position(
            &index.source.bytes()[span],
            |byte| !tcl_blank(byte),
            budget,
        )?
        .is_none())
}
