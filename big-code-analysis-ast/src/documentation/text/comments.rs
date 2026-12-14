//! Comment-local cleanup over source coordinates, before any output copying.

use super::source_cursor::SourceCursor;
use super::{TextBuilder, TextError, rust::Input};
use crate::documentation::budget::{self as work, WorkBudget};
use crate::documentation::{Content, Fragment, Origin, Profile, SourceContext, UnavailableReason};
use crate::lang_helpers::doc_text::pod_comment_command;
use crate::lang_helpers::tcl;
use crate::lang_helpers::tcl_family::{self, RowMark};
use std::ops::Range;

pub(super) struct Line {
    pub(super) content: Range<usize>,
    pub(super) ending: Range<usize>,
}

pub(super) struct Block {
    pub(super) lines: Vec<Line>,
    pub(super) rust_decoration: bool,
    pub(super) markdown: bool,
}

fn charge<B: WorkBudget>(budget: &B) -> Result<(), TextError> {
    budget.bytes(1).map_err(Into::into)?;
    Ok(())
}

// The byte range of a fragment that no excluded gap cuts.
fn spelling(fragment: &Fragment<'_>) -> Result<Range<usize>, TextError> {
    match fragment.source.span() {
        Some(span) if !fragment.source.has_excluded_gap() => Ok(span),
        _ => Err(TextError::Unavailable(UnavailableReason::ExcludedGap)),
    }
}

pub(super) fn margin<B: WorkBudget>(bytes: &[u8], budget: &B) -> Result<usize, TextError> {
    let mut count = 0;
    for byte in bytes {
        charge(budget)?;
        if !matches!(byte, b' ' | b'\t') {
            break;
        }
        count += 1;
    }
    Ok(count)
}

/// Whether `bytes` starts with `prefix`, charging each compared byte.
pub(super) fn starts_with<B: WorkBudget>(
    bytes: &[u8],
    prefix: &[u8],
    budget: &B,
) -> Result<bool, TextError> {
    for (actual, expected) in bytes.iter().zip(prefix) {
        charge(budget)?;
        if actual != expected {
            return Ok(false);
        }
    }
    Ok(bytes.len() >= prefix.len())
}

fn splice(bytes: &[u8], at: usize) -> usize {
    if bytes[at..].starts_with(b"\\\r\n") {
        3
    } else if bytes[at..].starts_with(b"\\\n") {
        2
    } else {
        0
    }
}

pub(super) fn lines<B: WorkBudget>(
    bytes: &[u8],
    range: Range<usize>,
    splices: bool,
    budget: &B,
) -> Result<Vec<Line>, TextError> {
    let mut lines = Vec::new();
    let mut start = range.start;
    let mut at = start;
    while at < range.end {
        charge(budget)?;
        let removed = if splices {
            splice(&bytes[..range.end], at)
        } else {
            0
        };
        if removed != 0 {
            for _ in 1..removed {
                charge(budget)?;
            }
            at += removed;
            continue;
        }
        if bytes[at] == b'\n' {
            let end = if at > start && bytes[at - 1] == b'\r' {
                at - 1
            } else {
                at
            };
            lines.push(Line {
                content: start..end,
                ending: end..at + 1,
            });
            start = at + 1;
        }
        at += 1;
    }
    lines.push(Line {
        content: start..range.end,
        ending: range.end..range.end,
    });
    Ok(lines)
}

/// The delimiter shape of one comment.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Delimiters {
    /// A line comment: `//`, `--` or `#`.
    Line,
    /// A C block comment, `/* */`.
    CBlock,
    /// Any other block: a Lua long comment or a Ruby `=begin` block.
    Block,
}

fn delimiters<B: WorkBudget>(
    profile: Profile,
    bytes: &[u8],
    range: Range<usize>,
    budget: &B,
) -> Result<(Range<usize>, Delimiters), TextError> {
    // bca: suppress(abc, cognitive, cyclomatic, halstead, nexits) -- one arm per comment delimiter form, each charging the bytes it reads.
    let raw = &bytes[range.clone()];
    let (prefix, suffix, shape) = if raw.starts_with(b"/*") {
        let prefix = if profile == Profile::GoDoc { 2 } else { 3 };
        if !raw.ends_with(b"*/") {
            return Err(TextError::Unavailable(UnavailableReason::GrammarBoundary));
        }
        let body_end = raw.len() - 2;
        let mut prefix = prefix.min(body_end);
        // javac's `scanDocComment` skips every `*` after `/**`, so `/****/`
        // has no text and `/*** x */` has `x`.
        while profile == Profile::Javadoc && prefix < body_end && raw[prefix] == b'*' {
            charge(budget)?;
            prefix += 1;
        }
        (prefix, 2, Delimiters::CBlock)
    } else if raw.starts_with(b"//") {
        (
            if profile == Profile::GoDoc { 2 } else { 3 },
            0,
            Delimiters::Line,
        )
    } else if raw.starts_with(b"--[") {
        let mut equals = 3;
        while raw.get(equals) == Some(&b'=') {
            charge(budget)?;
            equals += 1;
        }
        if raw.get(equals) == Some(&b'[') {
            let close = equals - 1;
            if raw.len() < equals + 1 + close
                || raw[raw.len() - close] != b']'
                || raw.last() != Some(&b']')
            {
                return Err(TextError::Unavailable(UnavailableReason::GrammarBoundary));
            }
            for byte in &raw[raw.len() - close + 1..raw.len() - 1] {
                charge(budget)?;
                if *byte != b'=' {
                    return Err(TextError::Unavailable(UnavailableReason::GrammarBoundary));
                }
            }
            let mut prefix = equals + 1;
            while raw.get(prefix) == Some(&b'-') {
                charge(budget)?;
                prefix += 1;
            }
            let kept = crate::lang_helpers::doc_text::ldoc_read_spelling(raw, budget)
                .map_err(Into::into)?
                .len();
            if kept < raw.len() {
                return Ok((
                    range.start + prefix.min(kept)..range.start + kept,
                    Delimiters::Block,
                ));
            }
            (prefix, close, Delimiters::Block)
        } else {
            (2, 0, Delimiters::Line)
        }
    } else if raw.starts_with(b"--") {
        let mut prefix = 2;
        while raw.get(prefix) == Some(&b'-') {
            charge(budget)?;
            prefix += 1;
        }
        (prefix, 0, Delimiters::Line)
    } else if raw.starts_with(b"#") {
        // YARD strips the whole leading run (`^(#+)\s{0,1}`); shdoc, Ruff and
        // iRules read one `#` as the marker. shdoc's own strip after it depends
        // on the section (a description row loses every blank, an `@example`
        // row none), so one space is an approximation there.
        let mut prefix = 1;
        while profile == Profile::Yard && raw.get(prefix) == Some(&b'#') {
            charge(budget)?;
            prefix += 1;
        }
        (prefix, 0, Delimiters::Line)
    } else if raw.starts_with(b"=begin") {
        let mut first = 0;
        while first < raw.len() && raw[first] != b'\n' {
            charge(budget)?;
            first += 1;
        }
        let mut last = raw.len();
        while last > first && raw[last - 1] != b'\n' {
            charge(budget)?;
            last -= 1;
        }
        return Ok((
            range.start + (first + 1).min(raw.len())..range.start + last,
            Delimiters::Block,
        ));
    } else {
        return Err(TextError::Unavailable(UnavailableReason::GrammarBoundary));
    };
    let mut start = range.start + prefix;
    let end = range.end - suffix;
    if profile == Profile::Doxygen && bytes.get(start) == Some(&b'<') {
        start += 1;
    }
    Ok((start.min(end)..end, shape))
}

/// Whether `byte` is the one blank a row's marker takes with it: YARD's
/// `\s{0,1}` takes a blank of any kind, every other profile one ASCII space.
fn marker_blank(profile: Profile, byte: u8) -> bool {
    byte == b' ' || (profile == Profile::Yard && matches!(byte, b'\t' | b'\r' | 0x0B | 0x0C))
}

pub(super) fn prepare<B: WorkBudget>(
    profile: Profile,
    context: &SourceContext<'_>,
    fragment: &Fragment<'_>,
    budget: &B,
    source_cleaned: bool,
) -> Result<Block, TextError> {
    let raw = spelling(fragment)?;
    let bytes = context.bytes();
    if profile == Profile::Javadoc && !source_cleaned {
        for pair in bytes[raw.clone()].windows(2) {
            charge(budget)?;
            if pair == b"\\u" {
                return Err(TextError::Unavailable(
                    UnavailableReason::UnsupportedDecoding,
                ));
            }
        }
    }
    let (body, shape) = delimiters(profile, bytes, raw, budget)?;
    let mut lines = lines(bytes, body, profile == Profile::Doxygen, budget)?;
    if profile != Profile::Rust && (profile != Profile::Javadoc || shape != Delimiters::Line) {
        if shape != Delimiters::Block
            && lines.first().is_some_and(|line| {
                bytes[line.content.clone()]
                    .first()
                    .is_some_and(|&byte| marker_blank(profile, byte))
            })
        {
            lines[0].content.start += 1;
        }
        if shape == Delimiters::CBlock
            && let Some(last) = lines.last_mut()
            && !last.content.is_empty()
            && bytes[last.content.end - 1] == b' '
        {
            last.content.end -= 1;
        }
        if shape == Delimiters::CBlock && profile != Profile::GoDoc {
            for line in lines.iter_mut().skip(1) {
                budget.step().map_err(Into::into)?;
                let indent = margin(&bytes[line.content.clone()], budget)?;
                let star = line.content.start + indent;
                if bytes.get(star) == Some(&b'*') && star < line.content.end {
                    line.content.start = star + 1;
                    if line.content.start < line.content.end && bytes[line.content.start] == b' ' {
                        line.content.start += 1;
                    }
                } else if star == line.content.end {
                    line.content.start = star;
                }
            }
        }
    }
    Ok(Block {
        lines,
        rust_decoration: profile == Profile::Rust && shape != Delimiters::Line,
        markdown: profile == Profile::Javadoc && shape == Delimiters::Line,
    })
}

fn append_range<'s, B: WorkBudget>(
    builder: &mut TextBuilder<'s>,
    context: &SourceContext<'s>,
    source: &mut SourceCursor<'_, 's>,
    range: Range<usize>,
    splices: bool,
    budget: &B,
) -> Result<(), TextError> {
    if !splices {
        return source.copy(builder, range, budget);
    }
    let mut start = range.start;
    let mut at = start;
    while at < range.end {
        charge(budget)?;
        let removed = splice(&context.bytes()[..range.end], at);
        if removed == 0 {
            at += 1;
            continue;
        }
        for _ in 1..removed {
            charge(budget)?;
        }
        source.copy(builder, start..at, budget)?;
        at += removed;
        start = at;
    }
    source.copy(builder, start..range.end, budget)
}

pub(in crate::documentation) fn render<'s, B: WorkBudget>(
    profile: Profile,
    context: &SourceContext<'s>,
    fragments: &[&Fragment<'s>],
    budget: &B,
) -> Result<Content<'s>, TextError> {
    match profile {
        Profile::Pod => render_pod(context, fragments, budget),
        Profile::Ruff => render_ruff(context, fragments, budget),
        Profile::Rust => {
            let mut inputs = Vec::with_capacity(fragments.len());
            for &fragment in fragments {
                budget.step().map_err(Into::into)?;
                inputs.push(Input::Comment(fragment));
            }
            super::rust::render(context, &inputs, budget)
        }
        _ => render_local(profile, context, fragments, budget, false),
    }
}

// The rows of a Ruff document, joined as the other line comments are.
fn render_ruff<'s, B: WorkBudget>(
    context: &SourceContext<'s>,
    fragments: &[&Fragment<'s>],
    budget: &B,
) -> Result<Content<'s>, TextError> {
    let mut blocks = Vec::new();
    for fragment in fragments {
        budget.step().map_err(Into::into)?;
        // A row that no comment node carries lies in a body that Tcl ends
        // elsewhere than the grammar does: it is not known to be a comment.
        let carrier = fragment.node.map(|carrier| carrier.node().kind_id());
        if carrier != Some(tcl::BODY_ROW_KINDS.comment) {
            return Err(TextError::Unavailable(UnavailableReason::GrammarBoundary));
        }
        blocks.push(ruff_line(context.bytes(), spelling(fragment)?, budget)?);
    }
    emit_blocks(Profile::Ruff, context, fragments, &blocks, budget)
}

// One row of a Ruff block. `#ruff` and the one separator after it, which
// Ruff! drops with `string range $rest 1 end`, are the marker of a directive
// row. Any other row loses `#` and at most one space, so `## x` keeps its
// second `#`. A row that ends in an odd run of backslashes continues on the
// next row in Tcl, which the grammar reads as something else (#1802): the
// text of its document is not known.
fn ruff_line<B: WorkBudget>(
    bytes: &[u8],
    row: Range<usize>,
    budget: &B,
) -> Result<Block, TextError> {
    if tcl_family::line_continues(&bytes[row.clone()], budget).map_err(Into::into)? {
        return Err(TextError::Unavailable(UnavailableReason::GrammarBoundary));
    }
    let directive =
        tcl::ruff_row(&bytes[row.clone()], budget).map_err(Into::into)? == RowMark::Opens;
    let marker = if directive { tcl::RUFF_MARKER.len() } else { 1 };
    let separated = match bytes[row.clone()].get(marker) {
        Some(&byte) if directive => tcl::ruff_separator(byte),
        Some(b' ') => true,
        _ => false,
    };
    Ok(Block {
        lines: vec![Line {
            content: row.start + marker + usize::from(separated)..row.end,
            ending: row.end..row.end,
        }],
        rust_decoration: false,
        markdown: false,
    })
}

pub(in crate::documentation) fn render_source_cleaned<'s, B: WorkBudget>(
    profile: Profile,
    context: &SourceContext<'s>,
    fragments: &[&Fragment<'s>],
    budget: &B,
) -> Result<Content<'s>, TextError> {
    render_local(profile, context, fragments, budget, true)
}

/// A POD block is its lines as they are spelled, without the `=cut` line
/// that ends it. A block that also holds a `comment` region has no text
/// yet: nothing says how the prose around the region joins.
fn render_pod<'s, B: WorkBudget>(
    context: &SourceContext<'s>,
    fragments: &[&Fragment<'s>],
    budget: &B,
) -> Result<Content<'s>, TextError> {
    let mut blocks = Vec::new();
    for fragment in fragments {
        let lines = pod_lines(context.bytes(), fragment, budget)?;
        if comment_region_opens(context.bytes(), &lines, budget)? {
            return Ok(Content::PendingAdapter);
        }
        blocks.push(Block {
            lines,
            rust_decoration: false,
            markdown: false,
        });
    }
    emit_blocks(Profile::Pod, context, fragments, &blocks, budget)
}

fn pod_lines<B: WorkBudget>(
    bytes: &[u8],
    fragment: &Fragment<'_>,
    budget: &B,
) -> Result<Vec<Line>, TextError> {
    budget.step().map_err(Into::into)?;
    let mut lines = lines(bytes, spelling(fragment)?, false, budget)?;
    if lines.len() > 1 {
        lines.pop_if(|line| bytes[line.content.clone()].starts_with(b"=cut"));
    }
    Ok(lines)
}

fn comment_region_opens<B: WorkBudget>(
    bytes: &[u8],
    lines: &[Line],
    budget: &B,
) -> Result<bool, TextError> {
    let space = crate::documentation::byte_scan::regex_space;
    for line in lines {
        budget.step().map_err(Into::into)?;
        let line = &bytes[line.content.clone()];
        if pod_comment_command(line, b"=for", space, budget).map_err(Into::into)?
            || pod_comment_command(line, b"=begin", space, budget).map_err(Into::into)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn render_local<'s, B: WorkBudget>(
    profile: Profile,
    context: &SourceContext<'s>,
    fragments: &[&Fragment<'s>],
    budget: &B,
    source_cleaned: bool,
) -> Result<Content<'s>, TextError> {
    let mut blocks = Vec::new();
    for fragment in fragments {
        budget.step().map_err(Into::into)?;
        blocks.push(prepare(profile, context, fragment, budget, source_cleaned)?);
    }
    if blocks.first().is_some_and(|block| block.markdown) {
        let mut minimum = usize::MAX;
        for block in &blocks {
            for line in &block.lines {
                budget.step().map_err(Into::into)?;
                let indent = margin(&context.bytes()[line.content.clone()], budget)?;
                if !blank(&context.bytes()[line.content.clone()], false, budget)? {
                    minimum = minimum.min(indent);
                }
            }
        }
        if minimum != usize::MAX {
            for block in &mut blocks {
                for line in &mut block.lines {
                    budget.step().map_err(Into::into)?;
                    if !blank(&context.bytes()[line.content.clone()], false, budget)? {
                        line.content.start += minimum;
                    }
                }
            }
        }
    }
    emit_blocks(profile, context, fragments, &blocks, budget)
}

fn emit_blocks<'s, B: WorkBudget>(
    profile: Profile,
    context: &SourceContext<'s>,
    fragments: &[&Fragment<'s>],
    blocks: &[Block],
    budget: &B,
) -> Result<Content<'s>, TextError> {
    let mut builder = TextBuilder::default();
    let mut first_block = 0;
    let mut last_block = blocks.len();
    while first_block < last_block && empty_block(&blocks[first_block], budget)? {
        first_block += 1;
    }
    while last_block > first_block && empty_block(&blocks[last_block - 1], budget)? {
        last_block -= 1;
    }
    for (position, block) in blocks.iter().enumerate().take(last_block).skip(first_block) {
        budget.step().map_err(Into::into)?;
        if position != first_block {
            builder.transformed("\n", Origin::Synthetic, budget)?;
        }
        let mut source = SourceCursor::new(&fragments[position].source);
        let mut first = 0;
        let mut end = block.lines.len();
        if position == first_block {
            while first < end && block.lines[first].content.is_empty() {
                budget.step().map_err(Into::into)?;
                first += 1;
            }
        }
        if position + 1 == last_block {
            while end > first && block.lines[end - 1].content.is_empty() {
                budget.step().map_err(Into::into)?;
                end -= 1;
            }
        }
        for (index, line) in block.lines[first..end].iter().enumerate() {
            append_range(
                &mut builder,
                context,
                &mut source,
                line.content.clone(),
                profile == Profile::Doxygen,
                budget,
            )?;
            if index + first + 1 < end {
                source.newline(&mut builder, line.ending.clone(), budget)?;
            }
        }
    }
    Ok(builder.finish())
}

fn empty_block<B: WorkBudget>(block: &Block, budget: &B) -> Result<bool, TextError> {
    let content = work::position(&block.lines, |line| Ok(!line.content.is_empty()), budget);
    Ok(content.map_err(Into::into)?.is_none())
}

pub(super) fn blank<B: WorkBudget>(
    bytes: &[u8],
    unicode: bool,
    budget: &B,
) -> Result<bool, TextError> {
    budget.step().map_err(Into::into)?;
    if !unicode {
        return Ok(crate::documentation::byte_scan::position(
            bytes,
            |byte| !matches!(byte, b' ' | b'\t'),
            budget,
        )
        .map_err(Into::into)?
        .is_none());
    }
    Ok(first_visible(bytes, budget)?.is_none())
}

/// The first scalar of `bytes` that is not Unicode white space.
fn first_visible<'b, B: WorkBudget>(
    bytes: &'b [u8],
    budget: &B,
) -> Result<Option<&'b str>, TextError> {
    let mut at = 0;
    while at < bytes.len() {
        let scalar = super::utf8_scalar(&bytes[at..], budget)?;
        if scalar.chars().any(|character| !character.is_whitespace()) {
            return Ok(Some(scalar));
        }
        at += scalar.len();
    }
    Ok(None)
}

pub(super) fn rust_fragments<B: WorkBudget>(
    blocks: &mut [Block],
    bytes: &[u8],
    budget: &B,
) -> Result<(), TextError> {
    for block in blocks {
        budget.step().map_err(Into::into)?;
        // str::lines omits a terminal empty line both before beautification
        // and when rustdoc reads the changed, joined fragment.
        if block.lines.len() > 1 {
            block.lines.pop_if(|line| line.content.is_empty());
        }
        let changed = beautify(block, bytes, budget)?;
        if changed {
            // Rejoining adds LF after every retained line except the last. The
            // second str::lines pass removes one CR, even before a terminal empty.
            let rejoined = block.lines.len().saturating_sub(1);
            for line in &mut block.lines[..rejoined] {
                budget.step().map_err(Into::into)?;
                if bytes[line.content.clone()].last() == Some(&b'\r') {
                    line.content.end -= 1;
                }
            }
        }
        if changed && block.lines.len() > 1 {
            block.lines.pop_if(|line| line.content.is_empty());
        }
    }
    Ok(())
}

fn rust_first_line_star<B: WorkBudget>(bytes: &[u8], budget: &B) -> Result<bool, TextError> {
    Ok(first_visible(bytes, budget)? == Some("*"))
}

fn beautify<B: WorkBudget>(block: &mut Block, bytes: &[u8], budget: &B) -> Result<bool, TextError> {
    if block.lines.len() < 2
        && block
            .lines
            .first()
            .is_none_or(|line| line.ending.is_empty())
    {
        return Ok(false);
    }
    let all_stars = |range: Range<usize>| -> Result<bool, TextError> {
        for byte in &bytes[range] {
            charge(budget)?;
            if *byte != b'*' {
                return Ok(false);
            }
        }
        Ok(true)
    };
    let first = usize::from(all_stars(block.lines[0].content.clone())?);
    let mut end = block.lines.len();
    if end > first
        && !block.lines[end - 1].content.is_empty()
        && all_stars(block.lines[end - 1].content.clone())?
    {
        end -= 1;
    }
    let changed = first != 0 || end != block.lines.len();
    let mut selected = Vec::new();
    for line in block.lines.drain(..).skip(first).take(end - first) {
        budget.step().map_err(Into::into)?;
        selected.push(line);
    }
    block.lines = selected;
    let mut start = 0;
    let mut end = block.lines.len();
    if block.rust_decoration {
        if let Some(line) = block.lines.first()
            && !rust_first_line_star(&bytes[line.content.clone()], budget)?
        {
            start = 1;
        }
        while start < end && blank(&bytes[block.lines[start].content.clone()], true, budget)? {
            start += 1;
        }
        while end > start && blank(&bytes[block.lines[end - 1].content.clone()], true, budget)? {
            end -= 1;
        }
    }
    let mut star_column = None;
    for line in &block.lines[start..end] {
        crate::documentation::budget::in_phase(
            budget,
            crate::documentation::budget::WorkPhase::Decoration,
            || budget.step(),
        )
        .map_err(Into::into)?;
        let indent = margin(&bytes[line.content.clone()], budget)?;
        if line.content.start + indent >= line.content.end
            || bytes[line.content.start + indent] != b'*'
        {
            return Ok(changed);
        }
        if star_column.is_some_and(|column| column != indent) {
            return Ok(changed);
        }
        star_column = Some(indent);
    }
    let Some(column) = star_column else {
        return Ok(changed);
    };
    let prefix =
        &bytes[block.lines[start].content.start..block.lines[start].content.start + column];
    for line in &mut block.lines {
        budget.step().map_err(Into::into)?;
        if starts_with(&bytes[line.content.clone()], prefix, budget)? {
            line.content.start += column;
            let content = &bytes[line.content.clone()];
            if block.rust_decoration
                && (content == b"*" || content.starts_with(b"* ") || content.starts_with(b"**"))
            {
                line.content.start += 1;
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod remediation_tests {
    use super::*;
    use crate::documentation::SourceError;
    use crate::documentation::budget::{CollectionBudget, NoBudget, WorkPhase, cancel_in_phase};
    use std::cell::Cell;

    #[derive(Default)]
    struct CountingBudget {
        bytes: Cell<usize>,
        steps: Cell<usize>,
        fail_byte: Option<usize>,
        fail_step: Option<usize>,
    }

    impl WorkBudget for CountingBudget {
        type Error = SourceError;

        fn checkpoint(&self) -> Result<(), SourceError> {
            Ok(())
        }

        fn step(&self) -> Result<(), SourceError> {
            self.steps.set(self.steps.get() + 1);
            if self.fail_step == Some(self.steps.get()) {
                Err(SourceError::Cancelled)
            } else {
                Ok(())
            }
        }

        fn bytes(&self, count: usize) -> Result<(), SourceError> {
            self.bytes.set(self.bytes.get() + count);
            if self.fail_byte.is_some_and(|at| self.bytes.get() >= at) {
                Err(SourceError::Cancelled)
            } else {
                Ok(())
            }
        }
    }

    /// The content of every line that `prepare` keeps for the documents of
    /// `source`, each checked to run forward.
    #[cfg(any(feature = "ruby", feature = "lua", feature = "cpp", feature = "bash"))]
    fn prepared_lines(language: crate::LANG, source: &[u8]) -> Vec<Range<usize>> {
        use crate::documentation::{DocumentationContext, DocumentationOptions};
        let parser = crate::AnyParser::parse(language, source.to_vec(), None, None).unwrap();
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        let mut contents = Vec::new();
        for document in index.documents() {
            for at in 0..document.get().fragment_count() {
                let fragment = index.facts().document_fragment(document, at).unwrap();
                let profile = index.profile().unwrap();
                let block = prepare(profile, &index.source, fragment.get(), &NoBudget, false);
                for line in block.unwrap().lines {
                    let content = line.content;
                    let text = source.escape_ascii();
                    assert!(content.start <= content.end, "{text}: {content:?}");
                    contents.push(content);
                }
            }
        }
        contents
    }

    /// A row that is only the marker, in a CR LF file, keeps an empty line: the
    /// one blank after the marker is not looked for past the end of its content,
    /// where YARD's blank set would take the carriage return.
    #[cfg(feature = "ruby")]
    #[test]
    fn yard_marker_only_crlf_row_keeps_an_empty_line() {
        // expected: `# a` 0..3 and `# b` 8..11 lose `# `; the row `#` at 5..6 is empty at 7,
        // behind its marker. Alone at the start of the run, `#` is empty at 1 and `##` at 2.
        for (source, contents) in [
            (
                &b"# a\r\n#\r\n# b\r\ndef f; end\r\n"[..],
                vec![2..3, 6..6, 10..11],
            ),
            (b"#\r\n# b\r\ndef f; end\r\n", vec![1..1, 5..6]),
            (b"##\r\n# b\r\ndef f; end\r\n", vec![2..2, 6..7]),
        ] {
            assert_eq!(prepared_lines(crate::LANG::Ruby, source), contents);
        }
    }

    /// The other line-comment profiles take only a space after the marker, so a
    /// marker-only CR LF row is empty behind its marker there too.
    #[cfg(feature = "lua")]
    #[test]
    fn ldoc_marker_only_crlf_row_keeps_an_empty_line() {
        // expected: `--- a` 0..5 and `--- b` 12..17 lose `--- `; `---` at 7..10 is empty at 10.
        let source = b"--- a\r\n---\r\n--- b\r\nfunction f() end\r\n";
        assert_eq!(
            prepared_lines(crate::LANG::Lua, source),
            [4..5, 10..10, 16..17]
        );
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn doxygen_marker_only_crlf_row_keeps_an_empty_line() {
        // expected: `/// a` 0..5 and `/// b` 12..17 lose `/// `; `///` at 7..10 is empty at 10.
        let source = b"/// a\r\n///\r\n/// b\r\nvoid f();\r\n";
        assert_eq!(
            prepared_lines(crate::LANG::Cpp, source),
            [4..5, 10..10, 16..17]
        );
    }

    #[cfg(feature = "bash")]
    #[test]
    fn shdoc_marker_only_crlf_row_keeps_an_empty_line() {
        // expected: `# @description a` 0..16 and `# b` 21..24 lose `# `; `#` at 18..19 is
        // empty at 19.
        let source = b"# @description a\r\n#\r\n# b\r\nf() {\r\n:\r\n}\r\n";
        assert_eq!(
            prepared_lines(crate::LANG::Bash, source),
            [2..16, 19..19, 23..24]
        );
    }

    /// javac skips every `*` after `/**`; that rule is Javadoc's alone. Every
    /// other profile that reads a C block keeps the stars after its prefix
    /// as text: `/** ` for most, `/*` for go/doc.
    #[test]
    fn only_javadoc_drops_the_extra_stars_of_a_block_opener() {
        let source = b"/*** x */";
        let content = |profile| {
            let (range, shape) = delimiters(profile, source, 0..source.len(), &NoBudget).unwrap();
            assert!(shape == Delimiters::CBlock, "{profile:?}");
            range
        };
        // expected: `/***` is 0..4, so Javadoc's text starts at the blank 4; the
        // others keep the third star at 3, go/doc the second at 2; all end before `*/`.
        assert_eq!(content(Profile::Javadoc), 4..7);
        for profile in [
            Profile::Rust,
            Profile::Kdoc,
            Profile::Groovydoc,
            Profile::CsharpXml,
            Profile::BcaPhpSource,
            Profile::Jsdoc,
            Profile::BcaTypescriptSource,
            Profile::Doxygen,
        ] {
            assert_eq!(content(profile), 3..7, "{profile:?}");
        }
        assert_eq!(content(Profile::GoDoc), 2..7);
    }

    #[test]
    fn unicode_first_line_scan_is_bounded_and_charges_each_scalar() {
        for size in [8, 32, 4096] {
            let source = format!("{}*", "\u{2003}".repeat(size));
            let budget = CountingBudget::default();
            assert!(rust_first_line_star(source.as_bytes(), &budget).unwrap());
            // expected: N three-byte scalars followed by one ASCII star, no line steps.
            assert_eq!((budget.bytes.get(), budget.steps.get()), (3 * size + 1, 0));
            let budget = CountingBudget {
                fail_byte: Some(6),
                ..CountingBudget::default()
            };
            assert!(matches!(
                rust_first_line_star(source.as_bytes(), &budget),
                Err(TextError::Source(SourceError::Cancelled))
            ));
            assert_eq!(budget.bytes.get(), 6);
        }
        for bytes in [b"".as_slice(), b" \t", "\u{a0}".as_bytes()] {
            assert!(!rust_first_line_star(bytes, &CountingBudget::default()).unwrap());
        }
        let bytes = "\u{2003}*".as_bytes();
        assert!(matches!(
            rust_first_line_star(&bytes[..2], &CountingBudget::default()),
            Err(TextError::Unavailable(UnavailableReason::InvalidEncoding))
        ));
        assert!(!rust_first_line_star(&bytes[..3], &CountingBudget::default()).unwrap());
    }

    #[test]
    fn second_line_inspection_is_charged_before_trimming() {
        let bytes = b"\na\r\r\nb";
        for fail_step in [None, Some(5)] {
            let mut block = Block {
                lines: lines(bytes, 0..bytes.len(), false, &CountingBudget::default()).unwrap(),
                rust_decoration: false,
                markdown: false,
            };
            let budget = CountingBudget {
                fail_step,
                ..CountingBudget::default()
            };
            let result = rust_fragments(std::slice::from_mut(&mut block), bytes, &budget);
            // expected: one block, two selected lines, one decoration and one rejoined inspection.
            assert_eq!(budget.steps.get(), 5);
            assert_eq!(budget.bytes.get(), 2); // last-line all-stars and first-line ASCII margin.
            if fail_step.is_some() {
                assert!(matches!(
                    result,
                    Err(TextError::Source(SourceError::Cancelled))
                ));
                assert_eq!(block.lines[0].content, 1..3);
            } else {
                result.unwrap();
                assert_eq!(block.lines[0].content, 1..2);
            }
            assert_eq!(block.lines[0].ending, 3..5);
        }
    }

    #[test]
    fn star_column_pass_cancels_on_line_budget_before_byte_budget() {
        let bytes = b"*";
        let mut block = Block {
            lines: (0..2048)
                .map(|_| Line {
                    content: 0..1,
                    ending: 0..0,
                })
                .collect(),
            rust_decoration: false,
            markdown: false,
        };
        let result = cancel_in_phase(WorkPhase::Decoration, || {
            beautify(&mut block, bytes, &CollectionBudget::default())
        });
        assert!(matches!(
            result,
            Err(TextError::Source(
                crate::documentation::SourceError::Cancelled
            ))
        ));
        let mut next = Block {
            lines: vec![Line {
                content: 0..1,
                ending: 0..0,
            }],
            rust_decoration: false,
            markdown: false,
        };
        assert!(!beautify(&mut next, bytes, &CollectionBudget::default()).unwrap());
    }
}
