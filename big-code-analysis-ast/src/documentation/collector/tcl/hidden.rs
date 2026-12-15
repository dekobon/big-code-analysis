//! Tcl and iRules commands that a syntax error may hide from the grammar.
//!
//! Tcl reads a `#` inside a word as text, and the grammars read a comment
//! there, so one `{#*}` in a body can turn the rest of a file into a recovery
//! node that holds no declaration node at all. Like Perl's hidden POD, the
//! bytes behind the first such recovery node are searched for a row that
//! starts a declaring command, and the first one found leaves one pending
//! assessment, so the absence of documents is not read as the absence of
//! declarations.

use super::*;
use crate::Irules;
use crate::documentation::SourcePiece;
use crate::lang_helpers::tcl_family::tcl_blank;
use std::ops::Range;

// What one dialect's search reads.
struct Declarations {
    // Kinds whose body the adapter reads with the recovery nodes in it: a
    // recovery node inside one hides no command of this search.
    bodies: &'static [u16],
    // Kinds the walk reads, whose bytes are not searched.
    read: &'static [u16],
    // The first words of the commands searched for.
    words: &'static [&'static [u8]],
    reason: &'static str,
}

const TCL: Declarations = Declarations {
    bodies: &[Tcl::Procedure as u16],
    read: &[Tcl::Procedure as u16, Tcl::Namespace as u16],
    words: &[b"proc", b"namespace"],
    reason: "A proc or namespace command may stand after a syntax error that hides it from the grammar",
};

const IRULES: Declarations = Declarations {
    bodies: &[Irules::Procedure as u16, Irules::WhenEvent as u16],
    read: &[Irules::Procedure as u16, Irules::WhenEvent as u16],
    words: &[b"proc", b"when"],
    reason: "A proc or when command may stand after a syntax error that hides it from the grammar",
};

// The longest searched word and the blank after it: what one row start reads.
const ROW_PROBE: usize = b"namespace".len() + 1;

fn declarations(profile: Profile) -> Option<&'static Declarations> {
    match profile {
        Profile::Ruff => Some(&TCL),
        Profile::Irules => Some(&IRULES),
        _ => None,
    }
}

impl Builder<'_> {
    /// At a node's entry: a declaration node is read, so the bytes before it
    /// are searched and its own are not; the first recovery node outside a
    /// body starts the search.
    pub(in crate::documentation::collector) fn hidden_enter(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let Some(declarations) = self.index.profile.and_then(declarations) else {
            return Ok(());
        };
        let node = self.index.canonical.node(id);
        if declarations.read.contains(&node.kind_id()) {
            self.hidden_search(node.byte_range(), declarations, budget)?;
        }
        if declarations.bodies.contains(&node.kind_id()) {
            self.open_bodies += 1;
        } else if self.open_bodies == 0 && (node.is_error() || node.is_missing()) {
            self.hidden
                .start(id, node.start_byte(), declarations.reason);
        }
        Ok(())
    }

    /// At a node's exit: the walk leaves a body.
    pub(in crate::documentation::collector) fn hidden_leave(&mut self, id: NodeId) {
        let kind = self.index.canonical.node(id).kind_id();
        if self
            .index
            .profile
            .and_then(declarations)
            .is_some_and(|known| known.bodies.contains(&kind))
        {
            self.open_bodies = self.open_bodies.saturating_sub(1);
        }
    }

    /// The end of the walk: the rest of the input is searched.
    pub(in crate::documentation::collector) fn hidden_end(
        &mut self,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let end = self.index.source.bytes().len();
        match self.index.profile.and_then(declarations) {
            Some(declarations) => self.hidden_search(end..end, declarations, budget),
            None => Ok(()),
        }
    }

    // Searches the bytes before `span` for a row that starts a searched
    // command (see `UnreadSearch`).
    fn hidden_search(
        &mut self,
        span: Range<usize>,
        declarations: &Declarations,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        if let Some(unread) = self.hidden.advance(&span)
            && command_row(&self.index.source, unread, declarations.words, budget)?
        {
            self.hidden_found();
        }
        Ok(())
    }
}

// Whether a row that starts in `span` holds, past blanks, one of `words` and
// a blank. Only included bytes are read.
fn command_row(
    source: &SourceContext<'_>,
    span: Range<usize>,
    words: &[&[u8]],
    budget: &CollectionBudget,
) -> Result<bool, CollectionError> {
    let pieces = match source.pieces_with_budget(span.clone(), budget) {
        // Nothing to read: an empty span, or one that is all excluded.
        Err(SourceError::InvalidRange | SourceError::Excluded) => return Ok(false),
        pieces => pieces?,
    };
    let mut rows = Rows {
        code: source.bytes(),
        words,
        start: row_starts_at(source, span.start, budget)?,
        next: span.start,
    };
    let pieces = pieces.pieces();
    for (at, piece) in pieces.iter().enumerate() {
        if rows.read(piece, &pieces[at + 1..], budget)? {
            return Ok(true);
        }
    }
    Ok(false)
}

// Whether a row starts at `at`: at the first byte of the file, after a line
// end, and after an excluded byte, behind which what Tcl reads is not known.
fn row_starts_at(
    source: &SourceContext<'_>,
    at: usize,
    budget: &CollectionBudget,
) -> Result<bool, CollectionError> {
    Ok(match at.checked_sub(1) {
        Some(before) => {
            matches!(source.bytes()[before], b'\n' | b'\r')
                || !source.covers_with_budget(before..at, budget)?
        }
        None => true,
    })
}

// The rows of the included pieces of a span, read in order.
struct Rows<'a> {
    code: &'a [u8],
    words: &'a [&'a [u8]],
    // A row starts at the next non-blank byte.
    start: bool,
    // Where the piece read last ends: an excluded byte lies between it and a
    // piece that starts later.
    next: usize,
}

impl Rows<'_> {
    // Whether a row of this piece starts with one of `words` and a blank.
    // `later` are the pieces after it.
    fn read(
        &mut self,
        piece: &SourcePiece<'_>,
        later: &[SourcePiece<'_>],
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        self.start |= piece.range().start > self.next;
        self.next = piece.range().end;
        for (at, &byte) in piece.bytes().iter().enumerate() {
            crate::documentation::byte_scan::one(budget)?;
            match byte {
                b'\n' | b'\r' => self.start = true,
                _ if tcl_blank(byte) => {}
                _ if std::mem::take(&mut self.start) => {
                    let start = piece.range().start + at;
                    let end = probe_end(start, piece, later);
                    budget.bytes(end - start)?;
                    if starts_command(&self.code[start..end], self.words) {
                        return Ok(true);
                    }
                }
                _ => {}
            }
        }
        Ok(false)
    }
}

// The end of what a row that starts at `start` in `piece` reads: at most
// `ROW_PROBE` bytes, on through the `later` pieces that meet it, since
// included ranges that meet exclude no byte. A piece holds at least one
// byte, so at most `ROW_PROBE` pieces are joined.
fn probe_end(start: usize, piece: &SourcePiece<'_>, later: &[SourcePiece<'_>]) -> usize {
    let limit = start + ROW_PROBE;
    let mut end = piece.range().end;
    for next in later {
        if end >= limit || next.range().start != end {
            break;
        }
        end = next.range().end;
    }
    end.min(limit)
}

fn starts_command(row: &[u8], words: &[&[u8]]) -> bool {
    words.iter().any(|word| {
        row.strip_prefix(*word)
            .and_then(<[u8]>::first)
            .is_some_and(|&byte| tcl_blank(byte))
    })
}
