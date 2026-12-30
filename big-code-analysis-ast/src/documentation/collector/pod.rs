//! Perl POD blocks before the data section. A block that perl, POD
//! processors and the grammar read alike documents the file.
//!
//! The free functions read the source and decide. The `Builder` methods
//! record what was decided.

use std::ops::Range;

use super::*;
use crate::documentation::budget::{WorkPhase, in_phase};
use crate::documentation::byte_scan as scan;
use crate::lang_helpers::doc_text::pod_comment_only_with_budget;
use crate::lang_helpers::perl::opens_pod_with_budget;

const EXCLUDED: &str = "Excluded bytes prevent reading this POD block";
const OPENER: &str = "POD block does not open with a POD command at the start of a line";
const CLOSER: &str = "POD block does not end where perl and POD processors both end it";
const LINE_END: &str = "POD block holds a carriage return that no line feed follows";
const DATA_SECTION: &str = "Perl data section is not read for POD blocks";
const MIXED: &str = "POD block mixes documentation with comment regions";
const HIDDEN: &str = "POD may stand after a syntax error where the grammar reads no POD block";

/// What one `pod_statement` node is to the source view.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PodBlock {
    /// Not read, for the reason given.
    Withheld(&'static str),
    /// Nothing but `comment` regions. The spelling ends at this byte.
    CommentOnly(usize),
    /// Documentation of the file. The spelling ends at this byte.
    Documents(usize),
}

pub(super) fn pod_block<B: WorkBudget>(
    source: &SourceContext<'_>,
    node: tree_sitter::Node<'_>,
    budget: &B,
) -> Result<PodBlock, B::Error> {
    let code = source.bytes();
    let (start, end) = (node.start_byte(), node.end_byte());
    // The byte before the block and the byte after it are read as well.
    let read = start.saturating_sub(1)..code.len().min(end.saturating_add(1));
    if !source.covers_with_budget(read, budget)? {
        return Ok(PodBlock::Withheld(EXCLUDED));
    }
    let spelling = start..spelling_end(code, start, end);
    // The grammar can open a block mid-line, where perl cannot.
    Ok(if start > 0 && code[start - 1] != b'\n' {
        PodBlock::Withheld(OPENER)
    } else if let Some(reason) = inside(code, &spelling, budget)? {
        PodBlock::Withheld(reason)
    } else if pod_comment_only_with_budget(&code[start..end], budget)? {
        PodBlock::CommentOnly(spelling.end)
    } else {
        PodBlock::Documents(spelling.end)
    })
}

/// The spelling ends before the line end of the block's last line. Only a
/// block that no `=cut` line ends holds that line end itself.
fn spelling_end(code: &[u8], start: usize, end: usize) -> usize {
    let block = &code[start..end];
    let mut length = block.len();
    if block.last() == Some(&b'\n') {
        length -= 1;
    }
    if code.get(start + length) == Some(&b'\n') && block[..length].last() == Some(&b'\r') {
        length -= 1;
    }
    start + length
}

/// The lines of a block, where its three readers differ. `Pod::Simple`
/// wants a command word and no `=cut` to open a block. POD processors end
/// a line at any carriage return, perl only at a line feed.
fn inside<B: WorkBudget>(
    code: &[u8],
    spelling: &Range<usize>,
    budget: &B,
) -> Result<Option<&'static str>, B::Error> {
    let block = &code[spelling.clone()];
    if !opens_pod_with_budget(block, budget)? || block.starts_with(b"=cut") {
        return Ok(Some(OPENER));
    }
    let mut lone_return = false;
    let mut early_cut = false;
    for (at, &byte) in block.iter().enumerate() {
        budget.bytes(1)?;
        if byte == b'\r' {
            lone_return |= code.get(spelling.start + at + 1) != Some(&b'\n');
        }
        // Pod::Simple ends a block at any `=cut` prefix, even `=cutting`,
        // where perl and the grammar keep reading.
        if byte == b'\n'
            && let Some(rest) = block[at + 1..].strip_prefix(b"=cut")
        {
            early_cut |= rest.first().is_some_and(u8::is_ascii_alphabetic);
        }
    }
    Ok(if early_cut {
        Some(CLOSER)
    } else {
        lone_return.then_some(LINE_END)
    })
}

/// Whether a line that starts with `=` and an ASCII letter starts in `span`.
/// With an excluded byte in the span or directly before it, nothing is read
/// and the worst case is taken.
pub(super) fn command_line<B: WorkBudget>(
    source: &SourceContext<'_>,
    span: Range<usize>,
    budget: &B,
) -> Result<bool, B::Error> {
    if span.start >= span.end {
        return Ok(false);
    }
    let code = source.bytes();
    if !source.covers_with_budget(span.start.saturating_sub(1)..span.end, budget)? {
        return Ok(true);
    }
    let mut first = span.start == 0 || code[span.start - 1] == b'\n';
    let (mut command, mut found) = (false, false);
    for &byte in &code[span] {
        scan::one(budget)?;
        found = command && byte.is_ascii_alphabetic();
        if found {
            break;
        }
        command = first && byte == b'=';
        first = byte == b'\n';
    }
    Ok(found)
}

impl<'s> Builder<'s> {
    pub(super) fn pod_node(
        &mut self,
        id: NodeId,
        node: &Node<'s>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let raw = node.as_tree_sitter();
        self.pod_doubt.enter(&self.index.source, raw, budget)?;
        match node.kind() {
            "pod_statement" => {
                self.pod_unread(raw.byte_range(), budget)?;
                self.pod_statement(id, budget)
            }
            "data_not_for_compiler" => {
                self.pod_unread(raw.start_byte()..self.index.source.bytes().len(), budget)?;
                let leaf = Some(self.index.canonical.nodes[id.0].evidence);
                self.file_pending(leaf, AssessmentAxis::Occurrence, DATA_SECTION, None);
                Ok(())
            }
            _ => {
                // POD that the grammar may hide: behind its first recovery
                // node, or behind a here-document or a quote-like literal that
                // perl ends elsewhere, whichever the walk meets first.
                let recovery =
                    (raw.is_error() || raw.is_missing()).then_some((raw.start_byte(), HIDDEN));
                if let Some((unread, reason)) = self.pod_doubt.hidden().or(recovery) {
                    self.hidden.start(id, unread, reason);
                }
                Ok(())
            }
        }
    }

    /// The end of the walk: the rest of the input is searched.
    pub(super) fn pod_end(&mut self, budget: &CollectionBudget) -> Result<(), CollectionError> {
        if self.index.profile != Some(Profile::Pod) {
            return Ok(());
        }
        let end = self.index.source.bytes().len();
        in_phase(budget, WorkPhase::Classification, || {
            self.pod_unread(end..end, budget)
        })
    }

    /// Searches the bytes before `span` that no block before held for a line
    /// that starts like a POD command (see [`UnreadSearch`]).
    fn pod_unread(
        &mut self,
        span: Range<usize>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        if let Some(unread) = self.hidden.advance(&span)
            && command_line(&self.index.source, unread, budget)?
        {
            self.hidden_found();
        }
        Ok(())
    }

    fn pod_statement(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let block = self.index.canonical.nodes[id.0].evidence;
        let read = match pod_block(&self.index.source, block.node().as_tree_sitter(), budget)? {
            PodBlock::Withheld(reason) => PodBlock::Withheld(reason),
            read => self
                .pod_doubt
                .reason(block.node().start_byte())
                .map_or(read, PodBlock::Withheld),
        };
        match read {
            PodBlock::Withheld(reason) => {
                self.file_pending(Some(block), AssessmentAxis::Selection, reason, None);
            }
            PodBlock::CommentOnly(end) if self.index.options.retain_directives => {
                let fragment = self.pod_fragment(block, end, budget)?;
                self.index.evidence.push(CandidateEvidence {
                    fragment,
                    disposition: CandidateDisposition::Directive,
                });
            }
            PodBlock::CommentOnly(_) => {}
            PodBlock::Documents(end) => {
                let fragment = self.pod_fragment(block, end, budget)?;
                self.drafts.push(Draft::new(
                    vec![fragment],
                    Some(NodeId(0)),
                    self.index.canonical.parent_or_root(id),
                    DocumentRole::FilePackage,
                ));
            }
        }
        Ok(())
    }

    fn pod_fragment(
        &mut self,
        block: NodeEvidence<'s>,
        end: usize,
        budget: &CollectionBudget,
    ) -> Result<FragmentId, CollectionError> {
        let spelling = block.node().start_byte()..end;
        let source = self.index.source.pieces_with_budget(spelling, budget)?;
        Ok(self.fragment(source, block, FragmentForm::Pod))
    }

    /// A block whose text waits for a join rule is pending work on its
    /// document, not a document without text.
    pub(super) fn pod_pending_text(&mut self, document: DocumentId) {
        let composed = &self.index.facts.documents[document.0];
        if self.index.profile == Some(Profile::Pod)
            && matches!(composed.content, Content::PendingAdapter)
        {
            let block = self.index.facts.fragments[composed.fragments[0].0].node;
            self.file_pending(block, AssessmentAxis::Composition, MIXED, Some(document));
        }
    }
}
