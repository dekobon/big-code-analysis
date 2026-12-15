//! Places where perl may read a line as literal text and the grammar reads
//! a POD block: after a syntax error, in the body of a `format`, beside a
//! here-document, and after a quote-like literal that perl reads
//! differently.
//!
//! Where a construct starts and ends is a claim of the grammar. The rules
//! here read the bytes by perl's own rule and compare: a literal in
//! `pod_literal`, a format in `pod_format`, and here what opens a
//! here-document and where perl ends its body.
//!
//! The walk hands every node to [`Doubt::enter`], in tree order. The state
//! only moves forward: once every later block is doubtful, nothing more is
//! read, and a format's body is scanned once, whatever it holds. Behind a
//! here-document that perl ends elsewhere than the grammar, or a literal that
//! perl ends before the grammar, POD may stand that the grammar reads as text:
//! [`Doubt::hidden`] says where the search for it starts.

use std::collections::VecDeque;
use std::ops::Range;

use super::pod_format::{format_body, format_end};
use super::pod_literal::{LONGEST_OPERATOR, Quote, Reading, name, operator};
use crate::documentation::SourceContext;
use crate::documentation::budget::WorkBudget;
use crate::documentation::byte_scan as scan;

const RECOVERY: &str = "POD block follows a syntax error, where perl may read literal text";
const FORMAT: &str = "POD block lies in the body of a format, or after one whose end is not known";
const UNREAD_OPENER: &str =
    "POD block follows a here-document opener that the grammar did not read";
const HEREDOC: &str = "POD block lies beside a here-document that perl may read differently";
const LITERAL: &str = "POD block follows a quote-like literal that perl may read differently";
/// The package of perl's built-in functions: a quote-like operator word
/// behind it is the operator for perl.
const CORE_PREFIX: &[u8] = b"CORE::";
/// The keyword that opens a format.
const FORMAT_KEYWORD: &[u8] = b"format";
const HIDDEN_HEREDOC: &str = "POD may stand after a here-document that perl ends elsewhere, where the grammar reads no POD block";
const HIDDEN_LITERAL: &str = "POD may stand after a quote-like literal that perl ends earlier, where the grammar reads no POD block";

/// What the walk has entered so far that makes a later block doubtful.
#[derive(Debug, Default)]
pub(super) struct Doubt {
    /// The latched reason every remaining POD block is withheld: the first
    /// such place in the tree.
    remaining_blocks_reason: Option<&'static str>,
    /// The last format, from its keyword to the end of its last line.
    format: Range<usize>,
    /// The `.` that ends that format, until the walk enters a node there.
    last_line: Option<usize>,
    /// The `<<` of the last opener that the grammar did read.
    read_opener: Option<usize>,
    /// Each opener whose body the walk has not entered, from its `<<` to the
    /// end of its tag. Bodies follow their openers in order.
    openers: VecDeque<Range<usize>>,
    /// Where perl starts the body of an opener on the row of the last body
    /// it read: on the line behind that body.
    next_body: usize,
    /// The row on which the next body must start.
    body_row: usize,
    /// Where the search for POD that the grammar may hide starts, and why.
    hidden: Option<(usize, &'static str)>,
    /// The end of the last literal that perl ends where the grammar does. A
    /// literal node that starts before it lies in that literal's text, whose
    /// end perl finds before it reads the code in it, so it is not read.
    literal_end: usize,
}

/// How perl reads the body that the grammar gives a here-document.
enum Body {
    /// perl ends it at the grammar's end tag. Its next body starts here.
    Same(usize),
    /// perl ends it elsewhere and reads code from here on, or reads no end
    /// and the input ends here.
    Elsewhere(usize),
    /// An excluded byte, or an opener or a body that the rule cannot read:
    /// nothing is known.
    Unread,
}

impl Doubt {
    /// Where the search for POD that the grammar may hide starts, and why:
    /// where perl reads code again behind a here-document that it ends
    /// elsewhere than the grammar, or behind a quote-like literal that it ends
    /// before the grammar. It is told once, after the walk entered that node.
    pub(super) fn hidden(&mut self) -> Option<(usize, &'static str)> {
        self.hidden.take()
    }

    /// Why a block that starts at `start` is not read.
    pub(super) fn reason(&self, start: usize) -> Option<&'static str> {
        if self.remaining_blocks_reason.is_some() {
            self.remaining_blocks_reason
        } else if start < self.format.end {
            Some(FORMAT)
        } else {
            (!self.openers.is_empty()).then_some(HEREDOC)
        }
    }

    pub(super) fn enter<B: WorkBudget>(
        &mut self,
        source: &SourceContext<'_>,
        node: tree_sitter::Node<'_>,
        budget: &B,
    ) -> Result<(), B::Error> {
        let start = node.start_byte();
        if self.remaining_blocks_reason.is_some() {
            // Every later block is withheld: nothing more is read.
        } else if node.is_error() || node.is_missing() {
            self.remaining_blocks_reason = Some(RECOVERY);
        } else if start < self.format.end {
            // Picture text: the grammar's reading of it says nothing, except
            // whether a node starts at the dot of the format's last line.
            if self.last_line == Some(start) {
                self.last_line = None;
            }
        } else if self.last_line.take().is_some() {
            self.remaining_blocks_reason = Some(FORMAT);
        } else {
            self.remaining_blocks_reason = self.code(source, node, budget)?;
        }
        Ok(())
    }

    /// A node outside every format. Returns why later blocks are doubtful.
    fn code<B: WorkBudget>(
        &mut self,
        source: &SourceContext<'_>,
        node: tree_sitter::Node<'_>,
        budget: &B,
    ) -> Result<Option<&'static str>, B::Error> {
        let spelling = node.start_byte()..node.end_byte();
        match Quote::of(node.kind()) {
            Some(_) if spelling.start < self.literal_end => Ok(None),
            Some(quote) => Ok(match quote.reading(source, spelling.clone(), budget)? {
                Reading::Same => {
                    self.literal_end = spelling.end;
                    None
                }
                Reading::Opener => Some(UNREAD_OPENER),
                Reading::Early(end) => {
                    self.hidden = Some((spelling.start + end, HIDDEN_LITERAL));
                    Some(LITERAL)
                }
                Reading::Different => Some(LITERAL),
            }),
            None if node.kind() == "identifier" => self.word(source, spelling, budget),
            None => self.heredoc(source, node, budget),
        }
    }

    /// An identifier that perl may read as a keyword: `format`, or a
    /// quote-like operator behind `CORE::`, which the grammar reads as a
    /// name. An identifier with an excluded byte is not read and counts as
    /// the keyword it may be.
    fn word<B: WorkBudget>(
        &mut self,
        source: &SourceContext<'_>,
        word: Range<usize>,
        budget: &B,
    ) -> Result<Option<&'static str>, B::Error> {
        if word.len() >= FORMAT_KEYWORD.len() {
            self.format_keyword(source, word, budget)?;
        } else if word.len() <= LONGEST_OPERATOR {
            return Ok(core_operator(source, word, budget)?.then_some(LITERAL));
        }
        Ok(None)
    }

    /// An identifier that may be the keyword `format`: where the bytes
    /// behind it open a format, its body is read to the line that ends it.
    fn format_keyword<B: WorkBudget>(
        &mut self,
        source: &SourceContext<'_>,
        word: Range<usize>,
        budget: &B,
    ) -> Result<(), B::Error> {
        let code = source.bytes();
        let read = source.covers_with_budget(word.clone(), budget)?;
        if (!read || code[word.clone()] == *FORMAT_KEYWORD)
            && let Some(body) = format_start(source, word.end, budget)?
        {
            let last = format_end(&code[body..], budget)?;
            self.last_line = last.as_ref().map(|line| body + line.start);
            self.format = word.start..last.map_or(code.len(), |line| body + line.end);
        }
        Ok(())
    }

    /// The nodes of a here-document. Returns why later blocks are doubtful.
    fn heredoc<B: WorkBudget>(
        &mut self,
        source: &SourceContext<'_>,
        node: tree_sitter::Node<'_>,
        budget: &B,
    ) -> Result<Option<&'static str>, B::Error> {
        let (start, end) = (node.start_byte(), node.end_byte());
        let misread = match node.kind() {
            "heredoc_initializer" => {
                self.read_opener = Some(start);
                self.openers.push_back(start..end);
                self.body_row = node.end_position().row;
                false
            }
            "<<" if self.read_opener != Some(start) => {
                return Ok(opens_heredoc(source, end, budget)?.then_some(UNREAD_OPENER));
            }
            "heredoc_body_statement" => {
                let late = node.start_position().row != self.body_row;
                self.body_row = node.end_position().row;
                let read = match self.openers.pop_front() {
                    Some(opener) => self.body(source, opener, node, budget)?,
                    None => Body::Unread,
                };
                match read {
                    Body::Same(next) => {
                        self.next_body = next;
                        late
                    }
                    Body::Elsewhere(resumes) => {
                        self.hidden = Some((resumes, HIDDEN_HEREDOC));
                        true
                    }
                    Body::Unread => true,
                }
            }
            _ => false,
        };
        Ok(misread.then_some(HEREDOC))
    }

    /// How perl reads the body that the grammar gives the here-document of
    /// `opener`, from its `<<` to the end of its tag: the grammar's end tag
    /// is the last node of `body`. With an excluded byte from the opener to
    /// the two bytes behind that end tag nothing is read.
    fn body<B: WorkBudget>(
        &self,
        source: &SourceContext<'_>,
        opener: Range<usize>,
        body: tree_sitter::Node<'_>,
        budget: &B,
    ) -> Result<Body, B::Error> {
        // bca: suppress(nexits) -- the two unread outcomes and one exit for each charged scan.
        let code = source.bytes();
        let Some(end_tag) = last_child(body, budget)?
            .filter(|tag| tag.kind() == "heredoc_end_identifier" && opener.end <= tag.start_byte())
        else {
            return Ok(Body::Unread);
        };
        let read = opener.start..code.len().min(end_tag.end_byte() + 2);
        if !source.covers_with_budget(read, budget)? {
            return Ok(Body::Unread);
        }
        let tag = Tag::read(&code[opener.clone()], budget)?;
        let from = self.body_start(code, opener.end..end_tag.start_byte(), budget)?;
        match tag.zip(from) {
            Some((tag, from)) => tag.read_body(source, from, end_tag, budget),
            None => Ok(Body::Unread),
        }
    }

    /// Where perl starts the body of the opener that ends at `span.start`: on
    /// the line behind the opener's, or behind the body perl read last where
    /// the two openers share a row. `None` where no line starts before
    /// `span.end`, the grammar's end tag.
    fn body_start<B: WorkBudget>(
        &self,
        code: &[u8],
        span: Range<usize>,
        budget: &B,
    ) -> Result<Option<usize>, B::Error> {
        if span.start < self.next_body {
            return Ok((self.next_body <= span.end).then_some(self.next_body));
        }
        let line_feed = scan::position(&code[span.clone()], |byte| byte == b'\n', budget)?;
        Ok(line_feed.map(|at| span.start + at + 1))
    }
}

/// The tag of a here-document, as perl reads its opener.
struct Tag<'c> {
    /// What a line must hold to end the body.
    word: &'c [u8],
    /// `<<~`: blanks and tabs may stand before the tag on that line.
    indented: bool,
}

impl<'c> Tag<'c> {
    /// The tag of the opener `spelling`, from its `<<` to the end of its tag,
    /// where a `~` may follow the `<<`. Each byte is read once.
    fn read<B: WorkBudget>(spelling: &'c [u8], budget: &B) -> Result<Option<Self>, B::Error> {
        for _ in spelling {
            scan::one(budget)?;
        }
        Ok(spelling.strip_prefix(b"<<").and_then(|rest| {
            let (indented, rest) = rest
                .strip_prefix(b"~")
                .map_or((false, rest), |rest| (true, rest));
            tag_word(rest).map(|word| Self { word, indented })
        }))
    }

    /// How perl reads a body that starts at `from`, before `end_tag`, where
    /// the grammar ends it. The grammar's end tag is perl's where it fills
    /// its line and no earlier line ends the body. Where it does not fill its
    /// line (it stands in the middle of the line, is indented in a plain
    /// here-document, or has a blank behind it) or is missing, perl's last
    /// line is looked for from `from` on, behind the end tag too. The bytes
    /// up to two behind the end tag are known to be included; an excluded
    /// byte behind them stops the rule.
    fn read_body<B: WorkBudget>(
        &self,
        source: &SourceContext<'_>,
        from: usize,
        end_tag: tree_sitter::Node<'_>,
        budget: &B,
    ) -> Result<Body, B::Error> {
        let code = source.bytes();
        let grammar = end_tag.byte_range();
        let fills_line = !end_tag.is_missing()
            && grammar
                .start
                .checked_sub(1)
                .is_some_and(|before| code[before] == b'\n')
            && self.ends(&code[grammar.clone()]);
        match fills_line.then(|| line_end(code, grammar.end)).flatten() {
            Some(next) => Ok(match self.last_line(&code[from..grammar.start], budget)? {
                Some(end) => Body::Elsewhere(from + end),
                None => Body::Same(next),
            }),
            None if source.covers_with_budget(grammar.end..code.len(), budget)? => {
                let end = self.last_line(&code[from..], budget)?;
                Ok(Body::Elsewhere(end.map_or(code.len(), |end| from + end)))
            }
            None => Ok(Body::Unread),
        }
    }

    /// Whether perl ends the body at `line`, without its line feed: the line
    /// is the tag, behind blanks and tabs only after `<<~`, and a carriage
    /// return that ends the line is no part of it.
    fn ends(&self, line: &[u8]) -> bool {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let blanks = if self.indented {
            line.iter()
                .take_while(|byte| matches!(byte, b' ' | b'\t'))
                .count()
        } else {
            0
        };
        line[blanks..] == *self.word
    }

    /// Where the first line of `lines` that ends the body ends: behind its
    /// line feed, or at the end of `lines` for a last line without one. An
    /// empty rest behind the last line feed is no line. Each byte is read
    /// once.
    fn last_line<B: WorkBudget>(
        &self,
        lines: &[u8],
        budget: &B,
    ) -> Result<Option<usize>, B::Error> {
        let mut start = 0;
        for line in scan::lines(lines, budget) {
            let line = line?;
            let end = start + line.len();
            let fed = end < lines.len();
            if (fed || !line.is_empty()) && self.ends(line) {
                return Ok(Some(if fed { end + 1 } else { end }));
            }
            start = end + 1;
        }
        Ok(None)
    }
}

/// The tag behind `<<` and an optional `~`: a word directly behind them, also
/// behind a `\`, or a tag in quotes behind optional blanks and tabs. A quoted
/// tag that holds a backslash is not read: perl drops one before a quote.
fn tag_word(rest: &[u8]) -> Option<&[u8]> {
    let blanks = rest
        .iter()
        .take_while(|byte| matches!(byte, b' ' | b'\t'))
        .count();
    match &rest[blanks..] {
        [quote @ (b'"' | b'\'' | b'`'), word @ .., close] if close == quote => {
            (!word.iter().any(|byte| byte == quote || *byte == b'\\')).then_some(word)
        }
        [b'"' | b'\'' | b'`', ..] => None,
        word if blanks == 0 => {
            let word = word.strip_prefix(b"\\").unwrap_or(word);
            let named = word.iter().all(|&byte| name(byte));
            (named && !word.is_empty()).then_some(word)
        }
        _ => None,
    }
}

/// The last child of `node`, one step for each child: tree-sitter reaches it
/// only past the others, and a here-document body has one child for each
/// interpolation and escape before its end tag.
fn last_child<'t, B: WorkBudget>(
    node: tree_sitter::Node<'t>,
    budget: &B,
) -> Result<Option<tree_sitter::Node<'t>>, B::Error> {
    let mut last = None;
    for child in node.children(&mut node.walk()) {
        budget.step()?;
        last = Some(child);
    }
    Ok(last)
}

/// Where the next line starts if a line feed, or a carriage return and a
/// line feed, ends a line at `at`.
fn line_end(code: &[u8], at: usize) -> Option<usize> {
    match code.get(at..)? {
        [b'\n', ..] => Some(at + 1),
        [b'\r', b'\n', ..] => Some(at + 2),
        _ => None,
    }
}

/// Whether the `<<` operator that ends at `shift`, and that the grammar
/// reads as a shift, may open a here-document for perl: `~`, `\`, a letter
/// or `_` stands directly behind it; or a quote, directly or behind blanks
/// and tabs; or a digit where white space stands before the operator, as
/// in `print $fh <<1`.
fn opens_heredoc<B: WorkBudget>(
    source: &SourceContext<'_>,
    shift: usize,
    budget: &B,
) -> Result<bool, B::Error> {
    let code = source.bytes();
    let read = shift.saturating_sub(3)..code.len().min(shift + 1);
    if !source.covers_with_budget(read.clone(), budget)? {
        return Ok(true);
    }
    Ok(match code[read] {
        [.., b'"' | b'\'' | b'`' | b'~' | b'\\' | b'_'] => true,
        [.., tag] if tag.is_ascii_alphabetic() => true,
        [.., b' ' | b'\t'] => quoted_tag(source, shift + 1, budget)?,
        [before, _, _, tag] => before.is_ascii_whitespace() && tag.is_ascii_digit(),
        _ => false,
    })
}

/// Whether a quote stands at `from` or behind the blanks and tabs there.
/// With an excluded byte behind `from` nothing is read and the worst case
/// is taken.
fn quoted_tag<B: WorkBudget>(
    source: &SourceContext<'_>,
    from: usize,
    budget: &B,
) -> Result<bool, B::Error> {
    let code = source.bytes();
    if !source.covers_with_budget(from..code.len(), budget)? {
        return Ok(true);
    }
    let rest = &code[from..];
    let tag = scan::position(rest, |byte| !matches!(byte, b' ' | b'\t'), budget)?;
    Ok(tag.is_some_and(|at| matches!(rest[at], b'"' | b'\'' | b'`')))
}

/// Whether the identifier `word`, of one or two bytes, spells a quote-like
/// operator directly behind `CORE::`: the operator for perl, a name for the
/// grammar. The text of that literal is code for the grammar. A word too
/// near the start of the input for `CORE::` to stand before it is a name.
fn core_operator<B: WorkBudget>(
    source: &SourceContext<'_>,
    word: Range<usize>,
    budget: &B,
) -> Result<bool, B::Error> {
    let Some(from) = word.start.checked_sub(CORE_PREFIX.len()) else {
        return Ok(false);
    };
    let code = source.bytes();
    let read = from..word.end;
    Ok(!source.covers_with_budget(read.clone(), budget)?
        || (code[read].starts_with(CORE_PREFIX) && operator(&code[word])))
}

/// Where the body of the format starts whose keyword ends at `keyword`, if
/// the bytes behind it open one. With an excluded byte behind the keyword
/// nothing is read and the worst case is taken: a body without a last line.
fn format_start<B: WorkBudget>(
    source: &SourceContext<'_>,
    keyword: usize,
    budget: &B,
) -> Result<Option<usize>, B::Error> {
    let code = source.bytes();
    Ok(if source.covers_with_budget(keyword..code.len(), budget)? {
        format_body(&code[keyword..], budget)?.map(|body| keyword + body)
    } else {
        Some(code.len())
    })
}
