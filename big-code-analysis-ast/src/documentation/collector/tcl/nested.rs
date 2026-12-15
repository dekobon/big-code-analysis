//! The `#ruff` rows of a Tcl procedure body that its own rows do not hold:
//! rows nested in commands, in words, and in inner procedures. Ruff! reads
//! them as rows of the body text; this adapter composes the body's own rows
//! only, so the first such row leaves a pending Composition assessment. The
//! walk notes them as it enters each node.

use super::*;
use crate::lang_helpers::tcl::{NestedRows, opens_nested_row};

const NESTED: &str = "Nested #ruff rows of a procedure body await source composition";

/// A `proc` the walk is inside. Ruff! reads the rows of the body text, so it
/// reads a `#ruff` row anywhere in it, an inner `proc`'s included, while this
/// adapter composes the body's own rows only.
pub(in crate::documentation::collector) struct OpenProcedure<'s> {
    id: NodeId,
    /// The first `#ruff` row deeper than the body's own rows.
    nested: Option<NodeEvidence<'s>>,
    /// The first `#ruff` row anywhere in the body: one more row the body of
    /// an enclosing procedure holds deeper than its own.
    held: Option<NodeEvidence<'s>>,
    /// Where the text searched for rows ends. Text before it is not searched
    /// again, so each byte is read once however deep words and procedures
    /// nest.
    searched: usize,
    /// The search of the command of the body that the walk is in.
    search: Option<RowSearch>,
}

/// The text of a command of a body that spans a line end, searched for a row
/// that neither a comment nor a word of the word search holds: in an
/// expression, in the words of a bracket, or in the parameter list of an
/// inner `proc`. The text is read in order, up to each node the walk enters,
/// and shares the procedure's `searched`: it goes on behind each word that
/// the word search reads and behind the body of each inner procedure, which
/// that procedure searches.
struct RowSearch {
    command: NodeId,
    end: usize,
    rows: NestedRows,
    /// Where the text that `rows` has read ends.
    read: usize,
}

impl<'s> OpenProcedure<'s> {
    /// Notes a `#ruff` row the body holds: one of its own rows, or deeper.
    fn note(&mut self, row: NodeEvidence<'s>, own_row: bool) {
        self.held.get_or_insert(row);
        if !own_row {
            self.nested.get_or_insert(row);
        }
    }

    /// At the close of the procedure, which ends at `end`: its first row is a
    /// row the enclosing body holds deeper than its own, and its text has
    /// been searched.
    fn hand_over(&self, outer: &mut Self, end: usize) {
        outer.searched = outer.searched.max(self.searched).max(end);
        if let Some(held) = self.held {
            outer.note(held, false);
        }
    }
}

impl Builder<'_> {
    /// At a node's entry: opens a procedure, or notes a `#ruff` row that the
    /// innermost open procedure holds. The procedure passes its first row to
    /// the enclosing one when it closes, so a row is noted once, not once per
    /// open procedure.
    pub(in crate::documentation::collector) fn ruff_enter(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let kind = Tcl::from(self.index.canonical.node(id).kind_id());
        self.ruff_search_enter(id, budget)?;
        if kind == Tcl::Procedure {
            let searched = self.ruff_open.last().map_or(0, |open| open.searched);
            self.ruff_open.push(OpenProcedure {
                id,
                nested: None,
                held: None,
                searched,
                search: None,
            });
            return Ok(());
        }
        if self.ruff_open.is_empty() {
            return Ok(());
        }
        match kind {
            Tcl::Comment => self.ruff_comment(id, budget),
            Tcl::BracedWordSimple | Tcl::QuotedWord => self.ruff_word(id, budget),
            _ => Ok(()),
        }
    }

    // A comment row of a script in the body: the body's own, or deeper. A
    // comment of a recovery node is no evidence of a row.
    fn ruff_comment(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let canonical = &self.index.canonical;
        let (Some(open), Some(script)) = (self.ruff_open.last(), canonical.nodes[id.0].parent)
        else {
            return Ok(());
        };
        if !matches!(
            Tcl::from(canonical.node(script).kind_id()),
            Tcl::BracedWord | Tcl::CommandSubstitution
        ) {
            return Ok(());
        }
        let own_row = Some(&script) == canonical.children_of(open.id).last();
        // An own row is read already; it matters only to an enclosing body.
        let unnoted = if own_row {
            open.held.is_none() && self.ruff_open.len() > 1
        } else {
            open.nested.is_none()
        };
        if unnoted && opens_ruff_block(&self.index, canonical.node(id), budget)? {
            self.ruff_note(id, own_row);
        }
        Ok(())
    }

    // A word of the body that spans a line end: the grammar gives the rows of
    // its text no comment node, and Ruff! reads them as rows of the body.
    fn ruff_word(&mut self, id: NodeId, budget: &CollectionBudget) -> Result<(), CollectionError> {
        let canonical = &self.index.canonical;
        let node = canonical.node(id);
        let Some(open) = self.ruff_open.last_mut() else {
            return Ok(());
        };
        let body = canonical.children_of(open.id).last();
        let unread = open.nested.is_none()
            && node.start_byte() >= open.searched
            && body.is_some_and(|&body| canonical.node(body).start_byte() < node.start_byte())
            && node.start_position().row < node.end_position().row
            && canonical.nodes[id.0]
                .parent
                .is_some_and(|parent| !canonical.node(parent).is_error());
        if !unread {
            return Ok(());
        }
        open.searched = node.end_byte();
        let source = &self.index.source;
        if source.covers_with_budget(node.byte_range(), budget)?
            && opens_nested_row(&source.bytes()[node.byte_range()], budget)?
        {
            self.ruff_note(id, false);
        }
        Ok(())
    }

    // At a node's entry: starts the search of a command of the innermost open
    // body, and reads the text of the command up to the node. The words of an
    // inner procedure up to its body are text of this body: they are read
    // here, and the procedure searches its body.
    fn ruff_search_enter(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let canonical = &self.index.canonical;
        let node = canonical.node(id);
        let Some(open) = self.ruff_open.last_mut() else {
            return Ok(());
        };
        // A line-end token can cover a blank row; it holds no text.
        let unread = open.search.is_none()
            && open.nested.is_none()
            && node.start_byte() >= open.searched
            && canonical.nodes[id.0].parent == canonical.children_of(open.id).last().copied()
            && node.kind_id() != BODY_ROW_KINDS.line_feed
            && !node.is_error()
            && node.start_position().row < node.end_position().row;
        if unread
            && self
                .index
                .source
                .covers_with_budget(node.byte_range(), budget)?
        {
            open.search = Some(RowSearch {
                command: id,
                end: node.end_byte(),
                rows: NestedRows::default(),
                read: node.start_byte(),
            });
        }
        // The walk records the children of a node after its entry, so the
        // body is read from the tree. A procedure without a braced body has
        // no body to search: all of its text is this body's.
        let to = if node.kind_id() == Tcl::Procedure as u16 {
            u32::try_from(node.child_count())
                .ok()
                .and_then(|count| node.child(count.checked_sub(1)?))
                .filter(|body| body.kind_id() == Tcl::BracedWord as u16)
                .map_or(node.end_byte(), |body| body.start_byte())
        } else {
            node.start_byte()
        };
        self.ruff_search_to(to, budget)
    }

    // At the exit of procedure `id`: its first nested row is pending, its
    // first row passes to the enclosing procedure, and the search of the
    // enclosing body goes on behind it.
    pub(super) fn ruff_close(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let opened = self.ruff_open.pop();
        debug_assert_eq!(opened.as_ref().map(|open| open.id), Some(id));
        if let Some(open) = opened {
            if let Some(nested) = open.nested {
                self.pend(id, AssessmentAxis::Composition, NESTED, nested);
            }
            if let Some(outer) = self.ruff_open.last_mut() {
                open.hand_over(outer, self.index.canonical.node(id).end_byte());
            }
        }
        self.ruff_search_leave(id, budget)
    }

    // At a node's exit: the search of a command ends with the command.
    pub(super) fn ruff_search_leave(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let end = match self.ruff_open.last().and_then(|open| open.search.as_ref()) {
            Some(search) if search.command == id => search.end,
            _ => return Ok(()),
        };
        self.ruff_search_to(end, budget)?;
        if let Some(open) = self.ruff_open.last_mut() {
            open.search = None;
        }
        Ok(())
    }

    // Reads the text of the command searched up to `to`, past the text that
    // another search has read, and notes the command if a row in it opens a
    // block. Text that another search has read ends in a `}` or a `"`, after
    // which no row starts.
    fn ruff_search_to(
        &mut self,
        to: usize,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let Some(open) = self.ruff_open.last_mut() else {
            return Ok(());
        };
        if open.nested.is_some() {
            return Ok(());
        }
        let Some(search) = &mut open.search else {
            return Ok(());
        };
        if open.searched > search.read {
            search.read = open.searched;
            search.rows = NestedRows::default();
        }
        let to = to.min(search.end);
        if to <= search.read {
            return Ok(());
        }
        let text = &self.index.source.bytes()[..search.end];
        let opens = search.rows.opens(text, search.read..to, budget)?;
        search.read = to;
        let command = search.command;
        open.searched = to;
        if opens {
            open.note(self.index.canonical.nodes[command.0].evidence, false);
        }
        Ok(())
    }

    fn ruff_note(&mut self, id: NodeId, own_row: bool) {
        let evidence = self.index.canonical.nodes[id.0].evidence;
        if let Some(open) = self.ruff_open.last_mut() {
            open.note(evidence, own_row);
        }
    }
}

// Whether `comment` is a `#ruff` row as Ruff! reads one: it splits the body
// text at each line end and trims each row, so only Tcl blanks (`tcl_blank`)
// may stand before the marker.
fn opens_ruff_block(
    index: &DocumentationIndex<'_>,
    comment: tree_sitter::Node<'_>,
    budget: &CollectionBudget,
) -> Result<bool, CollectionError> {
    // bca: suppress(nexits) -- the marker test runs before the row scan, and each budgeted read can cancel.
    let code = index.source.bytes();
    if !index
        .source
        .covers_with_budget(comment.byte_range(), budget)?
    {
        return Ok(false);
    }
    let end = tcl_rows::spelling_end(index, comment, budget)?;
    if ruff_row(&code[comment.start_byte()..end], budget)? != RowMark::Opens {
        return Ok(false);
    }
    tcl_rows::starts_row(index, comment.start_byte(), budget)
}
