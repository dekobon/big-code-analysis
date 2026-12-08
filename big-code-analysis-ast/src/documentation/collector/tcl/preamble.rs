//! The value word of a `set` of `_ruff_preamble`, as the grammar splits it.
//!
//! The grammar reads a qualified name of `set` as pieces: `::n::_ruff_preamble`
//! is an `id` for `::n` and a word, or a recovery node, for `::_ruff_preamble`.
//! At the root the value moves into a command of its own, after a line end the
//! parser invents. Tcl reads one name and one value word on one row, so the
//! name is read from the bytes of the pieces that touch, and the value is the
//! word after them in the `set` node, or the only word of the command after it
//! on the same row. That command is read when the walk leaves it, since the
//! walk has not entered it when it leaves the `set` node.

use super::*;
use crate::lang_helpers::tcl_family::tcl_blank;
use std::ops::Range;

/// The value word of the `set` node `set` when it sets `_ruff_preamble`
/// under any namespace qualification and holds its value.
pub(super) fn set_preamble<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    set: NodeId,
    budget: &B,
) -> Result<Option<NodeId>, B::Error> {
    Ok(preamble_name(index, set, budget)?.and_then(|name| name.value))
}

/// The `set` node before `command` and the value word that `command` holds,
/// when the grammar parted that value from a `set` of `_ruff_preamble`.
pub(super) fn parted_preamble<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    command: NodeId,
    budget: &B,
) -> Result<Option<(NodeId, NodeId)>, B::Error> {
    let canonical = &index.canonical;
    let word = match *canonical.children_of(command) {
        [word]
            if matches!(
                Tcl::from(canonical.node(word).kind_id()),
                Tcl::BracedWord | Tcl::QuotedWord
            ) =>
        {
            word
        }
        _ => return Ok(None),
    };
    let Some(set) = previous_sibling(index, command, budget)?
        .filter(|&id| canonical.node(id).kind_id() == Tcl::Set as u16)
    else {
        return Ok(None);
    };
    let parted = match preamble_name(index, set, budget)? {
        Some(Name { end, value: None }) => {
            blank(index, end..canonical.node(command).start_byte(), budget)?
        }
        _ => false,
    };
    Ok(parted.then_some((set, word)))
}

// The name of a `set` of the preamble variable: where it ends, and the word
// after it in the `set` node.
struct Name {
    end: usize,
    value: Option<NodeId>,
}

// The name of `set` when it is the preamble variable under any namespace
// qualification: the bytes of the pieces after `set` that touch.
fn preamble_name<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    set: NodeId,
    budget: &B,
) -> Result<Option<Name>, B::Error> {
    let canonical = &index.canonical;
    let Some((&first, rest)) = canonical
        .children_of(set)
        .get(1..)
        .and_then(<[NodeId]>::split_first)
    else {
        return Ok(None);
    };
    let start = canonical.node(first).start_byte();
    let mut name = Name {
        end: canonical.node(first).end_byte(),
        value: None,
    };
    for &child in rest {
        budget.step()?;
        let node = canonical.node(child);
        if node.start_byte() != name.end || !name_piece(node) {
            name.value = Some(child);
            break;
        }
        name.end = node.end_byte();
    }
    let bytes = &index.source.bytes()[start..name.end];
    Ok((index.source.covers_with_budget(start..name.end, budget)?
        && (bytes == b"_ruff_preamble" || bytes.ends_with(b"::_ruff_preamble")))
    .then_some(name))
}

// A piece of a name that the grammar splits: an `id`, a word, or a
// recovery node that holds the rest of the name.
fn name_piece(node: tree_sitter::Node<'_>) -> bool {
    node.is_error() || matches!(Tcl::from(node.kind_id()), Tcl::Id | Tcl::SimpleWord)
}

// The sibling before `id` that the parser read: a token of zero width is one
// the parser invented.
fn previous_sibling<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    id: NodeId,
    budget: &B,
) -> Result<Option<NodeId>, B::Error> {
    let canonical = &index.canonical;
    let Some(parent) = canonical.nodes[id.0].parent else {
        return Ok(None);
    };
    for &sibling in canonical.children_of(parent)[..canonical.nodes[id.0].ordinal]
        .iter()
        .rev()
    {
        budget.step()?;
        let node = canonical.node(sibling);
        if node.start_byte() < node.end_byte() {
            return Ok(Some(sibling));
        }
    }
    Ok(None)
}

// Whether the source includes these bytes and all of them are blanks: the
// two parts stand on one row of one command.
fn blank<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    gap: Range<usize>,
    budget: &B,
) -> Result<bool, B::Error> {
    Ok(index.source.covers_with_budget(gap.clone(), budget)?
        && crate::documentation::byte_scan::position(
            &index.source.bytes()[gap],
            |byte| !tcl_blank(byte),
            budget,
        )?
        .is_none())
}
