//! Recognition rule sets: fallible, budget-aware counterparts of the public
//! infallible `Checker` documentation hooks, shared by the LOC and source views.

use std::marker::PhantomData;

mod view;
mod vocabulary;

pub use view::marker_reads;
pub(crate) use view::{CandidateView, loc_marker};
pub use vocabulary::{OpenerReason, PositionalDocs, RunContext, RunEnd, UnresolvedReason};

use crate::lang_helpers::{doc_comment::node_bytes, doc_text, doxygen};
use crate::source::SourceContext;
use crate::work::budget::WorkBudget;
use crate::{Ancestors, Checker, LANG, Node};

crate::observation::counter!(target_queries, cfg(any(test, feature = "test-support")));
crate::observation::counter!(
    target_computations,
    cfg(any(test, feature = "test-support"))
);

/// Evaluates `$call` with `$row` aliased to the C-family row type of
/// `T::lang()`, or yields `None` outside the Doxygen languages: the Doxygen
/// kernels are generic over a row type that `T` itself is not bound by.
macro_rules! per_doxygen_row {
    (|$row:ident| $call:expr) => {
        match T::lang() {
            crate::LANG::C => {
                type $row = crate::CCode;
                Some($call)
            }
            crate::LANG::Cpp => {
                type $row = crate::CppCode;
                Some($call)
            }
            crate::LANG::Mozcpp => {
                type $row = crate::MozcppCode;
                Some($call)
            }
            crate::LANG::Objc => {
                type $row = crate::ObjcCode;
                Some($call)
            }
            _ => None,
        }
    };
}

/// Recognition and attachment operations shared by the LOC and source candidate views.
pub(crate) trait RecognitionRules {
    type Checker: Checker;
    fn separately_assessed_trivia(_node: &Node<'_>) -> bool {
        false
    }
    fn start_row<B: WorkBudget>(node: &Node<'_>, budget: &B) -> Result<usize, B::Error>;
    /// Whether a sibling whose `start_row` is `row` stands below a run that
    /// ends on `end_row`, where the run can document it.
    fn below(end_row: usize, row: usize) -> bool {
        row == end_row.saturating_add(1)
    }
    /// Whether comment `next`, which stands where it can continue the run of
    /// comment `prev`, joins that run.
    fn joins(_prev: &Node<'_>, _next: &Node<'_>) -> bool {
        true
    }
    /// Whether the run from `first` to `last` documents nothing, whatever
    /// follows.
    fn detached<B: WorkBudget>(
        _first: &Node<'_>,
        _last: &Node<'_>,
        _code: &[u8],
        _budget: &B,
    ) -> Result<bool, B::Error> {
        Ok(false)
    }
    /// The statement that `comment`, a lone comment trailing code on its row,
    /// documents, with the statement's own chain.
    fn trailing<'s, 'c, B: WorkBudget>(
        _comment: &Node<'s>,
        _ancestors: Ancestors<'s, 'c>,
        _code: &[u8],
        _budget: &B,
    ) -> Result<Option<(Node<'s>, Ancestors<'s, 'c>)>, B::Error> {
        Ok(None)
    }
    fn marker<B: WorkBudget>(node: &Node<'_>, code: &[u8], budget: &B) -> Result<bool, B::Error>;

    fn target<'s, B: WorkBudget>(
        node: &Node<'s>,
        code: &[u8],
        ancestors: Ancestors<'s, '_>,
        budget: &B,
    ) -> Result<bool, B::Error>;
    fn forward<'s, B: WorkBudget>(
        node: &Node<'s>,
        context: &SourceContext<'s>,
        ancestors: Ancestors<'s, '_>,
        budget: &B,
    ) -> Result<Option<bool>, B::Error>;
    fn skips<'s, B: WorkBudget>(
        node: &Node<'s>,
        ancestors: Ancestors<'s, '_>,
        budget: &B,
    ) -> Result<bool, B::Error>;
    fn gathers<B: WorkBudget>(node: &Node<'_>, code: &[u8], budget: &B) -> Result<bool, B::Error>;
    fn opener<'s, B: WorkBudget>(
        run: &RunContext<'_, 's>,
        ancestors: Ancestors<'s, '_>,
        budget: &B,
    ) -> Result<Result<Option<OpenerReason>, UnresolvedReason>, B::Error>;
    fn directive<B: WorkBudget>(node: &Node<'_>, code: &[u8], budget: &B)
    -> Result<bool, B::Error>;
    fn ends<B: WorkBudget>(node: &Node<'_>, code: &[u8], budget: &B) -> Result<bool, B::Error>;
}

/// Adapts infallible `Checker` hooks for shared recognition; used by LOC and as the
/// source-profile fallback.
pub(crate) struct CheckerRules<T>(PhantomData<T>);
/// Budget-aware per-language recognition for source-documentation extraction, with
/// `Checker` fallbacks.
///
/// Lua's LOC runs also call its `ends` and `joins`, through `run_continues_with_budget`
/// in `checker/lua.rs` and `roles/lua.rs`, so a change to either that reaches the Lua
/// case can move Lua DLOC.
pub(crate) struct SourceProfileRules<T>(PhantomData<T>);

impl<T: Checker + crate::traits::LanguageInfo> RecognitionRules for SourceProfileRules<T> {
    type Checker = T;
    fn separately_assessed_trivia(node: &Node<'_>) -> bool {
        // Attribute interiors have their own occurrence/content assessment; only intervening gaps break binding.
        T::lang() == LANG::Rust && node.kind() == "attribute_item"
    }
    fn start_row<B: WorkBudget>(node: &Node<'_>, budget: &B) -> Result<usize, B::Error> {
        if T::lang() == LANG::Ruby {
            crate::checker::ruby::start_row_with_budget(node, budget)
        } else {
            Ok(T::doc_target_start_row(node))
        }
    }
    fn below(end_row: usize, row: usize) -> bool {
        match T::lang() {
            // LDoc's `parse_file` skips the whole space token after a block,
            // blank rows included, before it asks `item_follows`.
            LANG::Lua => row > end_row,
            // YARD's `insert_comments` asks a statement for a block that ends
            // on the row above it, then on the row above that.
            LANG::Ruby => crate::checker::ruby::yard_reaches(end_row, row),
            _ => CheckerRules::<T>::below(end_row, row),
        }
    }
    fn detached<B: WorkBudget>(
        first: &Node<'_>,
        last: &Node<'_>,
        code: &[u8],
        budget: &B,
    ) -> Result<bool, B::Error> {
        if T::lang() == LANG::Ruby {
            crate::checker::ruby::source_documents_nothing(first, last, code, budget)
        } else {
            CheckerRules::<T>::detached(first, last, code, budget)
        }
    }
    fn trailing<'s, 'c, B: WorkBudget>(
        comment: &Node<'s>,
        ancestors: Ancestors<'s, 'c>,
        code: &[u8],
        budget: &B,
    ) -> Result<Option<(Node<'s>, Ancestors<'s, 'c>)>, B::Error> {
        if T::lang() == LANG::Ruby {
            crate::checker::ruby::source_trailing_with_budget(comment, ancestors, code, budget)
        } else {
            CheckerRules::<T>::trailing(comment, ancestors, code, budget)
        }
    }
    fn joins(prev: &Node<'_>, next: &Node<'_>) -> bool {
        // YARD's `on_comment` appends a row to the block above only at the
        // same column.
        if T::lang() == LANG::Ruby {
            prev.as_tree_sitter().start_position().column
                == next.as_tree_sitter().start_position().column
        } else {
            CheckerRules::<T>::joins(prev, next)
        }
    }
    fn marker<B: WorkBudget>(node: &Node<'_>, code: &[u8], budget: &B) -> Result<bool, B::Error> {
        if T::lang() == LANG::Rust && T::is_comment(node) {
            crate::roles::rust::doc_marker_with_budget(node, budget)
        } else {
            Ok(T::is_source_doc_comment(node, code))
        }
    }

    fn target<'s, B: WorkBudget>(
        node: &Node<'s>,
        code: &[u8],
        ancestors: Ancestors<'s, '_>,
        budget: &B,
    ) -> Result<bool, B::Error> {
        target_queries::record();
        ancestors.try_memoised(crate::node::MemoQuestion::SourceDocTarget, node, || {
            // bca: suppress(cyclomatic) -- one dispatch over every language's native target rule.
            target_computations::record();
            if let Some(target) =
                per_doxygen_row!(|Row| doxygen::doxygen_target_with_budget::<Row, _>(
                    node, code, ancestors, budget
                ))
            {
                return target;
            }
            match T::lang() {
                LANG::Csharp if conditional_kind(node.kind()) => Ok(true),
                LANG::Go => crate::roles::go::doc_target_with_budget(node, ancestors, budget),
                LANG::Ruby => {
                    crate::checker::ruby::source_target_with_budget(node, code, ancestors, budget)
                }
                LANG::Lua => crate::checker::lua::target_with_budget(node, budget),
                LANG::Bash => Ok(crate::lang_helpers::shdoc::target(node)),
                LANG::Php => crate::roles::php::target_with_budget(node, code, ancestors, budget),
                LANG::Javascript => {
                    crate::roles::javascript::doc_target_with_budget(node, code, ancestors, budget)
                }
                LANG::Mozjs => {
                    crate::roles::mozjs::doc_target_with_budget(node, code, ancestors, budget)
                }
                LANG::Typescript | LANG::Tsx
                    if ancestors.parent(node).is_some_and(|parent| {
                        matches!(parent.kind(), "export_statement" | "ambient_declaration")
                    }) =>
                {
                    Ok(false)
                }
                LANG::Typescript => {
                    crate::roles::typescript::doc_target_with_budget(node, code, ancestors, budget)
                }
                LANG::Tsx => {
                    crate::roles::tsx::doc_target_with_budget(node, code, ancestors, budget)
                }
                LANG::Python => Ok(crate::lang_helpers::python::python_is_docstring_owner(node)),
                _ => CheckerRules::<T>::target(node, code, ancestors, budget),
            }
        })
    }
    fn forward<'s, B: WorkBudget>(
        node: &Node<'s>,
        context: &SourceContext<'s>,
        ancestors: Ancestors<'s, '_>,
        budget: &B,
    ) -> Result<Option<bool>, B::Error> {
        let code = context.bytes();
        if let Some(forward) = per_doxygen_row!(|Row| {
            doxygen::doxygen_binds_forward_with_budget::<Row, _>(node, code, ancestors, budget)
        }) {
            return Ok(Some(forward?));
        }
        let bytes = node_bytes(node, code);
        match T::lang() {
            LANG::Php => {
                crate::checker::php::source_forward_with_budget(node, context, ancestors, budget)
            }
            LANG::Javascript | LANG::Mozjs => {
                Ok(Some(!doc_text::jsdoc_virtual_with_budget(bytes, budget)?))
            }
            LANG::Typescript | LANG::Tsx => {
                Ok(Some(!doc_text::tsdoc_module_with_budget(bytes, budget)?))
            }
            _ => CheckerRules::<T>::forward(node, context, ancestors, budget),
        }
    }
    fn skips<'s, B: WorkBudget>(
        node: &Node<'s>,
        ancestors: Ancestors<'s, '_>,
        budget: &B,
    ) -> Result<bool, B::Error> {
        per_doxygen_row!(|Row| doxygen::doxygen_skips_with_budget::<Row, _>(
            node, ancestors, budget
        ))
        .unwrap_or_else(|| CheckerRules::<T>::skips(node, ancestors, budget))
    }
    fn gathers<B: WorkBudget>(node: &Node<'_>, code: &[u8], budget: &B) -> Result<bool, B::Error> {
        per_doxygen_row!(|_Row| doxygen::doxygen_standalone_with_budget(
            node_bytes(node, code),
            budget,
        ))
        .unwrap_or_else(|| CheckerRules::<T>::gathers(node, code, budget))
    }
    fn opener<'s, B: WorkBudget>(
        run: &RunContext<'_, 's>,
        ancestors: Ancestors<'s, '_>,
        budget: &B,
    ) -> Result<Result<Option<OpenerReason>, UnresolvedReason>, B::Error> {
        match T::lang() {
            LANG::Ruby => Ok(Ok(crate::checker::ruby::source_opener_with_budget(
                run, ancestors, budget,
            )?)),
            LANG::Lua => crate::checker::lua::source_opener_with_budget(run, ancestors, budget),
            LANG::Bash => Ok(Ok(crate::lang_helpers::shdoc::opener_with_budget(
                run, budget,
            )?)),
            _ => CheckerRules::<T>::opener(run, ancestors, budget),
        }
    }
    fn directive<B: WorkBudget>(
        node: &Node<'_>,
        code: &[u8],
        budget: &B,
    ) -> Result<bool, B::Error> {
        let bytes = node_bytes(node, code);
        match T::lang() {
            LANG::Go => doc_text::go_directive_with_budget(bytes, budget),
            LANG::Ruby => doc_text::ruby_magic_comment_with_budget(bytes, budget),
            LANG::Bash => crate::lang_helpers::shdoc::directive_with_budget(node, code, budget),
            _ => CheckerRules::<T>::directive(node, code, budget),
        }
    }
    fn ends<B: WorkBudget>(node: &Node<'_>, code: &[u8], budget: &B) -> Result<bool, B::Error> {
        if T::lang() == LANG::Lua && T::is_comment(node) {
            doc_text::lua_long_comment_with_budget(node_bytes(node, code), budget)
        } else {
            CheckerRules::<T>::ends(node, code, budget)
        }
    }
}

impl<T: Checker> RecognitionRules for CheckerRules<T> {
    type Checker = T;
    fn start_row<B: WorkBudget>(node: &Node<'_>, _: &B) -> Result<usize, B::Error> {
        Ok(T::doc_target_start_row(node))
    }
    fn marker<B: WorkBudget>(node: &Node<'_>, code: &[u8], _: &B) -> Result<bool, B::Error> {
        Ok(T::is_source_doc_comment(node, code))
    }

    fn target<'s, B: WorkBudget>(
        node: &Node<'s>,
        code: &[u8],
        ancestors: Ancestors<'s, '_>,
        _: &B,
    ) -> Result<bool, B::Error> {
        Ok(T::is_source_doc_target(node, code, ancestors))
    }
    fn forward<'s, B: WorkBudget>(
        node: &Node<'s>,
        context: &SourceContext<'s>,
        ancestors: Ancestors<'s, '_>,
        _: &B,
    ) -> Result<Option<bool>, B::Error> {
        Ok(T::source_doc_binds_forward(node, context, ancestors))
    }
    fn skips<'s, B: WorkBudget>(
        node: &Node<'s>,
        ancestors: Ancestors<'s, '_>,
        _: &B,
    ) -> Result<bool, B::Error> {
        Ok(T::source_doc_binding().is_some_and(|binding| (binding.skips)(node, ancestors)))
    }
    fn gathers<B: WorkBudget>(node: &Node<'_>, code: &[u8], _: &B) -> Result<bool, B::Error> {
        Ok(T::source_doc_binding()
            .and_then(|binding| binding.gathers)
            .is_some_and(|gathers| gathers(node, code)))
    }
    fn opener<'s, B: WorkBudget>(
        run: &RunContext<'_, 's>,
        ancestors: Ancestors<'s, '_>,
        _: &B,
    ) -> Result<Result<Option<OpenerReason>, UnresolvedReason>, B::Error> {
        Ok(T::source_doc_run_opener(run, ancestors))
    }
    fn directive<B: WorkBudget>(node: &Node<'_>, code: &[u8], _: &B) -> Result<bool, B::Error> {
        Ok(T::is_doc_run_directive(node, code))
    }
    fn ends<B: WorkBudget>(node: &Node<'_>, code: &[u8], _: &B) -> Result<bool, B::Error> {
        Ok(T::ends_doc_run(node, code))
    }
}

/// Tests target eligibility under the requested LOC or source candidate view.
pub(crate) fn candidate_target_with_budget<'s, R: RecognitionRules, B: WorkBudget>(
    view: CandidateView<'_>,
    node: &Node<'s>,
    code: &[u8],
    ancestors: Ancestors<'s, '_>,
    budget: &B,
) -> Result<bool, B::Error> {
    budget.step()?;
    match view {
        CandidateView::Loc => Ok(R::Checker::is_doc_target(node, code, ancestors)),
        CandidateView::Source(_)
            if view.covers_with_budget(node.start_byte()..node.end_byte(), budget)? =>
        {
            R::target(node, code, ancestors, budget)
        }
        CandidateView::Source(_) => Ok(false),
    }
}

pub(crate) fn conditional_kind(kind: &str) -> bool {
    matches!(
        kind,
        "preproc_if" | "preproc_ifdef" | "preproc_else" | "preproc_elif" | "preproc_elifdef"
    )
}
