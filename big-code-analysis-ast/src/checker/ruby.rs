//! `Checker` implementation for Ruby.
#![allow(clippy::wildcard_imports, clippy::enum_glob_use)]

use super::*;
use crate::documentation::UnresolvedReason;
use crate::documentation::budget::{NoBudget, WorkBudget, child, infallible};
use crate::documentation::byte_scan as scan;
use crate::documentation::streaming::positional::{OpenerReason, RunContext};
use crate::lang_helpers::doc_comment::node_bytes;
use crate::lang_helpers::doc_text::ruby_magic_comment_with_budget;
use crate::lang_helpers::ruby::{
    RubyView, YardScope, ruby_documented_call_with_budget, ruby_yard_reads_with_budget,
    source_yard_directive_with_budget,
};
use crate::node::MemoQuestion;

/// The statement a comment run directly above `node` documents: `node`
/// itself, or the statement a wrapper stands for. A statement modifier
/// (`X = 1 unless defined?(X)`, `def m; end if c`) documents its
/// statement, as YARD reads it. The grammar parks a doc comment that
/// precedes the first statement of a `class` / `module` body or of a
/// brace block outside the `body_statement` / `block_body` wrapper, so
/// the wrapper stands in for its first child; `BodyStatement2` is the
/// hidden `_body_statement`, kept as a defensive arm, and `dloc.rs` pins
/// that the grammar never emits it. A loop rather than recursion: a chain
/// of modifiers as long as the file must not exhaust the walker's stack
/// (#1597, as for Lua's dotted targets). `None` for an empty wrapper.
/// The core comes with its own chain, so a row gate that reads the chain
/// answers for the core and not for the wrapper it sits in (lesson
/// 103): `node`'s own chain when `node` is the core, else `node`'s
/// extended by each wrapper descended through, ending in the core's
/// parent. The chain is derived on the first wrapper hit and not
/// before, so an unwrapped statement, the common case, borrows the chain
/// it was asked with and allocates nothing. A derivation per question
/// was an `O(depth)` copy before #1805, which a documented statement at
/// each nesting level made quadratic (`loc/ruby-nested-doc-constants`);
/// it is one small allocation now.
fn ruby_documented_core<'a, 'c, B: WorkBudget>(
    node: &Node<'a>,
    ancestors: Ancestors<'a, 'c>,
    budget: &B,
    mut visit: impl FnMut(Node<'a>),
) -> Result<Option<(Node<'a>, Option<ChildAncestors<'a, 'c>>)>, B::Error> {
    let mut node = *node;
    let mut chain: Option<ChildAncestors<'a, 'c>> = None;
    loop {
        budget.step()?;
        visit(node);
        let inner = match node.kind_id().into() {
            // role-bypass: allow(Branch) — the modifier's body is the
            // documented item; doc attachment, not membership
            // The `None` arms are defensive: the grammar requires a
            // modifier's `body`, and an empty body is no node at all rather
            // than an empty wrapper, so neither has a spelling.
            Ruby::IfModifier | Ruby::UnlessModifier => node.child_by_field_name("body"),
            Ruby::BodyStatement | Ruby::BodyStatement2 | Ruby::BlockBody => node.child(0),
            _ => return Ok(Some((node, chain))),
        };
        let Some(inner) = inner else {
            return Ok(None);
        };
        match &mut chain {
            Some(chain) => chain.descend(&node),
            None => chain = Some(ancestors.of_children(&node)),
        }
        node = inner;
    }
}

/// The first statement of a `then` wrapper (`Then`, 243 — `Then2`, 55, is
/// the keyword token, never a wrapper), or `None` for any other node.
fn ruby_then_first_statement<'a>(node: &Node<'a>) -> Option<Node<'a>> {
    infallible(ruby_then_with_budget(node, &NoBudget))
}

pub(crate) fn start_row_with_budget<B: WorkBudget>(
    node: &Node<'_>,
    budget: &B,
) -> Result<usize, B::Error> {
    Ok(ruby_then_with_budget(node, budget)?
        .unwrap_or(*node)
        .start_row())
}

fn ruby_then_with_budget<'a, B: WorkBudget>(
    node: &Node<'a>,
    budget: &B,
) -> Result<Option<Node<'a>>, B::Error> {
    if node.kind_id() == Ruby::Then {
        child(node, Node::is_named, budget)
    } else {
        Ok(None)
    }
}

fn ruby_doc_target<'a>(
    node: &Node<'a>,
    code: &[u8],
    ancestors: Ancestors<'a, '_>,
    view: RubyView,
) -> bool {
    infallible(ruby_doc_target_with_budget(
        node, code, ancestors, view, &NoBudget,
    ))
}

/// The `DocTarget` question of the source view: the YARD reading of
/// [`ruby_doc_target_with_budget`].
pub(crate) fn source_target_with_budget<'a, B: WorkBudget>(
    node: &Node<'a>,
    code: &[u8],
    ancestors: Ancestors<'a, '_>,
    budget: &B,
) -> Result<bool, B::Error> {
    ruby_doc_target_with_budget(node, code, ancestors, RubyView::Source, budget)
}

fn ruby_doc_target_with_budget<'a, B: WorkBudget>(
    node: &Node<'a>,
    code: &[u8],
    ancestors: Ancestors<'a, '_>,
    view: RubyView,
    budget: &B,
) -> Result<bool, B::Error> {
    match ruby_core_answer(node, code, ancestors, view, budget)? {
        Some(needs) => ruby_yard_reads_with_budget(needs, node, ancestors, view, budget),
        None => Ok(false),
    }
}

/// The scope the statement `node` stands for needs YARD to read it in, or
/// `None` when that statement is no target. The source view memoises the
/// answer for `node` and every wrapper it descended through.
#[allow(clippy::similar_names)]
fn ruby_core_answer<'a, B: WorkBudget>(
    node: &Node<'a>,
    code: &[u8],
    ancestors: Ancestors<'a, '_>,
    view: RubyView,
    budget: &B,
) -> Result<Option<YardScope>, B::Error> {
    // bca: suppress(abc, cognitive) -- one memoised question: the memo hit, the `then` and wrapper descent, and the answer written for every wrapper.
    let source = view == RubyView::Source;
    let target_memo = source
        .then(|| ancestors.node_memo(MemoQuestion::DocCoreTarget))
        .flatten();
    let namespace_memo = source
        .then(|| ancestors.node_memo(MemoQuestion::DocCoreNamespace))
        .flatten();
    if let Some(target) = target_memo.and_then(|memo| memo.get(node)) {
        // Both memos are written together for the same nodes, below.
        let namespace = namespace_memo.and_then(|memo| memo.get(node)) == Some(true);
        return Ok(target.then_some(if namespace {
            YardScope::Namespace
        } else {
            YardScope::DefBody
        }));
    }
    let (statement, chain) = match ruby_then_with_budget(node, budget)? {
        Some(first) => (first, Some(ancestors.of_children(node))),
        None => (*node, None),
    };
    let statement_chain = chain.as_ref().map_or(ancestors, ChildAncestors::get);
    let mut wrappers = Vec::new();
    let Some((core, core_chain)) =
        ruby_documented_core(&statement, statement_chain, budget, |visited| {
            if source && visited.id() != node.id() {
                wrappers.push(visited);
            }
        })?
    else {
        return Ok(None);
    };
    let core_chain = core_chain
        .as_ref()
        .map_or(statement_chain, ChildAncestors::get);
    let target = if crate::roles::ruby::call::lists_kind(core.kind_id()) {
        ruby_documented_call_with_budget(&core, code, budget)?
    } else {
        crate::roles::ruby::doc_target::owns(&core, code, core_chain)
    };
    let needs = YardScope::of(&core);
    let namespace = needs == YardScope::Namespace;
    if let Some(memo) = target_memo {
        memo.set(node, target);
    }
    if let Some(memo) = namespace_memo {
        memo.set(node, namespace);
    }
    for wrapper in wrappers {
        budget.step()?;
        if let Some(memo) = target_memo {
            memo.set(&wrapper, target);
        }
        if let Some(memo) = namespace_memo {
            memo.set(&wrapper, namespace);
        }
    }
    Ok(target.then_some(needs))
}

/// Whether a comment opens with RDoc's `##`: exactly two hashes, the half
/// of `doc_text::ruby_directive_opener` that does not read `@!`.
fn rdoc_opener(bytes: &[u8]) -> bool {
    bytes.starts_with(b"##") && bytes.get(2) != Some(&b'#')
}

/// Whether the run opens a directive block YARD reads: its first member is
/// RDoc's `##`, or any member is a YARD `@!` directive, and the block sits
/// where YARD reads one. Every member reads `@!` as `on_comment` leaves it,
/// after at most one blank, so `#  @!method` is prose here; the legacy
/// `DocRunOpener` row, which the LOC metric reads, keeps its wider reading.
pub(crate) fn source_opener_with_budget<'a, B: WorkBudget>(
    run: &RunContext<'_, 'a>,
    ancestors: Ancestors<'a, '_>,
    budget: &B,
) -> Result<Option<OpenerReason>, B::Error> {
    let Some(first) = run.members.first() else {
        return Ok(None);
    };
    let mut opens = rdoc_opener(node_bytes(first, run.code()))
        || source_yard_directive_with_budget(first, run.code(), budget)?;
    if !opens {
        for member in run.members.iter().skip(1) {
            budget.step()?;
            if source_yard_directive_with_budget(member, run.code(), budget)? {
                opens = true;
                break;
            }
        }
    }
    Ok((opens
        && ruby_yard_reads_with_budget(
            YardScope::Namespace,
            first,
            ancestors,
            RubyView::Source,
            budget,
        )?)
    .then_some(OpenerReason::Explicit))
}

/// Whether YARD refuses the block that `last` ends: `add_comment` returns
/// before it attaches a block whose last line is `#-`, so the block documents
/// nothing, not even through a directive.
pub(crate) fn source_detached_with_budget<B: WorkBudget>(
    last: &Node<'_>,
    code: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    let bytes = node_bytes(last, code);
    Ok(scan::trim_end(bytes, budget)? == b"#-")
}

/// The block YARD still finds for a statement on `row` past a row of code,
/// given `block`, the sibling before that code. The code asked first and
/// took any block it found, except one `add_comment` refused; a block in
/// reach past code ends on the row before it.
fn refused_past_code<'a, B: WorkBudget>(
    block: Option<Node<'a>>,
    row: usize,
    code: &[u8],
    budget: &B,
) -> Result<Option<Node<'a>>, B::Error> {
    match block {
        Some(block) if RubyCode::is_comment(&block) && yard_reaches(block.end_row(), row) => {
            Ok(source_detached_with_budget(&block, code, budget)?.then_some(block))
        }
        _ => Ok(None),
    }
}

/// Whether `on_comment` appends `next`'s row to the block `prev` ends: a
/// comment on the row above, at the same column.
fn yard_appends(prev: &Node<'_>, next: &Node<'_>) -> bool {
    RubyCode::is_comment(prev)
        && prev.end_row() + 1 == next.start_row()
        && prev.as_tree_sitter().start_position().column
            == next.as_tree_sitter().start_position().column
}

/// Whether YARD gives the run from `first` to `last` to no statement: it
/// refuses the run, or `on_comment` leaves its one row empty, which
/// `insert_comments` passes over.
pub(crate) fn source_documents_nothing<B: WorkBudget>(
    first: &Node<'_>,
    last: &Node<'_>,
    code: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    Ok(source_detached_with_budget(last, code, budget)?
        || (first.as_tree_sitter() == last.as_tree_sitter() && yard_empty_row(last, code, budget)?))
}

/// Whether `on_comment` reads `comment`'s row as empty: it strips one `#`
/// run and then at most one blank (`^(#+)\s{0,1}`), and `chomp` the line
/// end, so `#`, `#####` and `# ` leave nothing and `#  x` leaves ` x`.
fn yard_empty_row<B: WorkBudget>(
    comment: &Node<'_>,
    code: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    let bytes = node_bytes(comment, code);
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    let hashes = scan::position(bytes, |byte| byte != b'#', budget)?.unwrap_or(bytes.len());
    Ok(hashes > 0
        && matches!(
            &bytes[hashes..],
            [] | [b' ' | b'\t' | b'\r' | b'\n' | 0x0B | 0x0C]
        ))
}

/// The comment ending the block YARD's lookup finds for `statement` on the
/// two rows above it. `insert_comments` passes over a block `on_comment`
/// left empty or never stored, a magic comment, and asks the row above it.
/// Code on the row above asked first and took whatever block it found,
/// except one `add_comment` refused, which stays to be found.
fn yard_lookup<'a, B: WorkBudget>(
    statement: &Node<'a>,
    ancestors: Ancestors<'a, '_>,
    code: &[u8],
    budget: &B,
) -> Result<Option<Node<'a>>, B::Error> {
    let row = statement.start_row();
    let mut before = ancestors
        .siblings_before_with_budget(statement, budget)?
        .peekable();
    while let Some(above) = before.next() {
        budget.step()?;
        if !yard_reaches(above.end_row(), row) {
            return Ok(None);
        }
        if !RubyCode::is_comment(&above) {
            return refused_past_code(before.next(), row, code, budget);
        }
        let bytes = node_bytes(&above, code);
        let unstored = ruby_magic_comment_with_budget(bytes, budget)?;
        // A block of two rows is never empty: `on_comment` joins them with a
        // line end.
        let alone = before.peek().is_none_or(|prev| !yard_appends(prev, &above));
        let passed_over = unstored || (alone && yard_empty_row(&above, code, budget)?);
        if !passed_over {
            return Ok(Some(above));
        }
    }
    Ok(None)
}

/// The statement that takes `comment`, a lone comment trailing code on its
/// row, with the statement's own chain. YARD's `insert_comments` asks each
/// statement for a block ending on the row above it, then two rows above,
/// and only then on its own row, so the statement that starts on the
/// comment's row takes it unless it has a block above. A comment it leaves
/// may go to a later node, which YARD picks by its own tree; the source view
/// does not guess that node.
pub(crate) fn source_trailing_with_budget<'a, 'c, B: WorkBudget>(
    comment: &Node<'a>,
    ancestors: Ancestors<'a, 'c>,
    code: &[u8],
    budget: &B,
) -> Result<Option<(Node<'a>, Ancestors<'a, 'c>)>, B::Error> {
    let Some((statement, chain)) = trailing_holder(comment, ancestors, budget)? else {
        return Ok(None);
    };
    Ok((!yard_block_above(&statement, chain, code, budget)?).then_some((statement, chain)))
}

/// Whether a YARD block that ends on `end_row` reaches a statement that starts
/// on `start_row`: `insert_comments` asks for a block ending on the row above
/// the statement, then on the row above that.
pub(crate) fn yard_reaches(end_row: usize, start_row: usize) -> bool {
    (1..=2).contains(&start_row.saturating_sub(end_row))
}

/// The code a lone comment trails on its row, with its own chain. YARD walks
/// statements in pre-order, so the first one asked is the outermost that
/// starts on the row: an ancestor whose header holds the comment
/// (`def m # c`, `class C < B # c`), else the named sibling before the
/// comment, when that is no comment and starts on the row.
fn trailing_holder<'a, 'c, B: WorkBudget>(
    comment: &Node<'a>,
    ancestors: Ancestors<'a, 'c>,
    budget: &B,
) -> Result<Option<(Node<'a>, Ancestors<'a, 'c>)>, B::Error> {
    let row = comment.start_row();
    let mut header = None;
    for (ancestor, chain) in ancestors.iter(comment) {
        budget.step()?;
        if ancestor.start_row() != row {
            break;
        }
        if !lists_statements(&ancestor) {
            header = Some((ancestor, chain));
        }
    }
    if header.is_some() {
        return Ok(header);
    }
    Ok(statement_before(comment, ancestors, budget)?
        .filter(|holder| !RubyCode::is_comment(holder) && holder.start_row() == row)
        .map(|holder| (holder, ancestors)))
}

/// Whether `node` only lists statements, so YARD asks its children, never it.
fn lists_statements(node: &Node<'_>) -> bool {
    // role-bypass: allow(Container) — which nodes YARD reads as a statement
    // list, not whether one opens a space: a class opens one and is a statement
    matches!(
        node.kind_id().into(),
        Ruby::Program
            | Ruby::BodyStatement
            | Ruby::BodyStatement2
            | Ruby::BlockBody
            | Ruby::Then
            | Ruby::Else
            | Ruby::Do
            | Ruby::Ensure
            | Ruby::BeginBlock
            | Ruby::EndBlock
            | Ruby::ParenthesizedStatements
    )
}

/// The named sibling before `node`, past the `;` tokens that separate
/// statements on one row.
fn statement_before<'a, B: WorkBudget>(
    node: &Node<'a>,
    ancestors: Ancestors<'a, '_>,
    budget: &B,
) -> Result<Option<Node<'a>>, B::Error> {
    for sibling in ancestors.siblings_before_with_budget(node, budget)? {
        budget.step()?;
        if sibling.is_named() {
            return Ok(Some(sibling));
        }
    }
    Ok(None)
}

// Counts the statements `yard_block_above` reaches: a chain of trailing
// comments decides its answer once, which no published fact shows.
crate::observation::counter!(yard_block_steps);

/// Whether YARD finds a block for `statement` on the two rows above it. A
/// comment that trails an earlier statement on its own row is there only
/// when that statement found a block above itself and left the comment, so
/// a chain of such statements has one answer. The walk records it for every
/// statement it passes, which makes a chain cost one walk in all.
fn yard_block_above<'a, B: WorkBudget>(
    statement: &Node<'a>,
    ancestors: Ancestors<'a, '_>,
    code: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    // bca: suppress(cognitive, halstead) -- one backward walk decides a whole trailing-comment chain and records it.
    let memo = ancestors.node_memo(MemoQuestion::YardLeading);
    let mut passed = Vec::new();
    let mut statement = *statement;
    let mut ancestors = ancestors;
    let found = loop {
        budget.step()?;
        yard_block_steps::record();
        if let Some(known) = memo.and_then(|memo| memo.get(&statement)) {
            break known;
        }
        passed.push(statement);
        let Some(above) = yard_lookup(&statement, ancestors, code, budget)? else {
            break false;
        };
        // A refused block stays where YARD found it, and blocks again.
        if source_detached_with_budget(&above, code, budget)? {
            break true;
        }
        // A holder that starts on the comment's row ends there too.
        match trailing_holder(&above, ancestors, budget)? {
            Some((holder, chain)) => (statement, ancestors) = (holder, chain),
            None => break true,
        }
    };
    // Each passed statement was charged a step when the walk reached it.
    if let Some(memo) = memo {
        for statement in &passed {
            memo.set(statement, found);
        }
    }
    Ok(found)
}

impl Checker for RubyCode {
    const SOURCE_POSITIONAL: PositionalDocs = PositionalDocs::Adjacent;

    fn is_source_doc_target<'a>(
        node: &Node<'a>,
        code: &[u8],
        ancestors: Ancestors<'a, '_>,
    ) -> bool {
        infallible(source_target_with_budget(node, code, ancestors, &NoBudget))
    }

    fn source_doc_run_opener<'a>(
        run: &RunContext<'_, 'a>,
        ancestors: Ancestors<'a, '_>,
    ) -> Result<Option<OpenerReason>, UnresolvedReason> {
        Ok(infallible(source_opener_with_budget(
            run, ancestors, &NoBudget,
        )))
    }
    // The `Comment` row of `roles/ruby.rs` (#1699); no `DocComment`.
    impl_comment_from_rows!(ruby);

    // The `DocTarget` row of `roles/ruby.rs` is the candidate; two
    // pieces of context over the *original* node stay here. The grammar
    // parks a comment that precedes the first statement of an `if`,
    // `elsif` or `unless` body ahead of the `then` wrapper, and one
    // before a body's first statement outside the `body_statement`
    // wrapper, so a wrapper stands for that statement — and the row is
    // asked of the core with the core's own chain, so a gate reading it
    // answers for the right node. YARD reads a run only in a namespace
    // or `def` body, which the scope fold decides over the original
    // node's chain, where the comment sits. The candidate test goes
    // first, so the scope fold runs only for one.
    fn is_doc_target<'a>(node: &Node<'a>, code: &[u8], ancestors: Ancestors<'a, '_>) -> bool {
        ruby_doc_target(node, code, ancestors, RubyView::Legacy)
    }

    fn doc_target_start_row(node: &Node) -> usize {
        ruby_then_first_statement(node).unwrap_or(*node).start_row()
    }

    // The `DocRunDirective` and `DocRunOpener` rows of `roles/ruby.rs`
    // (#1699): a magic comment by its bytes; a directive block where
    // YARD reads, the scope fold over the opener's own chain.
    impl_doc_run_directive_from_row!(ruby);

    fn is_doc_run_opener<'a>(
        first: &Node<'a>,
        _next: Option<&Node<'a>>,
        code: &[u8],
        ancestors: Ancestors<'a, '_>,
    ) -> bool {
        crate::roles::ruby::doc_run_opener::owns(first, code, ancestors)
    }

    // The space tree is declared in `roles/ruby.rs` (#1696): the
    // `FuncOpener` and `Container` rows are what the walk promotes and
    // `opens_space` labels. The block rows read the chain — a `block` is
    // a space only outside a stabby lambda (#465, #1257) — so this
    // byte-less spelling stays the kind table, which over-approximates
    // on a lambda's own body block exactly as it did before the rows:
    // it forwards with a *known-empty* chain, the node read as if it
    // were the root, so the parent gate sees no lambda. Not
    // `Ancestors::unknown()`, which climbs through `Node::parent` and
    // would answer the gated result here — a change in this spelling's
    // answer no output could see. The walk calls the `_with_code` one.
    // The `opener_gated` form: no `!CHAIN_GATED` assertion on the opener
    // row, unlike most languages' forward (#1793), since the row *is*
    // chain-gated by design and
    // `ruby_byte_less_spellings_stay_the_kind_table`
    // (`roles/space_tree_tests.rs`) pins the disagreement by value; the
    // `Container` row is pinned at build time (#1863).
    impl_byte_less_func_space!(ruby, opener_gated);

    fn is_func_space_with_code<'a>(
        node: &Node<'a>,
        code: &[u8],
        ancestors: Ancestors<'a, '_>,
    ) -> bool {
        crate::roles::ruby::opens_space(node, code, ancestors) != SpaceKind::Unknown
    }

    fn is_func_with_code<'a>(node: &Node<'a>, code: &[u8], ancestors: Ancestors<'a, '_>) -> bool {
        crate::roles::ruby::func_opener::is_callable(node, code, ancestors)
    }

    // Ruby is the one non-JS grammar whose closure test is not
    // answerable from the node's own kind: the `Closure` row gates a
    // `block` / `do_block` on not being a stabby lambda's own body.
    fn is_closure<'a>(node: &Node<'a>, ancestors: Ancestors<'a, '_>) -> bool {
        crate::roles::ruby::closure::owns(node, &[], ancestors)
    }

    // `Call` and `StringLit` are the rows of `roles/ruby.rs` (#1698);
    // the byte-less spellings are their kind tables, gates aside.
    impl_row_predicates!(ruby, call, is_call, is_call_with_code);
    impl_row_predicates!(ruby, string_lit, is_string, is_string_with_code);

    fn is_non_arg(node: &Node) -> bool {
        // `PIPE` is included because block parameter lists are delimited
        // by `|` rather than parentheses (e.g. `[1,2,3].each { |x| … }`).
        matches!(
            node.kind_id().into(),
            Ruby::LPAREN
                | Ruby::LPAREN2
                | Ruby::RPAREN
                | Ruby::RPAREN2
                | Ruby::COMMA
                | Ruby::SEMI
                | Ruby::PIPE
        )
    }

    // The `ElseIf` row of `roles/ruby.rs`: the dedicated `elsif` clause
    // itself is the else-if (#1697).
    impl_else_if_from_row!(ruby);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::for_each_node_with_chain;

    /// The chain the core is asked with is the core's own: its last
    /// entry is the core's real parent, through a `then` wrapper, a
    /// modifier's `body`, a `body_statement` and a `block_body` alike —
    /// and `of_children` plus `descend` have no off-by-one that would
    /// hand the core its *children's* chain. The depth agrees as well:
    /// it feeds the fold-cache slots the YARD scope fold reads, so a
    /// length off by one across the seam of a derived chain would store
    /// them one depth out (#1805). An unwrapped statement borrows the
    /// chain it was asked with; only a wrapper hit derives one.
    #[cfg(feature = "ruby")]
    #[test]
    fn core_is_asked_with_its_own_chain() {
        let source = b"class C\n# doc\nX = 1 unless defined?(X)\nif c then\ndef m; end if d\nend\nfoo { |a|\n# doc\nb = 1\n}\nend\n";
        let mut wrapped = Vec::new();
        let mut unwrapped = 0;
        for_each_node_with_chain::<RubyCode>(source, |node, chain| {
            let ancestors = Ancestors::known(chain);
            let (statement, then_chain) = match ruby_then_first_statement(node) {
                Some(first) => (first, Some(ancestors.of_children(node))),
                None => (*node, None),
            };
            let statement_chain = then_chain.as_ref().map_or(ancestors, ChildAncestors::get);
            let Some((core, core_chain)) = infallible(ruby_documented_core(
                &statement,
                statement_chain,
                &NoBudget,
                |_| {},
            )) else {
                return;
            };
            let asked = core_chain
                .as_ref()
                .map_or(statement_chain, ChildAncestors::get);
            assert_eq!(
                asked.parent(&core).map(|p| p.id()),
                core.parent().map(|p| p.id()),
                "{}: {} asked with a chain not its own",
                node.kind(),
                core.kind()
            );
            assert_eq!(
                asked.depth(),
                Some(std::iter::successors(core.parent(), Node::parent).count()),
                "{}: {} asked at the wrong depth",
                node.kind(),
                core.kind()
            );
            if core.id() == node.id() {
                assert!(
                    core_chain.is_none(),
                    "{}: derived a chain for an unwrapped core",
                    node.kind()
                );
                unwrapped += 1;
            } else {
                wrapped.push((node.kind(), core.kind()));
            }
        });
        assert_eq!(
            wrapped,
            [
                ("body_statement", "assignment"),
                ("unless_modifier", "assignment"),
                ("then", "method"),
                ("if_modifier", "method"),
                ("block_body", "assignment"),
            ]
        );
        assert!(unwrapped > 20, "{unwrapped}");
        // Every wrapper shape is in the fixture: `then` → modifier →
        // method is two hops, so the chain grew twice from one derivation.
    }
}
