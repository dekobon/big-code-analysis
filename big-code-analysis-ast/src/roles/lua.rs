//! Lua's role rows. The Halstead keyword roles (#1693), the
//! paying-construct roles — `Comparison`, `ShortCircuit`, `EagerLogical`,
//! `Ternary`, `CaseArm`, `Guard`, `NullSafe` (#1694, #1695) — the space
//! tree (#1696) and the control flow — `Branch`, `Switch`, `Loop`,
//! `Catch`, `ElseIf`, `Exit` (#1697) — and
//! the documentation rows (#1699) are declared.

use crate::lang_helpers::doc_comment::{
    node_bytes, outside_function_bodies_with_budget, run_continues_with_budget,
};
use crate::lang_helpers::doc_text::ldoc_opener_with_budget;
use crate::node::child;
use crate::recognition::SourceProfileRules;
use crate::role_table;
use crate::work::budget::{NoBudget, WorkBudget, infallible};
use crate::{Ancestors, Lua, LuaCode, Node};

/// Whether an assignment names one plain or dotted target (`x = 1`,
/// `M.x = 1`): LDoc's `get_fun_name` stops at `,`, `<` and `[`, so
/// `local a, b = …`, `local x <const> = …` and `M[1] = …` name no item.
fn assigns_one_name(node: &Node<'_>) -> bool {
    infallible(assigns_one_name_with_budget(node, &NoBudget))
}

fn assigns_one_name_with_budget<B: WorkBudget>(
    node: &Node<'_>,
    budget: &B,
) -> Result<bool, B::Error> {
    // The grammar always emits the `variable_list` first, empty when
    // recovery had to invent the target (`= 1` on its own).
    let Some(targets) = node.child(0) else {
        return Ok(false);
    };
    let mut named = false;
    for child in targets.children() {
        budget.step()?;
        if !child.is_named() {
            continue;
        }
        if named || !is_dotted_name(&child, budget)? {
            return Ok(false);
        }
        named = true;
    }
    Ok(named)
}

/// An identifier, or a `.` index of one (`M.a.b`).
fn is_dotted_name<B: WorkBudget>(node: &Node, budget: &B) -> Result<bool, B::Error> {
    let mut cursor = node.as_tree_sitter().walk();
    loop {
        budget.step()?;
        let part = cursor.node();
        if part.is_named()
            && !matches!(
                part.kind_id().into(),
                Lua::Identifier | Lua::DotIndexExpression | Lua::DotIndexExpression2
            )
        {
            return Ok(false);
        }
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            budget.step()?;
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return Ok(true);
            }
        }
    }
}

/// Whether a `local` declaration assigns one name (`local x = 1`, not
/// a bare `local x`).
fn declares_one_name(node: &Node<'_>) -> bool {
    infallible(declares_one_name_with_budget(node, &NoBudget))
}

fn declares_one_name_with_budget<B: WorkBudget>(
    node: &Node<'_>,
    budget: &B,
) -> Result<bool, B::Error> {
    for child in node.children() {
        budget.step()?;
        if matches!(
            child.kind_id().into(),
            Lua::AssignmentStatement | Lua::AssignmentStatement2
        ) && assigns_one_name_with_budget(&child, budget)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a table field has a name (`new = function … end`): the
/// bracket form starts with `[` and a positional field has no `=`.
fn field_has_a_name(node: &Node<'_>) -> bool {
    node.child(0)
        .is_some_and(|name| name.kind_id() == Lua::Identifier)
        && node.child(1).is_some_and(|eq| eq.kind_id() == Lua::EQ)
}

/// Whether a `return` returns a function or a table — the module
/// shapes LDoc documents as an item, not an exit.
fn returns_a_function_or_table(node: &Node<'_>) -> bool {
    infallible(returns_a_function_or_table_with_budget(node, &NoBudget))
}

/// `returns_a_function_or_table` under a work budget.
fn returns_a_function_or_table_with_budget<B: WorkBudget>(
    node: &Node<'_>,
    budget: &B,
) -> Result<bool, B::Error> {
    let lists = |c: &Node| {
        matches!(
            c.kind_id().into(),
            Lua::ExpressionList | Lua::ExpressionList2
        )
    };
    let Some(list) = child(node, lists, budget)? else {
        return Ok(false);
    };
    Ok(child(&list, Node::is_named, budget)?.is_some_and(|value| {
        // role-bypass: allow(Closure) — what a returned value documents
        // as, not whether it is a closure
        matches!(
            value.kind_id().into(),
            Lua::FunctionDefinition | Lua::TableConstructor
        )
    }))
}

/// The `DocTarget` row under a budget: the four gated owners ask their
/// gates here, and every other kind asks the row, whose gates read no
/// bytes and no chain.
pub(crate) fn target_with_budget<B: WorkBudget>(
    node: &Node<'_>,
    budget: &B,
) -> Result<bool, B::Error> {
    const _: () = assert!(!doc_target::TEXT_GATED && !doc_target::CHAIN_GATED);
    match node.kind_id().into() {
        Lua::AssignmentStatement | Lua::AssignmentStatement2 => {
            assigns_one_name_with_budget(node, budget)
        }
        Lua::VariableDeclaration | Lua::VariableDeclaration2 => {
            declares_one_name_with_budget(node, budget)
        }
        Lua::ReturnStatement => returns_a_function_or_table_with_budget(node, budget),
        _ => Ok(doc_target::owns(node, &[], Ancestors::unknown())),
    }
}

/// Whether a comment opens an LDoc block where LDoc reads one: it opens
/// `---`, it does not sit in a function body (LDoc documents what a
/// module declares; a `---` block in a body — LuaLS's `---@type` on a
/// local, an LDoc `@fixme` — annotates the code there), and it is not
/// the continuation of a `--` group that a trailing comment on the row
/// above opened. Whether the block then *documents* — has text, and an
/// item, a tag or the file's first position — is the content decision
/// `Checker::is_doc_run_opener` makes over the run, which needs the
/// sibling after it.
fn opens_an_ldoc_block_where_ldoc_reads<'a>(
    node: &Node<'a>,
    code: &[u8],
    ancestors: Ancestors<'a, '_>,
) -> bool {
    infallible(opens_with_budget(node, code, ancestors, &NoBudget))
}

pub(crate) fn opens_with_budget<'a, B: WorkBudget>(
    node: &Node<'a>,
    code: &[u8],
    ancestors: Ancestors<'a, '_>,
    budget: &B,
) -> Result<bool, B::Error> {
    use crate::Checker;
    if !ldoc_opener_with_budget(node_bytes(node, code), budget)? {
        return Ok(false);
    }
    // The shared step keeps one definition of the question the
    // `FoldLane::DocInBody` memo answers for every caller in a walk.
    if !outside_function_bodies_with_budget::<LuaCode, _>(node, code, ancestors, budget)? {
        return Ok(false);
    }
    if let Some(head) = ancestors.siblings_before_with_budget(node, budget)?.next()
        && LuaCode::is_comment(&head)
        && run_continues_with_budget::<SourceProfileRules<LuaCode>, _>(&head, node, code, budget)?
    {
        return ldoc_opener_with_budget(node_bytes(&head, code), budget);
    }
    Ok(true)
}

/// Whether a `function_call` is `error(…)` or `os.exit(…)`, by the text
/// of its `name` field. Invalid UTF-8 reads as no match.
fn error_or_os_exit(node: &Node<'_>, code: &[u8]) -> bool {
    node.child_by_field_name("name")
        .is_some_and(|name| matches!(name.utf8_text(code), Some("error" | "os.exit")))
}

role_table! {
    lang: Lua;
    Call { owns [FunctionCall] }
    StringLit { owns [String] }
    // The one `binary_expression` kind carries every binary operator;
    // its `operator` field says which, so the owner is gated on the
    // field. `~=` is Lua's inequality. `<` / `>` are gated to that
    // parent for a token error recovery strands; the rest occur
    // nowhere else.
    Comparison {
        owns [BinaryExpression(holds_payer)]
        pays [
            EQEQ, TILDEEQ, LTEQ, GTEQ,
            LT under BinaryExpression, GT under BinaryExpression,
        ]
        project "operator"
    }
    // `and` / `or`, the word spellings, each a kind of its own that
    // occurs only as a `binary_expression`'s operator.
    ShortCircuit {
        owns [BinaryExpression(holds_payer)]
        pays [And, Or]
        project "operator"
    }
    EagerLogical { absent "Lua's `and` / `or` are lazy; it has no eager boolean operator" }
    Ternary { absent "Lua has no ternary expression; `a and b or c` is a chain" }
    NullSafe { absent "Lua has no optional navigation or null coalescing" }
    CaseArm { absent "Lua has no switch-like construct" }
    Guard { absent "Lua has no guard clause" }
    // Lua counts statement nodes, so every row here is plain (#1697).
    Branch { owns [IfStatement] }
    Switch { absent "Lua has no switch-like construct" }
    // The numeric and generic `for` are one `for_statement`; `repeat …
    // until` is a loop with its test at the end.
    Loop { owns [ForStatement, WhileStatement, RepeatStatement] }
    Catch { absent "Lua has no exception handling; `pcall` is a call" }
    // The grammar gives `elseif` a statement node of its own, a direct
    // child of the `if_statement`, so the clause *is* the else-if and pays
    // for itself; no nested `if` is ever an else-if here.
    ElseIf { owns [ElseifStatement(pays_itself)] pays [] }
    // `return`, and the abrupt-exit builtins `error(…)` (unwinds to the
    // nearest `pcall`) and `os.exit(…)`, each a `function_call` whose
    // `name` field spells the callee — `error` a bare identifier,
    // `os.exit` a `dot_index_expression` — told by text, so a user `foo()`
    // or `myError()` is not counted.
    Exit { owns [ReturnStatement, FunctionCall(text_gated_by error_or_os_exit no_chain)] }
    Modifier { absent "Lua has no modifier keywords; `local` is a declaration" }
    // `local` and `function`, each a leaf under an unlisted
    // `function_declaration` / `variable_declaration` / `function_definition`.
    DeclKeyword { owns [Local, Function] }
    Primitive { absent "Lua has no type names" }
    // The three aliased `function_declaration` ids (`function f`,
    // `function M.f`, `local function f`) are the callables; an
    // anonymous `function () … end` is the closure and opens a space.
    FuncOpener {
        owns [
            FunctionDeclaration(callable opens Function),
            FunctionDeclaration2(callable opens Function),
            FunctionDeclaration3(callable opens Function),
            FunctionDefinition(opens Function),
        ]
    }
    Closure { owns [FunctionDefinition] }
    Container { owns [Chunk(opens Unit)] }
    Member { absent "Lua has no container to hold a member" }
    // The one comment kind. LDoc marks a *block* by its opener (`---`)
    // and continues it over the `--` rows below: documentation is a
    // property of the run, decided once at its opener (`DocRunOpener`),
    // so no single comment is a `DocComment` by itself (#1699).
    Comment { owns [Comment] }
    DocComment { absent "an LDoc block is documentation as a run opened by `---`, never one comment by a marker" }
    Docstring { absent "Lua documents with LDoc comments, not string literals" }
    // What LDoc's `item_follows` (`lang.lua`) documents under a block: a
    // `function` statement, local or not (three aliased ids); an
    // assignment to one plain or dotted name, local or not; a table
    // field with a name; a `return` of a function or a table. Read by
    // the content decision in `Checker::is_doc_run_opener` of the
    // statement after a block — *not* by `Checker::is_doc_target`,
    // which stays the trait default: LDoc attaches nothing to a
    // declaration a plain `--` run precedes, and forwarding this row
    // there would let one document. Every target here is a positional
    // item, none a space-tree member — the parity exceptions
    // `roles/doc_tests/parity.rs` records.
    DocTarget {
        owns [
            FunctionDeclaration,
            FunctionDeclaration2,
            FunctionDeclaration3,
            AssignmentStatement(gated_by assigns_one_name no_chain),
            AssignmentStatement2(gated_by assigns_one_name no_chain),
            VariableDeclaration(gated_by declares_one_name no_chain),
            VariableDeclaration2(gated_by declares_one_name no_chain),
            Field(gated_by field_has_a_name no_chain),
            ReturnStatement(gated_by returns_a_function_or_table no_chain),
        ]
    }
    // The opener candidate: a `---` comment where LDoc reads one. The
    // Checker decides the rest of the run's content.
    DocRunOpener { owns [Comment(text_gated_by opens_an_ldoc_block_where_ldoc_reads)] }
    DocRunDirective { absent "LDoc reads no directive comment" }
    DocBodyResidual { absent "only the functions hold an LDoc block in a body; the trait default" }
}
