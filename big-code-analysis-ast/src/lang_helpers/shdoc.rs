//! shdoc source rules for Bash: which function a tagged comment run
//! documents, which rows of a run are not prose, and which nodes of the
//! grammar stand where Bash reads a comment or a command. The source
//! recognition rules (`crate::recognition`) and the collector's reading of
//! a Bash source (`documentation/collector/shdoc.rs`) read this module; no
//! role row and no legacy `Checker` answer does.

pub(crate) mod scan;

use std::ops::Range;

use crate::lang_helpers::doc_comment::node_bytes;
use crate::lang_helpers::doc_text::{
    ShdocRow, shdoc_row_with_budget, shellcheck_directive_with_budget,
};
use crate::node::Node;
use crate::recognition::{OpenerReason, RunContext};
use crate::source::SourceContext;
use crate::work::budget::WorkBudget;
use crate::work::bytes;

/// A function definition, in either spelling.
pub(crate) fn target(node: &Node<'_>) -> bool {
    crate::roles::bash::func_opener::lists_kind(node.kind_id())
}

/// A byte of a name in shdoc's function patterns, `[a-zA-Z0-9_\-:-\\.]`
/// read under `LC_ALL=C`: a letter, a digit, `_`, `-`, `.`, or a byte
/// from `:` to `\`.
fn name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':'..=b'\\')
}

/// `[[:blank:]]`.
fn blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

/// The end of the run of bytes from `at` in `row` that `class` takes.
fn span<B: WorkBudget>(
    row: &[u8],
    at: usize,
    class: fn(u8) -> bool,
    budget: &B,
) -> Result<usize, B::Error> {
    let rest = row.get(at..).unwrap_or_default();
    Ok(at + bytes::position(rest, |byte| !class(byte), budget)?.unwrap_or(rest.len()))
}

/// A row that one of shdoc's two declaration patterns matches, with the
/// span of the name shdoc takes from it.
enum Declaration {
    /// `{` follows the declaration on its row.
    Opens(Range<usize>),
    /// Blanks alone follow it, behind `()` or after `function`.
    Pending(Range<usize>),
}

/// The rest of a declaration whose name is `name`: optional blanks, an
/// optional `()` with optional blanks inside, optional blanks, then `{` or
/// the end of the row.
fn declared<B: WorkBudget>(
    row: &[u8],
    name: Range<usize>,
    keyword: bool,
    budget: &B,
) -> Result<Option<Declaration>, B::Error> {
    let mut next = span(row, name.end, blank, budget)?;
    let mut parentheses = false;
    if row.get(next) == Some(&b'(') {
        let close = span(row, next + 1, blank, budget)?;
        if row.get(close) == Some(&b')') {
            next = span(row, close + 1, blank, budget)?;
            parentheses = true;
        }
    }
    Ok(match row.get(next) {
        Some(b'{') => Some(Declaration::Opens(name)),
        None if keyword || parentheses => Some(Declaration::Pending(name)),
        _ => None,
    })
}

/// What shdoc's declaration patterns read in `row`: where its first byte
/// other than a blank stands, and the declaration, if any. After
/// `function` and a blank the name is the next word; failing that, as for
/// a row without `function`, it is the first word.
fn declaration<B: WorkBudget>(
    row: &[u8],
    budget: &B,
) -> Result<(usize, Option<Declaration>), B::Error> {
    // bca: suppress(nexits) -- one exit for each charged read of the two patterns.
    let lead = span(row, 0, blank, budget)?;
    let word = lead..span(row, lead, name_byte, budget)?;
    if word.is_empty() {
        return Ok((lead, None));
    }
    if row.get(word.clone()) == Some(b"function") {
        let at = span(row, word.end, blank, budget)?;
        if at > word.end {
            let name = at..span(row, at, name_byte, budget)?;
            if !name.is_empty()
                && let Some(found) = declared(row, name, true, budget)?
            {
                return Ok((lead, Some(found)));
            }
        }
    }
    Ok((lead, declared(row, word, false, budget)?))
}

/// What shdoc's function rules do with one row, with `waiting` saying
/// whether a declaration row waits for its `{` (the rules at lines 904 to
/// 951 of the program).
enum RowRule {
    /// `{` follows the declaration on the row: the function named in the
    /// span is documented.
    Opens(Range<usize>),
    /// The row holds only a declaration: it waits for a `{` row, for the
    /// function named in the span.
    Declares(Range<usize>),
    /// The row opens with `{`: the declaration that waits is documented.
    Brace,
    /// The row is blank or holds a `#`: the wait goes on.
    Keeps,
    /// Any other row: no declaration waits any longer.
    Ends,
}

fn row_rule<B: WorkBudget>(row: &[u8], waiting: bool, budget: &B) -> Result<RowRule, B::Error> {
    let (lead, found) = declaration(row, budget)?;
    Ok(match found {
        Some(Declaration::Opens(name)) => RowRule::Opens(name),
        Some(Declaration::Pending(name)) => RowRule::Declares(name),
        None if waiting && row.get(lead) == Some(&b'{') => RowRule::Brace,
        None if waiting && lead == row.len() => RowRule::Keeps,
        None => {
            let rest = row.get(lead..).unwrap_or_default();
            match bytes::position(rest, |byte| byte == b'#', budget)? {
                Some(_) => RowRule::Keeps,
                None => RowRule::Ends,
            }
        }
    })
}

/// Whether shdoc documents the function definition `node`, read as its
/// function patterns read the rows from the function's first byte on.
/// shdoc documents a function where `{` follows its name on its row, or
/// opens a later row below a row that holds only the name, behind `()` or
/// after `function`; each row between them is blank or holds a `#`. That
/// `{` need not open the body: below `f()`, the row `((x)) # c` keeps the
/// declaration, and a `{` row after it documents `f`. A blank is a space
/// or a tab. A row ends at a line feed, and the CR of a CR LF is no byte
/// of the row. The function documented is the one whose name the matching
/// row holds, so once the row of its name is read and the declaration
/// that waits is not its own, the answer is no; so it is at a row that
/// the parse does not include. That only blanks stand before the function
/// on its first row is the collector's question: `Reading::confirm` in
/// `documentation/collector/shdoc.rs`.
fn braced<B: WorkBudget>(
    node: &Node<'_>,
    source: &SourceContext<'_>,
    budget: &B,
) -> Result<bool, B::Error> {
    // bca: suppress(halstead, nexits) -- one loop carries shdoc's wait across rows.
    let Some(name) = node.child_by_field_name("name") else {
        return Ok(false);
    };
    let own = name.start_byte()..name.end_byte();
    let start = node.start_byte();
    let mut pending = None;
    let mut at = start;
    for line in bytes::lines(source.bytes().get(start..).unwrap_or_default(), budget) {
        let line = line?;
        let end = at + line.len();
        if end > node.end_byte() && !source.covers_with_budget(start..end, budget)? {
            return Ok(false);
        }
        let row = line.strip_suffix(b"\r").unwrap_or(line);
        let placed = |name: Range<usize>| at + name.start..at + name.end;
        match row_rule(row, pending.is_some(), budget)? {
            RowRule::Opens(name) => return Ok(placed(name) == own),
            RowRule::Brace => return Ok(pending == Some(own)),
            RowRule::Declares(name) => pending = Some(placed(name)),
            RowRule::Keeps => {}
            RowRule::Ends => return Ok(false),
        }
        at = end + 1;
        if at > own.start && pending.as_ref() != Some(&own) {
            return Ok(false);
        }
    }
    Ok(false)
}

/// A row that is not prose: the `#!` row at the first byte of the source,
/// or a ShellCheck directive.
pub(crate) fn directive_with_budget<B: WorkBudget>(
    node: &Node<'_>,
    code: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    let comment = node_bytes(node, code);
    Ok((node.start_byte() == 0 && comment.starts_with(b"#!"))
        || shellcheck_directive_with_budget(comment, budget)?)
}

/// What shdoc reads in the rows of a run, its directive rows left out: the
/// class of the first row, whether a row is a tag line, and whether one
/// is a file tag line.
#[derive(Default)]
struct RunRows {
    opening: Option<ShdocRow>,
    tagged: bool,
    file: bool,
}

fn run_rows<B: WorkBudget>(run: &RunContext<'_, '_>, budget: &B) -> Result<RunRows, B::Error> {
    let mut rows = RunRows::default();
    for member in run.members {
        budget.step()?;
        if !directive_with_budget(member, run.code(), budget)? {
            let row = shdoc_row_with_budget(node_bytes(member, run.code()), budget)?;
            rows.opening.get_or_insert(row);
            rows.tagged |= row != ShdocRow::Text;
            rows.file |= row == ShdocRow::FileTag;
        }
    }
    Ok(rows)
}

/// What the run `run` is, read as shdoc reads its rows: nothing, the
/// documentation of the function directly below it, or a document whose
/// owner this profile does not decide yet. Whether its rows and the
/// function stand where Bash reads them is the collector's question:
/// `Reading::confirm` in `documentation/collector/shdoc.rs`.
pub(crate) fn opener_with_budget<B: WorkBudget>(
    run: &RunContext<'_, '_>,
    budget: &B,
) -> Result<Option<OpenerReason>, B::Error> {
    let rows = run_rows(run, budget)?;
    if !rows.tagged {
        return Ok(None);
    }
    if rows.file || rows.opening == Some(ShdocRow::Text) {
        return Ok(Some(OpenerReason::Explicit));
    }
    Ok(match &run.below {
        Some(below) if target(below) => {
            braced(below, run.source, budget)?.then_some(OpenerReason::FollowingItem)
        }
        // A node with a syntax error may be a function the grammar could
        // not read (`f() for …`): the document stays, without an owner.
        Some(below) if below.has_error() || below.is_missing() => Some(OpenerReason::Explicit),
        _ => None,
    })
}
