//! iRules source-only leading rows. The legacy role table is unchanged.

use super::*;
use crate::Irules;
use crate::lang_helpers::irules::{COMMENT_KIND, LINE_FEED_KIND};
use crate::lang_helpers::tcl_family::{
    braced_word_end, comment_spelling_end, line_continues, unescaped_line_ends,
};
use crate::lang_helpers::tcl_scan::{Command, Listed};

const BODY_PENDING: &str = "Initial iRules body block awaits source documentation support";

pub(super) fn syntax<'s>(index: &DocumentationIndex<'s>, id: NodeId) -> tree_sitter::Node<'s> {
    index.canonical.nodes[id.0].evidence.node()
}

pub(super) fn siblings<'a>(index: &'a DocumentationIndex<'_>, id: NodeId) -> &'a [NodeId] {
    &index.canonical.children[index.canonical.nodes[id.0].children.clone()]
}

pub(super) fn newline(index: &DocumentationIndex<'_>, id: NodeId) -> bool {
    let node = syntax(index, id);
    node.kind_id() == LINE_FEED_KIND && !node.is_missing()
}

pub(super) fn row(
    index: &DocumentationIndex<'_>,
    id: NodeId,
    budget: &CollectionBudget,
) -> Result<Option<usize>, CollectionError> {
    let node = syntax(index, id);
    if node.kind_id() != COMMENT_KIND || node.is_missing() {
        return Ok(None);
    }
    let start = node.start_byte();
    let code = index.source.bytes();
    let beginning = row_beginning(code, start, budget)?;
    let covered = index
        .source
        .covers_with_budget(beginning..node.end_byte(), budget)?;
    let row_start = &code[beginning..start];
    let horizontal = crate::documentation::byte_scan::position(
        row_start,
        |byte| !matches!(byte, b' ' | b'\t' | b'\x0b' | b'\x0c'),
        budget,
    )?
    .is_none();
    Ok(if covered && horizontal {
        Some(spelling_end(index, node, budget)?)
    } else {
        None
    })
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
        Ok(comment_spelling_end(code, node.start_byte(), end))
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
    let before = siblings(index, parent);
    let position = index.canonical.nodes[comment.0].ordinal;
    let code = index.source.bytes();
    for &previous in before[..position].iter().rev() {
        budget.step()?;
        let above = syntax(index, previous);
        if newline(index, previous) {
            continue;
        }
        let end = spelling_end(index, above, budget)?;
        let start = above.start_byte();
        let gap = end..syntax(index, comment).start_byte();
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
