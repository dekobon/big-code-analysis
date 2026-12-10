//! shdoc source rules for Bash: which function a tagged comment run
//! documents, which rows of a run are not prose, and which nodes of the
//! grammar stand where Bash reads a comment or a command. The source
//! recognition rules (`crate::recognition`) and the collector's reading of
//! a Bash source (`documentation/collector/shdoc.rs`) read this module; no
//! role row and no legacy `Checker` answer does.

pub(crate) mod scan;

use crate::documentation::streaming::positional::{OpenerReason, RunContext};
use crate::lang_helpers::doc_comment::node_bytes;
use crate::lang_helpers::doc_text::{
    ShdocRow, shdoc_row_with_budget, shellcheck_directive_with_budget,
};
use crate::languages::Bash;
use crate::node::Node;
use crate::work::budget::WorkBudget;

/// A function definition, in either spelling.
pub(crate) fn target(node: &Node<'_>) -> bool {
    crate::roles::bash::func_opener::lists_kind(node.kind_id())
}

/// Whether the body of the function definition `node` opens with `{`.
/// shdoc documents a function only where `{` follows the name on its row,
/// or opens a row below a row that holds only the name; any other body
/// ends the run for it. A `compound_statement` of the grammar may open
/// with `((`.
fn braced(node: &Node<'_>) -> bool {
    node.child_by_field_name("body")
        .and_then(|body| body.child(0))
        .is_some_and(|first| first.kind_id() == Bash::LBRACE as u16)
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
        Some(below) if target(below) => braced(below).then_some(OpenerReason::FollowingItem),
        // A node with a syntax error may be a function the grammar could
        // not read (`f() for …`): the document stays, without an owner.
        Some(below) if below.has_error() || below.is_missing() => Some(OpenerReason::Explicit),
        _ => None,
    })
}
