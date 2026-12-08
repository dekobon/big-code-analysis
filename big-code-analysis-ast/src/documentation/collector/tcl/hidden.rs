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
use crate::documentation::SourcePiece;
use crate::lang_helpers::tcl_family::tcl_blank;
use std::ops::Range;

/// The first recovery node met outside every declaration body, and where the
/// bytes behind it that no declaration node holds are still to be searched.
#[derive(Debug, Default)]
pub(in crate::documentation::collector) struct Hidden {
    recovery: Option<NodeId>,
    unread: Option<usize>,
    // The declaration bodies the walk is inside.
    open: usize,
}

// What one dialect's search reads.
struct Declarations {
    // Kinds whose body the unit reads with the recovery nodes in it: a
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
    bodies: &[
        crate::Irules::Procedure as u16,
        crate::Irules::WhenEvent as u16,
    ],
    read: &[
        crate::Irules::Procedure as u16,
        crate::Irules::WhenEvent as u16,
    ],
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
        let Some(declarations) = declarations(self.index.profile) else {
            return Ok(());
        };
        let node = self.index.canonical.node(id);
        if declarations.read.contains(&node.kind_id()) {
            self.hidden_search(node.byte_range(), declarations, budget)?;
        }
        let hidden = &mut self.tcl_hidden;
        if declarations.bodies.contains(&node.kind_id()) {
            hidden.open += 1;
        } else if hidden.open == 0
            && hidden.recovery.is_none()
            && (node.is_error() || node.is_missing())
        {
            hidden.recovery = Some(id);
            hidden.unread = Some(node.start_byte());
        }
        Ok(())
    }

    /// At a node's exit: the walk leaves a body.
    pub(in crate::documentation::collector) fn hidden_leave(&mut self, id: NodeId) {
        let kind = self.index.canonical.node(id).kind_id();
        if declarations(self.index.profile).is_some_and(|known| known.bodies.contains(&kind)) {
            self.tcl_hidden.open = self.tcl_hidden.open.saturating_sub(1);
        }
    }

    /// The end of the walk: the rest of the input is searched.
    pub(in crate::documentation::collector) fn hidden_end(
        &mut self,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let end = self.index.source.bytes().len();
        match declarations(self.index.profile) {
            Some(declarations) => self.hidden_search(end..end, declarations, budget),
            None => Ok(()),
        }
    }

    // Searches the bytes between the place reached and `span`, and goes on
    // behind `span` the next time. At the first row that starts a searched
    // command the file gets one assessment on the recovery node, and the
    // search ends.
    fn hidden_search(
        &mut self,
        span: Range<usize>,
        declarations: &Declarations,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let Some(from) = self.tcl_hidden.unread else {
            return Ok(());
        };
        self.tcl_hidden.unread = Some(from.max(span.end));
        if !command_row(
            &self.index.source,
            from..span.start,
            declarations.words,
            budget,
        )? {
            return Ok(());
        }
        self.tcl_hidden.unread = None;
        let node = self
            .tcl_hidden
            .recovery
            .map(|id| self.index.canonical.nodes[id.0].evidence);
        let assessment = self.assess(Assessment {
            axis: AssessmentAxis::Occurrence,
            reason: declarations.reason,
            node,
            document: None,
        });
        self.index.assessments_by_owner[0].push(assessment);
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
        start: row_starts_at(source, span.start, budget)?,
        next: span.start,
    };
    for piece in pieces.pieces() {
        if rows.read(piece, words, budget)? {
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
struct Rows {
    // A row starts at the next non-blank byte.
    start: bool,
    // Where the piece read last ends: an excluded byte lies between it and a
    // piece that starts later.
    next: usize,
}

impl Rows {
    // Whether a row of this piece starts with one of `words` and a blank.
    fn read(
        &mut self,
        piece: &SourcePiece<'_>,
        words: &[&[u8]],
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        self.start |= piece.range().start > self.next;
        self.next = piece.range().end;
        let bytes = piece.bytes();
        for (at, &byte) in bytes.iter().enumerate() {
            crate::documentation::byte_scan::one(budget)?;
            match byte {
                b'\n' | b'\r' => self.start = true,
                _ if tcl_blank(byte) => {}
                _ if std::mem::take(&mut self.start) => {
                    budget.bytes(ROW_PROBE.min(bytes.len() - at))?;
                    if starts_command(&bytes[at..], words) {
                        return Ok(true);
                    }
                }
                _ => {}
            }
        }
        Ok(false)
    }
}

fn starts_command(row: &[u8], words: &[&[u8]]) -> bool {
    words.iter().any(|word| {
        row.strip_prefix(*word)
            .and_then(<[u8]>::first)
            .is_some_and(|&byte| tcl_blank(byte))
    })
}
