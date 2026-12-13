use super::super::{SourceContext, SourceError};
use crate::cancel::ParseCancel;
use crate::parser::ParseCompletion;
use crate::{AnyParser, LANG, Node, ParserTrait, RustParser};

#[cfg(feature = "rust")]
#[test]
fn actual_abort_survives_scope_exit_and_next_parse_completes() {
    let source = "fn f() { let x = 1; }\n".repeat(200).into_bytes();
    let cancel = ParseCancel::new();
    cancel.cancel();
    let parsed = cancel.run(|| AnyParser::parse(LANG::Rust, source, None, None).unwrap());
    assert!(!crate::cancel::requested());
    assert_eq!(parsed.parse_completion(), ParseCompletion::Cancelled);
    assert_eq!(parsed.root_node().start_byte(), 0);
    assert_eq!(parsed.root_node().end_byte(), 0);
    assert_eq!(parsed.root_node().child_count(), 0);

    let next = AnyParser::parse(LANG::Rust, b"fn g() {}".to_vec(), None, None).unwrap();
    assert_eq!(next.parse_completion(), ParseCompletion::Complete);
    assert_eq!(next.root_node().end_byte(), 9);
    assert_eq!(
        next.root_node().children().next().unwrap().kind(),
        "function_item"
    );
}

#[cfg(feature = "rust")]
#[test]
fn empty_and_error_parses_are_complete_and_later_flags_do_not_change_them() {
    let empty = RustParser::new(vec![], std::path::Path::new(""), None);
    let malformed = RustParser::new(b"fn {".to_vec(), std::path::Path::new(""), None);
    assert_eq!(empty.parse_completion(), ParseCompletion::Complete);
    assert_eq!(empty.root().end_byte(), 0);
    assert!(malformed.root().has_error());
    assert_eq!(malformed.parse_completion(), ParseCompletion::Complete);
    let cancel = ParseCancel::new();
    cancel.cancel();
    cancel.run(|| assert_eq!(empty.parse_completion(), ParseCompletion::Complete));
    // This input completes before the runtime's first progress callback.
    let under_flag = cancel.run(|| RustParser::new(vec![], std::path::Path::new(""), None));
    assert_eq!(under_flag.parse_completion(), ParseCompletion::Complete);
}

#[cfg(feature = "rust")]
#[test]
fn adopted_restricted_parse_retains_caller_provenance() {
    let source = b"///x\n\nfn f() {}";
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&LANG::Rust.tree_sitter_language().unwrap())
        .unwrap();
    parser
        .set_included_ranges(&[
            tree_sitter::Range {
                start_byte: 0,
                end_byte: 4,
                start_point: tree_sitter::Point::new(0, 0),
                end_point: tree_sitter::Point::new(0, 4),
            },
            tree_sitter::Range {
                start_byte: 6,
                end_byte: 15,
                start_point: tree_sitter::Point::new(2, 0),
                end_point: tree_sitter::Point::new(2, 9),
            },
        ])
        .unwrap();
    let tree = parser.parse(source, None).unwrap();
    let adopted = AnyParser::from_tree(LANG::Rust, tree, source.to_vec()).unwrap();
    assert_eq!(adopted.parse_completion(), ParseCompletion::Adopted);
    assert_eq!(adopted.ts_tree().included_ranges().len(), 2);
    assert_eq!(adopted.root_node().end_byte(), 15);
    let empty = parser.parse(b"", None).unwrap();
    let empty = RustParser::from_tree(empty, vec![]);
    assert_eq!(empty.parse_completion(), ParseCompletion::Adopted);
}

#[cfg(feature = "rust")]
#[test]
fn canonical_evidence_rejects_clones_shifted_roots_and_edited_values() {
    let parser = AnyParser::parse(LANG::Rust, b"fn f() {}".to_vec(), None, None).unwrap();
    let second = AnyParser::parse(LANG::Rust, b"fn f() {}".to_vec(), None, None).unwrap();
    let context = SourceContext::new(parser.ts_tree(), parser.code());
    let root = parser.ts_tree().root_node();
    let canonical = context.node(root).unwrap();
    assert_eq!(canonical.validate(Node::from_tree_sitter(root)), Ok(()));
    let child = root.named_child(0).unwrap();
    assert_eq!(child.range(), root.range());
    assert_eq!(child.into_raw().context, root.into_raw().context);
    assert_ne!(child.id(), root.id());
    assert_ne!(child.kind_id(), root.kind_id());
    assert_eq!(
        canonical.validate(Node::from_tree_sitter(child)),
        Err(SourceError::NoncanonicalNode)
    );
    assert_eq!(
        canonical.validate(second.root_node()),
        Err(SourceError::ForeignTree)
    );
    let cloned = parser.ts_tree().clone();
    assert_eq!(
        canonical.validate(Node::from_tree_sitter(cloned.root_node())),
        Err(SourceError::ForeignTree)
    );
    assert!(matches!(
        context.node(cloned.root_node()),
        Err(SourceError::ForeignTree)
    ));
    let shifted = parser
        .ts_tree()
        .root_node_with_offset(5, tree_sitter::Point::new(1, 2));
    assert_eq!(
        canonical.validate(Node::from_tree_sitter(shifted)),
        Err(SourceError::NoncanonicalNode)
    );
    let mut edited = root;
    edited.edit(&tree_sitter::InputEdit {
        start_byte: 0,
        old_end_byte: 0,
        new_end_byte: 1,
        start_position: tree_sitter::Point::new(0, 0),
        old_end_position: tree_sitter::Point::new(0, 0),
        new_end_position: tree_sitter::Point::new(0, 1),
    });
    assert_eq!(
        canonical.validate(Node::from_tree_sitter(edited)),
        Err(SourceError::NoncanonicalNode)
    );
}

// Equality is `validate` between two evidence values, so each rejection above is an
// inequality here, and the relation is reflexive and symmetric over all of them.
#[cfg(feature = "rust")]
#[test]
fn evidence_equality_is_validation_between_two_evidence_values() {
    let parser = AnyParser::parse(LANG::Rust, b"fn f() {}".to_vec(), None, None).unwrap();
    let second = AnyParser::parse(LANG::Rust, b"fn f() {}".to_vec(), None, None).unwrap();
    let cloned = parser.ts_tree().clone();
    let context = SourceContext::new(parser.ts_tree(), parser.code());
    let second_context = SourceContext::new(second.ts_tree(), second.code());
    let cloned_context = SourceContext::new(&cloned, parser.code());
    let root = parser.ts_tree().root_node();
    // expected: the source file and its one item share bytes 0..9 and the position
    // context, and differ in id and kind.
    let child = root.named_child(0).unwrap();
    assert_eq!(child.byte_range(), root.byte_range());
    assert_eq!(child.into_raw().context, root.into_raw().context);
    let mut edited = root;
    edited.edit(&tree_sitter::InputEdit {
        start_byte: 0,
        old_end_byte: 0,
        new_end_byte: 1,
        start_position: tree_sitter::Point::new(0, 0),
        old_end_position: tree_sitter::Point::new(0, 0),
        new_end_position: tree_sitter::Point::new(0, 1),
    });
    let values = [
        context.node(root).unwrap(),
        context.node(child).unwrap(),
        second_context.node(second.ts_tree().root_node()).unwrap(),
        cloned_context.node(cloned.root_node()).unwrap(),
        context
            .node(
                parser
                    .ts_tree()
                    .root_node_with_offset(5, tree_sitter::Point::new(1, 2)),
            )
            .unwrap(),
        context.node(edited).unwrap(),
        // The root's kind and bytes, one row and two columns on: only the point differs.
        context
            .node(
                parser
                    .ts_tree()
                    .root_node_with_offset(0, tree_sitter::Point::new(1, 2)),
            )
            .unwrap(),
    ];
    assert_eq!(values[6].node().byte_range(), root.byte_range());
    assert_eq!(values[6].node().kind(), root.kind());
    // A clone's root is a new node, but below it the clone shares the original's
    // nodes: the item has the same id, kind, range and context, in another tree.
    let cloned_child = cloned_context
        .node(cloned.root_node().named_child(0).unwrap())
        .unwrap();
    assert_eq!(cloned_child.node().id(), child.id());
    assert_eq!(cloned_child.node().byte_range(), child.byte_range());
    let values: Vec<_> = values.into_iter().chain([cloned_child]).collect();
    let again = context.node(parser.ts_tree().root_node()).unwrap();
    assert_eq!(values[0], again);
    assert_eq!(again, values[0]);
    for (at, left) in values.iter().enumerate() {
        for (other, right) in values.iter().enumerate() {
            assert_eq!(left == right, at == other, "{at} == {other}");
            assert_eq!(left.validate(right.node()).is_ok(), at == other);
        }
    }
}

#[test]
fn retained_parser_and_facts_are_send_sync() {
    fn require<T: Send + Sync>() {}
    require::<AnyParser>();
    require::<super::super::Facts<'static>>();
    require::<super::super::FactRef<'static, super::super::Document<'static>>>();
    require::<SourceContext<'static>>();
}
