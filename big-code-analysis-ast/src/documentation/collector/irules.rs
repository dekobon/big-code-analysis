//! iRules source-only leading rows. The legacy role table is unchanged.

use super::*;
use crate::Irules;
use crate::lang_helpers::irules::BODY_ROW_KINDS;
use crate::lang_helpers::tcl_family::{
    backslash_before_crlf, braced_word_end, comment_spelling_end, line_continues, tcl_blank,
    unescaped_line_ends,
};
use crate::lang_helpers::tcl_scan::{Command, Listed};

const BODY_PENDING: &str = "Initial iRules body block awaits source documentation support";

// A piece of a static name: a plain word or an escaped character.
fn name_piece(node: tree_sitter::Node<'_>) -> bool {
    matches!(
        Irules::from(node.kind_id()),
        Irules::SimpleWord | Irules::EscapedCharacter
    )
}

pub(super) fn newline(index: &DocumentationIndex<'_>, id: NodeId) -> bool {
    let node = index.canonical.node(id);
    node.kind_id() == BODY_ROW_KINDS.line_feed && !node.is_missing()
}

pub(super) fn row(
    index: &DocumentationIndex<'_>,
    id: NodeId,
    budget: &CollectionBudget,
) -> Result<Option<usize>, CollectionError> {
    let node = index.canonical.node(id);
    if node.kind_id() != BODY_ROW_KINDS.comment || node.is_missing() {
        return Ok(None);
    }
    let beginning = row_beginning(index.source.bytes(), node.start_byte(), budget)?;
    row_after(index, id, beginning, budget)
}

/// The spelling end of comment `id` when the source includes `from` through
/// the comment and only Tcl blanks stand between them: [`row`]'s test, for a
/// row whose text starts at `from`. The blanks are read only when the source
/// includes all of those bytes.
pub(super) fn row_after(
    index: &DocumentationIndex<'_>,
    id: NodeId,
    from: usize,
    budget: &CollectionBudget,
) -> Result<Option<usize>, CollectionError> {
    let node = index.canonical.node(id);
    if node.kind_id() != BODY_ROW_KINDS.comment || node.is_missing() {
        return Ok(None);
    }
    let covered = index
        .source
        .covers_with_budget(from..node.end_byte(), budget)?;
    if !covered
        || crate::documentation::byte_scan::position(
            &index.source.bytes()[from..node.start_byte()],
            |byte| !tcl_blank(byte),
            budget,
        )?
        .is_some()
    {
        return Ok(None);
    }
    Ok(Some(spelling_end(index, node, budget)?))
}

fn row_beginning(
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

// An LF token can cover an arbitrarily large gap. Read its bytes instead of
// treating its kind as proof that the command above it has ended.
pub(super) fn independent_row(
    index: &DocumentationIndex<'_>,
    parent: NodeId,
    comment: NodeId,
    budget: &CollectionBudget,
) -> Result<bool, CollectionError> {
    let before = index.canonical.children_of(parent);
    let position = index.canonical.nodes[comment.0].ordinal;
    let code = index.source.bytes();
    for &previous in before[..position].iter().rev() {
        budget.step()?;
        let above = index.canonical.node(previous);
        // A backslash before CR LF is bytes of the gap, which reads the line
        // end it escapes, as the grammar's reading before LF alone does.
        if newline(index, previous) || backslash_before_crlf(code, above.byte_range()) {
            continue;
        }
        let end = spelling_end(index, above, budget)?;
        let start = above.start_byte();
        let gap = end..index.canonical.node(comment).start_byte();
        if !index.source.covers_with_budget(gap.clone(), budget)? {
            return Ok(false);
        }
        return independent_gap(&code[start..end], &code[gap], budget);
    }
    Ok(true)
}

fn independent_gap(
    spelling: &[u8],
    gap: &[u8],
    budget: &CollectionBudget,
) -> Result<bool, CollectionError> {
    Ok(unescaped_line_ends(gap, line_continues(spelling, budget)?, 1, budget)? == 1)
}

mod body;
mod command;
mod leading;
mod registration;
mod unbound;
