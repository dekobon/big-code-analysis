use super::*;

#[cfg(feature = "ruby")]
#[test]
fn file_and_virtual_owners_retain_distinct_source_evidence() {
    let source = b"# @!method ghost\n#   audit\n";
    let parser = AnyParser::parse(LANG::Ruby, source.to_vec(), None, None).unwrap();
    let context = SourceContext::new(parser.ts_tree(), source);
    let facts = Facts {
        owners: vec![
            Owner::File(context.node(parser.ts_tree().root_node()).unwrap()),
            Owner::Virtual(VirtualOwner {
                name: context.pieces(11..16).unwrap(),
                declaration: context.pieces(2..16).unwrap(),
            }),
        ],
        ..Facts::empty()
    };
    let owners: Vec<_> = facts.owners().collect();
    assert_eq!(owners.len(), 2);
    let Owner::File(file) = owners[0].get() else {
        panic!("file owner");
    };
    assert_eq!(file.node().byte_range(), 0..27);
    let Owner::Virtual(virtual_owner) = owners[1].get() else {
        panic!("virtual owner");
    };
    assert_eq!(virtual_owner.name.pieces()[0].range(), 11..16);
    assert_eq!(virtual_owner.name.pieces()[0].bytes(), b"ghost");
    assert_eq!(
        virtual_owner.declaration.pieces()[0].bytes(),
        b"@!method ghost"
    );
}

#[cfg(feature = "php")]
#[test]
fn rejected_target_and_ordinary_doc_kind_remain_raw_evidence() {
    use crate::{Ancestors, Checker, PhpCode, roles::php};
    let source = b"<?php\n/**/\nunknown();";
    let parser = AnyParser::parse(LANG::Php, source.to_vec(), None, None).unwrap();
    let context = SourceContext::new(parser.ts_tree(), source);
    let comment = parser
        .root_node()
        .children()
        .find(|node| PhpCode::is_comment(node))
        .unwrap();
    let statement = parser
        .root_node()
        .children()
        .find(|node| php::doc_target::lists_kind(node.kind_id()))
        .unwrap();
    assert!(php::doc_comment::lists_kind(comment.kind_id()));
    assert!(!PhpCode::is_doc_comment(&comment, source));
    assert!(!PhpCode::is_doc_target(
        &statement,
        source,
        Ancestors::unknown()
    ));
    let fragment = Fragment {
        source: context.pieces(6..10).unwrap(),
        node: Some(context.node(comment.as_tree_sitter()).unwrap()),
        form: FragmentForm::Comment,
    };
    assert_eq!(fragment.source().pieces()[0].bytes(), b"/**/");
    assert_eq!(
        context
            .node(statement.as_tree_sitter())
            .unwrap()
            .node()
            .byte_range(),
        11..21
    );
    // expected: the collector reads `/**/` as no documentation and the call
    // as no owner: no document, no association, no retained evidence, and
    // the statement is not a supported owner.
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default().with_unbound_evidence(true),
        )
        .unwrap();
    assert_eq!(index.documents().len(), 0);
    assert_eq!(index.associations().len(), 0);
    assert_eq!(index.evidence().len(), 0);
    assert!(matches!(
        index.node_associations(statement.as_tree_sitter()),
        Err(OwnerError::UnsupportedOwner)
    ));
}

#[cfg(feature = "tcl")]
#[test]
fn source_callable_owner_does_not_require_metric_space_promotion() {
    use crate::{Ancestors, Checker, TclCode};
    let source = b"oo::class create C {\nmethod f {} {\n# audit\nreturn\n}\n}";
    let parser = AnyParser::parse(LANG::Tcl, source.to_vec(), None, None).unwrap();
    let context = SourceContext::new(parser.ts_tree(), source);
    let method = parser
        .root_node()
        .preorder()
        .find(|node| node.start_byte() == 21 && TclCode::is_call(node))
        .unwrap();
    assert!(!TclCode::is_func_space_with_code(
        &method,
        source,
        Ancestors::unknown()
    ));
    let owner = Owner::Node(context.node(method.as_tree_sitter()).unwrap());
    let Owner::Node(node) = owner else {
        panic!("explicit method owner");
    };
    assert_eq!(node.node().byte_range(), 21..51);
    assert_eq!(
        context.pieces(21..51).unwrap().pieces()[0].bytes(),
        b"method f {} {\n# audit\nreturn\n}"
    );
    // expected: the collector does not read TclOO method bodies yet. It
    // keeps no document and records the body as a pending occurrence,
    // rather than promoting the method to an owner or documenting the file.
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    assert_eq!(index.documents().len(), 0);
    assert_eq!(index.associations().len(), 0);
    assert!(index.assessments().any(|assessment| {
        assessment.get().axis == AssessmentAxis::Occurrence
            && index.assessed_document(assessment).unwrap().is_none()
    }));
}

/// The collected module docstring and the concatenation after it.
/// expected: in `"a\x40b"` (0..8) the escape `\x40` (2..6) is one decoded
/// token for the one output byte `@`, between the copied `a` (1..2) and
/// `b` (6..7); in `("@au" # ordinary\n "dit")` the two literal interiors,
/// 11..14 and 29..32, map to adjacent output with the comment between
/// them in no origin.
#[cfg(feature = "python")]
#[test]
fn mapping_coordinates_preserve_complete_tokens_and_disjoint_origins() {
    let source = b"\"a\\x40b\"\n(\"@au\" # ordinary\n \"dit\")\n";
    let parser = AnyParser::parse(LANG::Python, source.to_vec(), None, None).unwrap();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let documents: Vec<_> = index.documents().collect();
    assert_eq!(documents.len(), 2);
    let origins = |document| {
        let text = index.complete_text(document).unwrap().unwrap();
        let text_len = text.text().len();
        let portions: Vec<_> = text
            .origins(0..text_len)
            .unwrap()
            .map(|portion| {
                let pieces = match portion.origin {
                    OriginView::Copied(piece) => ("copied", vec![piece]),
                    OriginView::Decoded(pieces) => ("decoded", pieces.to_vec()),
                    other => panic!("unexpected origin {other:?}"),
                };
                (
                    portion.output.range(),
                    pieces.0,
                    pieces
                        .1
                        .iter()
                        .map(|piece| (piece.range(), piece.bytes()))
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        (text.text().to_owned(), portions)
    };
    assert_eq!(documents[0].get().role(), DocumentRole::Primary);
    assert_eq!(
        origins(documents[0]),
        (
            "a@b".to_owned(),
            vec![
                (0..1, "copied", vec![(1..2, b"a".as_slice())]),
                (1..2, "decoded", vec![(2..6, b"\\x40".as_slice())]),
                (2..3, "copied", vec![(6..7, b"b".as_slice())]),
            ]
        )
    );
    assert_eq!(
        documents[1].get().composition(),
        Composition::LiteralConcatenation
    );
    assert_eq!(
        origins(documents[1]),
        (
            "@audit".to_owned(),
            vec![
                (0..3, "copied", vec![(11..14, b"@au".as_slice())]),
                (3..6, "copied", vec![(29..32, b"dit".as_slice())]),
            ]
        )
    );
}

#[cfg(feature = "rust")]
#[test]
fn independent_stores_have_distinct_handles_and_explicit_role_order() {
    let source = b"///a\nfn f() {}";
    let parser = AnyParser::parse(LANG::Rust, source.to_vec(), None, None).unwrap();
    let context = SourceContext::new(parser.ts_tree(), source);
    let roles = [
        DocumentRole::Primary,
        DocumentRole::Additional,
        DocumentRole::AttributeBinding,
        DocumentRole::Sphinx,
        DocumentRole::LeadingComment,
        DocumentRole::BodyComment,
        DocumentRole::FilePackage,
        DocumentRole::Virtual,
        DocumentRole::Inferred,
    ];
    let build = || {
        let mut facts = Facts::empty();
        facts.fragments.push(Fragment {
            source: context.pieces(0..4).unwrap(),
            node: None,
            form: FragmentForm::Comment,
        });
        for role in roles {
            facts.documents.push(Document {
                fragments: vec![FragmentId(0)],
                composition: Composition::Single,
                role,
                content: Content::MetadataOnly,
            });
        }
        facts
    };
    let first = build();
    let second = build();
    assert_ne!(
        first.fragments().next().unwrap(),
        second.fragments().next().unwrap()
    );
    assert_ne!(
        first.documents().next().unwrap(),
        second.documents().next().unwrap()
    );
    let keys: Vec<_> = first
        .documents()
        .map(|doc| first.document_order(doc).unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            DocumentOrder::new(0, 4, 0, 0),
            DocumentOrder::new(0, 4, 1, 1),
            DocumentOrder::new(0, 4, 2, 2),
            DocumentOrder::new(0, 4, 3, 3),
            DocumentOrder::new(0, 4, 4, 4),
            DocumentOrder::new(0, 4, 5, 5),
            DocumentOrder::new(0, 4, 6, 6),
            DocumentOrder::new(0, 4, 7, 7),
            DocumentOrder::new(0, 4, 8, 8),
        ]
    );
}
