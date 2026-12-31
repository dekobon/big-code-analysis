//! The budgeted `DocTarget` twins the source documentation view asks
//! (`roles::<lang>::*_with_budget`) against the row they spell out: on
//! every node of each language's row fixture, with the real chain, the
//! twin answers what `doc_target::owns` answers. A twin that copies the
//! row's gates by hand drifts silently when an owner or a gate is added
//! to the row; this is where that shows.

use super::*;
use crate::work::budget::{NoBudget, infallible};

/// Walks `$source` with `$code`'s grammar and asserts, on every node,
/// that `|$node, $bytes, $chain| $twin` answers what `$roles`'s
/// `DocTarget` row owns. A macro so that `$twin` is generic over the
/// walk's lifetimes, as the row's `owns` is.
#[cfg(any(
    feature = "go",
    feature = "javascript",
    feature = "lua",
    feature = "mozjs",
    feature = "php",
    feature = "typescript",
))]
macro_rules! twin_is_the_row {
    ($code:ty, $roles:path, $source:expr, |$node:ident, $bytes:ident, $chain:ident| $twin:expr) => {{
        use $roles as roles;
        let source: &[u8] = $source;
        let (mut targets, mut nodes) = (0_usize, 0_usize);
        for_each_node_with_chain::<$code>(source, |$node, chain| {
            let ($bytes, $chain) = (source, Ancestors::known(chain));
            let owned = roles::doc_target::owns($node, $bytes, $chain);
            assert_eq!(
                infallible($twin),
                owned,
                "{} at {:?}",
                $node.kind(),
                $node.start_byte()..$node.end_byte()
            );
            nodes += 1;
            targets += usize::from(owned);
        });
        // The fixtures hold targets and gated-out owners both, so a twin
        // that answered one constant would fail above; this pins that the
        // walk reached them.
        assert!(targets > 0 && targets < nodes, "{targets} of {nodes}");
    }};
}

#[cfg(feature = "lua")]
#[test]
fn lua_budgeted_target_is_the_row() {
    twin_is_the_row!(
        crate::LuaCode,
        crate::roles::lua,
        super::lua::SOURCE,
        |node, _code, _chain| roles::target_with_budget(node, &NoBudget)
    );
}

#[cfg(feature = "go")]
#[test]
fn go_target_charges_only_gated_ancestors() {
    use crate::roles::go::doc_target_with_budget;
    use crate::work::SourceError;
    use crate::work::budget::WorkBudget;

    struct Cancel;
    impl WorkBudget for Cancel {
        type Error = SourceError;

        fn step(&self) -> Result<(), SourceError> {
            Err(SourceError::Cancelled)
        }

        fn checkpoint(&self) -> Result<(), SourceError> {
            self.step()
        }

        fn bytes(&self, _: usize) -> Result<(), SourceError> {
            self.step()
        }
    }

    let source = b"package p\ntype I interface { fmt.Stringer; ~int }\n";
    let mut seen = Vec::new();
    for_each_node_with_chain::<crate::GoCode>(source, |node, chain| {
        let result = doc_target_with_budget(node, Ancestors::known(chain), &Cancel);
        match node.kind() {
            "package_clause" => assert!(matches!(result, Ok(true))),
            "type_declaration" => assert!(matches!(result, Err(SourceError::Cancelled))),
            "type_elem" if node.utf8_text(source) == Some("fmt.Stringer") => {
                assert!(matches!(result, Err(SourceError::Cancelled)));
            }
            "type_elem" => assert!(matches!(result, Ok(false))),
            _ => return,
        }
        seen.push(node.kind());
    });
    assert_eq!(
        seen,
        [
            "package_clause",
            "type_declaration",
            "type_elem",
            "type_elem"
        ]
    );
}

#[cfg(feature = "go")]
#[test]
fn go_budgeted_target_is_the_row() {
    twin_is_the_row!(
        crate::GoCode,
        crate::roles::go,
        super::go::SOURCE,
        |node, _code, chain| roles::doc_target_with_budget(node, chain, &NoBudget)
    );
}

#[cfg(feature = "php")]
#[test]
fn php_budgeted_target_is_the_row() {
    twin_is_the_row!(
        crate::PhpCode,
        crate::roles::php,
        super::php::SOURCE,
        |node, code, chain| roles::target_with_budget(node, code, chain, &NoBudget)
    );
}

#[cfg(feature = "javascript")]
#[test]
fn javascript_budgeted_target_is_the_row() {
    twin_is_the_row!(
        crate::JavascriptCode,
        crate::roles::javascript,
        JS_SOURCE,
        |node, code, chain| roles::doc_target_with_budget(node, code, chain, &NoBudget)
    );
}

#[cfg(feature = "mozjs")]
#[test]
fn mozjs_budgeted_target_is_the_row() {
    twin_is_the_row!(
        crate::MozjsCode,
        crate::roles::mozjs,
        JS_SOURCE,
        |node, code, chain| roles::doc_target_with_budget(node, code, chain, &NoBudget)
    );
}

#[cfg(feature = "typescript")]
#[test]
fn typescript_budgeted_target_is_the_row() {
    twin_is_the_row!(
        crate::TypescriptCode,
        crate::roles::typescript,
        super::typescript::SOURCE,
        |node, code, chain| roles::doc_target_with_budget(node, code, chain, &NoBudget)
    );
}

#[cfg(feature = "typescript")]
#[test]
fn tsx_budgeted_target_is_the_row() {
    let (source, _) = super::tsx::tsx_fixture();
    twin_is_the_row!(
        crate::TsxCode,
        crate::roles::tsx,
        &source,
        |node, code, chain| roles::doc_target_with_budget(node, code, chain, &NoBudget)
    );
}

/// Walks `$source` with `$code`'s grammar and asserts, on every node, that
/// `|$node, $bytes, $chain| $twin` answers what `$reference` answers: a
/// checker-level twin against the unbudgeted function it restates.
#[cfg(any(feature = "lua", feature = "ruby", feature = "rust"))]
macro_rules! twin_is_the_reference {
    (
        $code:ty,
        $source:expr,
        |$node:ident, $bytes:ident, $chain:ident| $twin:expr,
        $reference:expr
    ) => {{
        let source: &[u8] = $source;
        let (mut yes, mut nodes) = (0_usize, 0_usize);
        for_each_node_with_chain::<$code>(source, |$node, chain| {
            let ($bytes, $chain) = (source, Ancestors::known(chain));
            let expected = $reference;
            assert_eq!(
                infallible($twin),
                expected,
                "{} at {:?}",
                $node.kind(),
                $node.start_byte()..$node.end_byte()
            );
            nodes += 1;
            yes += usize::from(expected);
        });
        // Both answers occur in the fixture, so a twin that answered one
        // constant would fail above.
        assert!(yes > 0 && yes < nodes, "{yes} of {nodes}");
    }};
}

/// `checker::lua::target_with_budget` restates the source target as it was
/// before the budget split (`1129c080^`): a `block` stands for its first
/// named statement, asked of the `DocTarget` row with the block's chain.
/// The fixture's function body is such a block.
#[cfg(feature = "lua")]
#[test]
fn documentation_lua_source_target_twin_is_the_block_first_row() {
    use crate::Lua;
    twin_is_the_reference!(
        crate::LuaCode,
        super::lua::SOURCE,
        |node, code, chain| crate::checker::lua::target_with_budget(node, &NoBudget),
        if node.kind_id() == Lua::Block
            && let Some(item) = node.children().find(Node::is_named)
        {
            crate::roles::lua::doc_target::owns(&item, code, chain.of_children(node).get())
        } else {
            crate::roles::lua::doc_target::owns(node, code, chain)
        }
    );
}

/// The statement a Ruby wrapper stands for, with its own chain, as
/// `ruby_documented_core` read it before the budget split (`1129c080^`).
#[cfg(feature = "ruby")]
fn ruby_core<'a, 'c>(
    node: &Node<'a>,
    ancestors: Ancestors<'a, 'c>,
) -> Option<(Node<'a>, Option<crate::ChildAncestors<'a, 'c>>)> {
    use crate::Ruby;
    let mut node = *node;
    let mut chain: Option<crate::ChildAncestors<'a, 'c>> = None;
    loop {
        let inner = match node.kind_id().into() {
            Ruby::IfModifier | Ruby::UnlessModifier => node.child_by_field_name("body")?,
            Ruby::BodyStatement | Ruby::BodyStatement2 | Ruby::BlockBody => node.child(0)?,
            _ => return Some((node, chain)),
        };
        match &mut chain {
            Some(chain) => chain.descend(&node),
            None => chain = Some(ancestors.of_children(&node)),
        }
        node = inner;
    }
}

/// The YARD source target as `ruby_doc_target` answered it with `source`
/// set, before the budget split (`1129c080^`): a `then` stands for its first
/// statement, the core is asked of the `DocTarget` row with its own chain,
/// and the source scope fold decides where YARD reads it.
#[cfg(feature = "ruby")]
fn ruby_source_target(node: &Node<'_>, code: &[u8], ancestors: Ancestors<'_, '_>) -> bool {
    use crate::Ruby;
    use crate::lang_helpers::ruby::{RubyView, YardScope, ruby_yard_reads_with_budget};
    let first = (node.kind_id() == Ruby::Then)
        .then(|| node.children().find(Node::is_named))
        .flatten();
    let (statement, then_chain) = match first {
        Some(first) => (first, Some(ancestors.of_children(node))),
        None => (*node, None),
    };
    let statement_chain = then_chain
        .as_ref()
        .map_or(ancestors, crate::ChildAncestors::get);
    ruby_core(&statement, statement_chain).is_some_and(|(core, core_chain)| {
        let core_chain = core_chain
            .as_ref()
            .map_or(statement_chain, crate::ChildAncestors::get);
        crate::roles::ruby::doc_target::owns(&core, code, core_chain)
            && infallible(ruby_yard_reads_with_budget(
                YardScope::of(&core),
                node,
                ancestors,
                RubyView::Source,
                &NoBudget,
            ))
    })
}

/// `checker::ruby::source_target_with_budget` against the reference above,
/// over the row fixture and a source where the two views part: the LOC
/// view reads a statement in a call's block, YARD does not.
#[cfg(feature = "ruby")]
#[test]
fn documentation_ruby_source_target_twin_is_the_core_row_where_yard_reads() {
    for source in [
        super::ruby::SOURCE,
        b"included do\n  # b\n  def b; end\nend\nclass C\n  # m\n  def m; end\nend\n",
    ] {
        twin_is_the_reference!(
            crate::RubyCode,
            source,
            |node, code, chain| crate::checker::ruby::source_target_with_budget(
                node, code, chain, &NoBudget
            ),
            ruby_source_target(node, code, chain)
        );
    }
}

/// `roles::rust::doc_marker_with_budget` is the native source marker for a
/// Rust comment, and restates the gate of the `DocComment` row. The row's
/// gate now calls it, so the row cannot tell the two apart; the reference
/// is that gate as it read before the budget split (`91087f52`): a comment
/// with more than its two delimiters as children, one of them a doc marker.
/// On a comment the row must answer the same.
#[cfg(feature = "rust")]
#[test]
fn documentation_rust_doc_marker_twin_is_the_marker_child_gate() {
    use crate::{Rust, RustCode};
    let markers = [
        Rust::OuterDocCommentMarker as u16,
        Rust::OuterDocCommentMarker2 as u16,
        Rust::InnerDocCommentMarker as u16,
        Rust::InnerDocCommentMarker2 as u16,
    ];
    twin_is_the_reference!(
        RustCode,
        super::rust::SOURCE,
        |node, code, chain| crate::roles::rust::doc_marker_with_budget(node, &NoBudget),
        {
            let gate = node.child_count() > 2 && node.wraps_any(&markers);
            if RustCode::is_comment(node) {
                assert_eq!(
                    crate::roles::rust::doc_comment::owns(node, code, chain),
                    gate
                );
            }
            gate
        }
    );
}
