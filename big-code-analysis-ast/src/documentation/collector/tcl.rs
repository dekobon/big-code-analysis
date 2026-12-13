//! Static Ruff! documentation of a Tcl `proc`: the lead block of its body and
//! the later `#ruff` blocks, read once when the walk leaves the procedure.
//!
//! The free functions read the canonical tree and the source. The `Builder`
//! methods record what they found.

use super::*;
use crate::Tcl;
use crate::lang_helpers::tcl::{BODY_ROW_KINDS, NestedRows, opens_nested_row, ruff_row};
use crate::lang_helpers::tcl_family::{BodyRow, BodyRows, RowMark, braced_word_end};
use crate::lang_helpers::tcl_scan::{Command, Listed, PROC_WORDS};

use preamble::{parted_preamble, set_preamble};

mod hidden;
mod preamble;

const OBSCURED: &str = "Recovered Tcl body rows may hold Ruff documentation";
const NESTED: &str = "Nested #ruff rows of a procedure body await source composition";
const TCLOO: &str = "TclOO method body documentation awaits source support";
const PREAMBLE: &str = "Ruff namespace preamble awaits source documentation support";

/// A `proc` the walk is inside. Ruff! reads the rows of the body text, so it
/// reads a `#ruff` row anywhere in it, an inner `proc`'s included, while this
/// unit composes the body's own rows only.
pub(super) struct OpenProcedure<'s> {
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

// A `proc` whose own words can be read, and its four children.
pub(super) struct Slots {
    procedure: NodeId,
    keyword: NodeId,
    name: NodeId,
    arguments: NodeId,
    pub(super) body: NodeId,
}

// The documentation rows among a body's direct children, each with the end
// of its spelling.
#[derive(Default)]
pub(super) struct Rows {
    pub(super) members: Vec<(NodeId, usize)>,
    pub(super) directives: Vec<(NodeId, usize)>,
    pub(super) obscured: Option<NodeId>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Standing {
    Owner,
    Pending,
    Uncertain(UnresolvedReason),
    // Tcl ends a braced word of the procedure elsewhere than the grammar
    // does: no owner, and the rows are not known to be rows of Tcl's body.
    Parted,
}

// A token of that kind that the parser read and did not invent.
fn read(canonical: &CanonicalNodes<'_>, id: NodeId, kind: u16) -> bool {
    let node = canonical.node(id);
    node.kind_id() == kind && node.start_byte() < node.end_byte()
}

// The words of a `proc` that can be read: the name and the parameter list
// hold no recovery node, and the body is a braced word. With four children
// the grammar leaves no other order than `proc`, one name word, `arguments`
// and one body word, and only a `braced_word` starts and ends with a brace.
// A recovery node deeper in the body does not count: `has_error()` of the
// procedure is not asked.
fn procedure_slots(canonical: &CanonicalNodes<'_>, procedure: NodeId) -> Option<Slots> {
    let &[keyword, name, arguments, body] = canonical.children_of(procedure) else {
        return None;
    };
    let braces = canonical.children_of(body);
    let (&open, &close) = braces.first().zip(braces.last())?;
    (!canonical.node(name).has_error()
        && !canonical.node(arguments).has_error()
        && read(canonical, open, Tcl::LBRACE as u16)
        && read(canonical, close, Tcl::RBRACE as u16))
    .then_some(Slots {
        procedure,
        keyword,
        name,
        arguments,
        body,
    })
}

pub(super) fn body_rows<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    body: NodeId,
    budget: &B,
) -> Result<Rows, B::Error> {
    let between = index.canonical.children_of(body);
    let mut reader = BodyRows::new(index.source.bytes(), BODY_ROW_KINDS, budget);
    let mut rows = Rows::default();
    // `procedure_slots` has shown that the first and the last child are the braces.
    for &child in &between[1..between.len() - 1] {
        budget.step()?;
        match reader.read(index.canonical.node(child), ruff_row)? {
            BodyRow::Outside => {}
            BodyRow::Member(end) => rows.members.push((child, end)),
            BodyRow::Directive(end) => rows.directives.push((child, end)),
            BodyRow::Obscured => {
                rows.obscured = Some(child);
                break;
            }
        }
    }
    Ok(rows)
}

// Whether Tcl ends a braced word of the procedure elsewhere than its node
// ends. Tcl counts braces and nothing else; the grammar reads a comment, a
// quoted word and a bracket first, and can end the node before or after.
// The count stops at the end of the node: an end behind it is elsewhere too.
fn parted<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    slots: &Slots,
    budget: &B,
) -> Result<bool, B::Error> {
    let canonical = &index.canonical;
    for word in [slots.arguments, slots.body] {
        budget.step()?;
        let std::ops::Range { start, end } = canonical.node(word).byte_range();
        let braced = canonical
            .children_of(word)
            .first()
            .is_some_and(|&open| read(canonical, open, Tcl::LBRACE as u16));
        if braced && braced_word_end(&index.source.bytes()[..end], start, budget)? != Some(end) {
            return Ok(true);
        }
    }
    Ok(false)
}

// Why the procedure is not the `proc` command Tcl would run, if it is not.
// It is that command if the scan of the file lists a command of the file's
// own level that starts where the node starts and has the node's four
// children as its four words, none of them expanded. Excluded bytes that
// hide the answer are a reason of their own.
fn unlisted<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    slots: &Slots,
    commands: &mut CommandScan,
    budget: &B,
) -> Result<Option<UnresolvedReason>, SourceError> {
    let canonical = &index.canonical;
    let span = |id: NodeId| {
        (
            canonical.node(id).start_byte(),
            canonical.node(id).end_byte(),
        )
    };
    let command = Command {
        start: span(slots.procedure).0,
        words: [slots.keyword, slots.name, slots.arguments, slots.body].map(span),
        count: PROC_WORDS,
        expands: false,
    };
    Ok(
        match commands.command_at(&index.source, command.start, budget)? {
            Listed::Unknown => Some(UnresolvedReason::ExcludedGap),
            Listed::Command(listed) if listed == command => None,
            Listed::Command(_) | Listed::Nothing => Some(UnresolvedReason::GrammarBoundary),
        },
    )
}

// Whether the procedure is an owner this unit can name. Scopes other than
// the file are a later unit's.
fn standing<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    slots: &Slots,
    commands: &mut CommandScan,
    budget: &B,
) -> Result<Standing, SourceError> {
    let canonical = &index.canonical;
    Ok(
        if canonical.nodes[slots.procedure.0].parent != Some(NodeId(0)) {
            Standing::Pending
        } else if parted(index, slots, budget).map_err(Into::into)? {
            Standing::Parted
        } else if let Some(reason) = unlisted(index, slots, commands, budget)? {
            Standing::Uncertain(reason)
        } else {
            match Tcl::from(canonical.node(slots.name).kind_id()) {
                Tcl::SimpleWord => Standing::Owner,
                Tcl::VariableSubstitution | Tcl::CommandSubstitution => {
                    Standing::Uncertain(UnresolvedReason::Dynamic)
                }
                _ => Standing::Pending,
            }
        },
    )
}

// A procedure whose bytes are all included and whose words can be read:
// its words, and whether it is an owner.
pub(super) fn read_procedure<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    procedure: NodeId,
    commands: &mut CommandScan,
    budget: &B,
) -> Result<Option<(Slots, Standing)>, SourceError> {
    let span = index.canonical.node(procedure).byte_range();
    let included = index
        .source
        .covers_with_budget(span, budget)
        .map_err(Into::into)?;
    let Some(slots) = procedure_slots(&index.canonical, procedure).filter(|_| included) else {
        return Ok(None);
    };
    let standing = standing(index, &slots, commands, budget)?;
    Ok(Some((slots, standing)))
}

impl Builder<'_> {
    pub(super) fn ruff_procedure(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        if self.index.canonical.node(id).kind_id() != Tcl::Procedure as u16 {
            return self.ruff_search_leave(id, budget);
        }
        self.ruff_close(id, budget)?;
        // Pending until the procedure proves to be an owner.
        self.index.canonical.nodes[id.0].projection = Projection::Pending;
        let Some((slots, standing)) = read_procedure(&self.index, id, &mut self.commands, budget)?
        else {
            return Ok(());
        };
        let unresolved = match standing {
            Standing::Owner => {
                self.add_owner(id, Owner::Node(self.index.canonical.nodes[id.0].evidence));
                None
            }
            Standing::Pending => None,
            Standing::Uncertain(reason) => Some(reason),
            Standing::Parted => Some(UnresolvedReason::GrammarBoundary),
        };
        // In a body that Tcl ends elsewhere, a comment node is no evidence
        // of a comment: the body word carries the rows, and they get no text.
        let carrier = (standing == Standing::Parted).then_some(slots.body);
        self.ruff_document(&slots, unresolved, carrier, budget)
    }

    // Reads the body, and files one document for its rows if it has any.
    fn ruff_document(
        &mut self,
        slots: &Slots,
        unresolved: Option<UnresolvedReason>,
        carrier: Option<NodeId>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let (procedure, body) = (slots.procedure, slots.body);
        let rows = body_rows(&self.index, body, budget)?;
        if let Some(recovery) = rows.obscured {
            let evidence = self.index.canonical.nodes[recovery.0].evidence;
            self.pend(procedure, AssessmentAxis::Selection, OBSCURED, evidence);
            return Ok(());
        }
        if self.index.options.retain_directives {
            self.ruff_directives(&rows.directives, carrier, budget)?;
        }
        let fragments = self.ruff_members(&rows.members, carrier, budget)?;
        if !fragments.is_empty() {
            self.drafts.push(Draft {
                unresolved,
                ..Draft::new(fragments, Some(procedure), body, DocumentRole::BodyComment)
            });
        }
        Ok(())
    }

    fn ruff_fragment(
        &mut self,
        (comment, end): (NodeId, usize),
        carrier: Option<NodeId>,
        budget: &CollectionBudget,
    ) -> Result<FragmentId, CollectionError> {
        let nodes = &self.index.canonical.nodes;
        let start = nodes[comment.0].evidence.node().start_byte();
        let evidence = nodes[carrier.unwrap_or(comment).0].evidence;
        let source = self.index.source.pieces_with_budget(start..end, budget)?;
        Ok(self.fragment(source, evidence, FragmentForm::Comment))
    }

    fn ruff_directives(
        &mut self,
        rows: &[(NodeId, usize)],
        carrier: Option<NodeId>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        for &row in rows {
            budget.step()?;
            let fragment = self.ruff_fragment(row, carrier, budget)?;
            self.index.evidence.push(CandidateEvidence {
                fragment,
                disposition: CandidateDisposition::Directive,
            });
        }
        Ok(())
    }

    fn ruff_members(
        &mut self,
        rows: &[(NodeId, usize)],
        carrier: Option<NodeId>,
        budget: &CollectionBudget,
    ) -> Result<Vec<FragmentId>, CollectionError> {
        let mut fragments = Vec::new();
        for &row in rows {
            budget.step()?;
            fragments.push(self.ruff_fragment(row, carrier, budget)?);
        }
        Ok(fragments)
    }

    /// At a node's entry: opens a procedure, or notes a `#ruff` row that the
    /// innermost open procedure holds. The procedure passes its first row to
    /// the enclosing one when it closes, so a row is noted once, not once per
    /// open procedure.
    pub(super) fn ruff_enter(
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
    fn ruff_close(&mut self, id: NodeId, budget: &CollectionBudget) -> Result<(), CollectionError> {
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
    fn ruff_search_leave(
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

    /// At a node's exit: a TclOO method body or a namespace preamble, whose
    /// Ruff! documentation this unit does not read yet, is pending evidence.
    pub(super) fn ruff_pending_forms(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let index = &self.index;
        let carrier = match (
            Tcl::from(index.canonical.node(id).kind_id()),
            index.canonical.children_of(id),
        ) {
            (Tcl::Command, &[name, words]) => command_form(index, id, name, words, budget)?
                .map(|(reason, node)| (reason, id, node)),
            // A value that the grammar parted from its `set`, which carries it.
            (Tcl::Command, &[_]) => {
                parted_preamble(index, id, budget)?.map(|(set, value)| (PREAMBLE, set, value))
            }
            (Tcl::Set, _) => set_preamble(index, id, budget)?.map(|value| (PREAMBLE, id, value)),
            _ => None,
        };
        if let Some((reason, scope, node)) = carrier {
            let evidence = self.index.canonical.nodes[node.0].evidence;
            self.pend(scope, AssessmentAxis::Occurrence, reason, evidence);
        }
        Ok(())
    }
}

// The form a plain command opens, and the node that carries it. The first
// word is read once and picks the form.
fn command_form<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    command: NodeId,
    name: NodeId,
    words: NodeId,
    budget: &B,
) -> Result<Option<(&'static str, NodeId)>, B::Error> {
    Ok(match plain_word(index, name, budget)? {
        Some(b"method" | b"constructor" | b"destructor") => {
            tcloo_body_row(index, command, words, budget)?.map(|row| (TCLOO, row))
        }
        Some(word) if matches!(global(word), b"variable" | b"set") => {
            match *index.canonical.children_of(words) {
                [name, value, ..] => preamble_value(index, name, value, budget)?,
                _ => None,
            }
            .map(|value| (PREAMBLE, value))
        }
        _ => None,
    })
}

// The bytes of a `simple_word` (or `set`'s `id`) that the source includes.
fn plain_word<'s, B: WorkBudget>(
    index: &DocumentationIndex<'s>,
    id: NodeId,
    budget: &B,
) -> Result<Option<&'s [u8]>, B::Error> {
    let node = index.canonical.node(id);
    Ok((matches!(
        Tcl::from(node.kind_id()),
        Tcl::SimpleWord | Tcl::Id | Tcl::Id2
    ) && index.source.covers_with_budget(node.byte_range(), budget)?)
    .then(|| &index.source.bytes()[node.byte_range()]))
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

// The first comment row of a TclOO `method`, `constructor` or `destructor`
// command, whose name the caller read, written directly in a literal class
// body: the static owners the contract names.
fn tcloo_body_row<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    command: NodeId,
    words: NodeId,
    budget: &B,
) -> Result<Option<NodeId>, B::Error> {
    let canonical = &index.canonical;
    let Some(class_body) = canonical.nodes[command.0].parent else {
        return Ok(None);
    };
    if !literal_class_body(index, class_body, budget)? {
        return Ok(None);
    }
    Ok(canonical
        .children_of(words)
        .last()
        .filter(|&&word| canonical.node(word).kind_id() == Tcl::BracedWord as u16)
        .and_then(|&word| {
            canonical
                .children_of(word)
                .iter()
                .copied()
                .find(|&child| canonical.node(child).kind_id() == BODY_ROW_KINDS.comment)
        }))
}

// Whether `body` is the last word of a literal `oo::class create NAME {…}`
// or `oo::define NAME {…}` command.
fn literal_class_body<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    body: NodeId,
    budget: &B,
) -> Result<bool, B::Error> {
    let canonical = &index.canonical;
    let Some((words, class)) = canonical.nodes[body.0]
        .parent
        .and_then(|words| canonical.nodes[words.0].parent.map(|class| (words, class)))
    else {
        return Ok(false);
    };
    let Some(&name) = canonical.children_of(class).first() else {
        return Ok(false);
    };
    Ok(
        match (
            plain_word(index, name, budget)?.map(global),
            canonical.children_of(words),
        ) {
            (Some(b"oo::class"), &[create, _, last]) => {
                last == body && plain_word(index, create, budget)? == Some(b"create")
            }
            (Some(b"oo::define"), &[_, last]) => last == body,
            _ => false,
        },
    )
}

// A command name without the `::` that names the global namespace, as
// `strip_global_qualifier` reads a name: `::variable` is `variable`, and
// `n::variable` is another command. `method` and its siblings are not read
// through it: in a class body they are not commands of the global namespace.
fn global(name: &[u8]) -> &[u8] {
    name.strip_prefix(b"::").unwrap_or(name)
}

// `value` when `name`, of `variable _ruff_preamble VALUE` or of a `set` that
// the grammar reads as a plain command, is the preamble variable under any
// namespace qualification.
fn preamble_value<B: WorkBudget>(
    index: &DocumentationIndex<'_>,
    name: NodeId,
    value: NodeId,
    budget: &B,
) -> Result<Option<NodeId>, B::Error> {
    Ok(plain_word(index, name, budget)?
        .is_some_and(|name| name == b"_ruff_preamble" || name.ends_with(b"::_ruff_preamble"))
        .then_some(value))
}
