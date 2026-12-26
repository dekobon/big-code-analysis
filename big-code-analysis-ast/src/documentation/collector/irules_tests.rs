//! The iRules leading run and the independent owner of each occurrence.

#![allow(clippy::single_range_in_vec_init)]

#[cfg(feature = "irules")]
use crate::documentation::budget::{BYTE_INTERVAL, STEP_INTERVAL, cancel_after, charges};
#[cfg(feature = "irules")]
use crate::documentation::*;
#[cfg(feature = "irules")]
use crate::{AnyParser, LANG};
#[cfg(feature = "irules")]
use std::ops::Range;

#[cfg(feature = "irules")]
const HIDDEN: &str =
    "A proc or when command may stand after a syntax error that hides it from the grammar";

#[cfg(feature = "irules")]
#[derive(Debug, PartialEq, Eq)]
struct DocumentView {
    role: DocumentRole,
    composition: Composition,
    fragments: Vec<Range<usize>>,
    text: Option<String>,
    unavailable: Option<UnavailableReason>,
    mappings: Vec<(Range<usize>, Option<Range<usize>>)>,
}

#[cfg(feature = "irules")]
#[derive(Debug, PartialEq, Eq)]
struct AssociationView {
    document: usize,
    resolution: Resolution,
    binding: Option<(&'static str, Range<usize>)>,
    scope: (&'static str, Range<usize>),
    owners: Vec<(&'static str, Range<usize>)>,
}

#[cfg(feature = "irules")]
#[derive(Debug, PartialEq, Eq)]
struct AssessmentView {
    axis: AssessmentAxis,
    reason: &'static str,
    node: Option<(&'static str, Range<usize>)>,
    document: Option<usize>,
}

#[cfg(feature = "irules")]
#[derive(Debug, PartialEq, Eq)]
struct View {
    owners: Vec<(&'static str, Range<usize>)>,
    documents: Vec<DocumentView>,
    associations: Vec<AssociationView>,
    assessments: Vec<AssessmentView>,
    evidence: Vec<(CandidateDisposition, Range<usize>)>,
}

#[cfg(feature = "irules")]
fn full_view(source: &[u8], retain: bool) -> View {
    let parser = AnyParser::parse(LANG::Irules, source.to_vec(), None, None).unwrap();
    let options = DocumentationOptions {
        retain_unbound: retain,
        ..DocumentationOptions::default()
    };
    let context = DocumentationContext::default();
    let direct = parser.documentation(&context, &options).unwrap();
    let raw = collect(
        LANG::Irules,
        parser.ts_tree(),
        parser.code(),
        &context,
        &options,
    )
    .unwrap();
    let value = published(&direct);
    assert_eq!(published(&raw), value);
    value
}

#[cfg(feature = "irules")]
#[test]
fn irules_published_leading_document_has_exact_coordinates() {
    let source = b"# a\n# b\nproc f {} {}\n";
    let actual = full_view(source, false);
    assert_eq!(
        actual,
        View {
            owners: vec![("source_file", 0..source.len()), ("procedure", 8..20)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::CommentRun,
                fragments: vec![0..3, 4..7],
                text: Some("a\nb".to_owned()),
                unavailable: None,
                mappings: vec![(0..1, Some(2..3)), (1..2, None), (2..3, Some(6..7))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Resolved,
                binding: Some(("procedure", 8..20)),
                scope: ("source_file", 0..source.len()),
                owners: vec![("procedure", 8..20)],
            }],
            assessments: vec![],
            evidence: vec![],
        }
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_continued_comment_keeps_binding_and_pending_owner() {
    let source = b"# doc \\\nwhen HTTP_REQUEST {}\n";
    let actual = full_view(source, false);
    assert_eq!(
        actual,
        View {
            owners: vec![("source_file", 0..source.len())],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![0..7],
                text: Some("doc \\".to_owned()),
                unavailable: None,
                mappings: vec![(0..5, Some(2..7))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                binding: Some(("when_event", 8..28)),
                scope: ("source_file", 0..source.len()),
                owners: vec![],
            }],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("when_event", 8..28)),
                    document: None
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("when_event", 8..28)),
                    document: Some(0)
                },
            ],
            evidence: vec![],
        }
    );
}

#[cfg(feature = "irules")]
fn span(pieces: &SourcePieces<'_>) -> Range<usize> {
    assert!(!pieces.has_excluded_gap());
    let parts = pieces.pieces();
    parts.first().unwrap().range().start..parts.last().unwrap().range().end
}

#[cfg(feature = "irules")]
fn spelled(node: tree_sitter::Node<'_>) -> (&'static str, Range<usize>) {
    (
        crate::Node::from_tree_sitter(node).kind(),
        node.byte_range(),
    )
}

#[cfg(feature = "irules")]
fn documents(index: &DocumentationIndex<'_>) -> Vec<DocumentView> {
    let facts = index.facts();
    index
        .documents()
        .map(|doc| {
            let complete = index.complete_text(doc).unwrap();
            DocumentView {
                role: doc.get().role(),
                composition: doc.get().composition(),
                fragments: (0..doc.get().fragment_count())
                    .map(|at| {
                        let fragment = facts.document_fragment(doc, at).unwrap();
                        assert_eq!(fragment.get().form(), FragmentForm::Comment);
                        assert_eq!(fragment.get().node().unwrap().node().kind(), "comment");
                        span(fragment.get().source())
                    })
                    .collect(),
                text: complete.as_ref().map(|content| content.text().to_owned()),
                unavailable: match doc.get().content() {
                    Content::Unavailable(reason) => Some(*reason),
                    _ => None,
                },
                mappings: complete.map_or_else(Vec::new, |content| {
                    content
                        .mappings()
                        .iter()
                        .map(|run| {
                            let origin = match &run.origin {
                                Origin::Copied(piece) => Some(piece.range()),
                                Origin::Decoded(pieces) | Origin::Expanded(pieces) => {
                                    Some(span(pieces))
                                }
                                Origin::Synthetic => None,
                            };
                            (run.output.range(), origin)
                        })
                        .collect()
                }),
            }
        })
        .collect()
}

#[cfg(feature = "irules")]
fn associations(index: &DocumentationIndex<'_>) -> Vec<AssociationView> {
    let facts = index.facts();
    let position = |document| index.documents().position(|known| known == document);
    index
        .associations()
        .map(|association| {
            let edge = association.get();
            assert_eq!(edge.convention.name(), "bca-irules");
            assert_eq!(edge.publication, Publication::Unknown);
            AssociationView {
                document: position(facts.associated_document(association).unwrap()).unwrap(),
                resolution: edge.resolution,
                binding: edge
                    .binding
                    .map(|node| spelled(node.node().as_tree_sitter())),
                scope: spelled(edge.lexical_scope.node().as_tree_sitter()),
                owners: (0..edge.owner_count())
                    .map(
                        |at| match facts.associated_owner(association, at).unwrap().get() {
                            Owner::Node(node) => spelled(node.node().as_tree_sitter()),
                            other => panic!("unexpected association owner: {other:?}"),
                        },
                    )
                    .collect(),
            }
        })
        .collect()
}

#[cfg(feature = "irules")]
fn published(index: &DocumentationIndex<'_>) -> View {
    let facts = index.facts();
    let owners = facts
        .owners()
        .map(|owner| match owner.get() {
            Owner::File(node) | Owner::Node(node) => spelled(node.node().as_tree_sitter()),
            other => panic!("unexpected iRules owner: {other:?}"),
        })
        .collect();
    let documents = documents(index);
    let associations = associations(index);
    let position = |document| index.documents().position(|known| known == document);
    let mut assessments: Vec<_> = index
        .assessments()
        .map(|assessment| AssessmentView {
            axis: assessment.get().axis,
            reason: assessment.get().reason,
            node: assessment
                .get()
                .node
                .map(|node| spelled(node.node().as_tree_sitter())),
            document: index
                .assessed_document(assessment)
                .unwrap()
                .and_then(position),
        })
        .collect();
    assessments.sort_by_key(|item| {
        (
            format!("{:?}", item.axis),
            item.reason,
            item.node
                .as_ref()
                .map(|(kind, range)| (*kind, range.start, range.end)),
            item.document,
        )
    });
    let evidence = index
        .evidence()
        .map(|candidate| {
            (
                candidate.get().disposition,
                span(index.evidence_fragment(candidate).unwrap().get().source()),
            )
        })
        .collect();
    assert_eq!(index.profile(), Some(Profile::Irules));
    assert_eq!(index.capability(), Capability::Partial);
    assert_eq!(index.qualifications().len(), 0);
    View {
        owners,
        documents,
        associations,
        assessments,
        evidence,
    }
}

#[cfg(feature = "irules")]
fn view(source: &[u8], retain: bool) -> View {
    full_view(source, retain)
}

// test-lang-gates: hand-written(irules) — the expected views use this
//     module's irules-gated `View` types through `use super::*`
#[cfg(feature = "irules")]
#[path = "irules_tests/body.rs"]
mod body;
// test-lang-gates: hand-written(irules) — as for `body`
#[cfg(feature = "irules")]
#[path = "irules_tests/command.rs"]
mod command;
// test-lang-gates: hand-written(irules) — as for `body`
#[cfg(feature = "irules")]
#[path = "irules_tests/comment.rs"]
mod comment;
// test-lang-gates: hand-written(irules) — as for `body`
#[cfg(feature = "irules")]
#[path = "irules_tests/nested.rs"]
mod nested;
// test-lang-gates: hand-written(irules) — as for `body`
#[cfg(feature = "irules")]
#[path = "irules_tests/procedure.rs"]
mod procedure;

#[cfg(feature = "irules")]
fn assert_behavior_view(source: &[u8], retain: bool) -> View {
    let actual = view(source, retain);
    let expected = [
        comment::expected(source, retain),
        procedure::expected(source, retain),
        command::expected(source, retain),
        body::expected(source, retain),
        nested::expected(source, retain),
    ]
    .into_iter()
    .flatten()
    .next()
    .unwrap_or_else(|| panic!("unlisted iRules behavior fixture: {source:?}, retain={retain}"));
    assert_eq!(actual, expected);
    actual
}

#[cfg(feature = "irules")]
#[test]
fn irules_leading_handlers_have_separate_node_owners() {
    assert_behavior_view(
        b"# first\nwhen HTTP_REQUEST {}\n# second\nwhen HTTP_REQUEST priority 200 {}\n",
        false,
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_leading_proc_and_multirow_text() {
    assert_behavior_view(b"# a\n# b\nproc f {} {}\n", false);
}

#[cfg(feature = "irules")]
#[test]
fn irules_blank_separates_and_retains_candidate() {
    assert_eq!(
        assert_behavior_view(b"# audit\n\nwhen HTTP_REQUEST {}\n", false).evidence,
        [],
    );
    assert_behavior_view(b"# audit\n\nwhen HTTP_REQUEST {}\n", true);
}

#[cfg(feature = "irules")]
#[test]
fn irules_body_comment_is_pending_not_unattached() {
    assert_behavior_view(b"when HTTP_REQUEST {\n# inside\n}\n", true);
}

#[cfg(feature = "irules")]
#[test]
fn irules_continuation_and_recovery_do_not_claim_owner() {
    for source in [
        b"# doc \\\nwhen HTTP_REQUEST {}\n".as_slice(),
        b"# doc\nwhen HTTP_REQUEST {\nset x ]\n}\n".as_slice(),
    ] {
        assert_behavior_view(source, false);
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_nonroot_scope_is_pending_and_literals_do_not_attach() {
    assert_behavior_view(b"if { 1 } {\n# doc\nwhen HTTP_REQUEST {}\n}\n", false);

    for source in [
        b"set s {\n# doc\nwhen HTTP_REQUEST {}\n}\n".as_slice(),
        b"set s \"# doc\\nwhen HTTP_REQUEST {}\"\n".as_slice(),
    ] {
        assert_behavior_view(source, false);
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_two_hash_markers_keep_the_second() {
    assert_eq!(
        assert_behavior_view(b"## audit\nwhen HTTP_REQUEST {}\n", false).documents[0]
            .text
            .as_deref(),
        Some("# audit"),
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_missing_terminator_and_later_positive_are_separate() {
    assert_behavior_view(
        b"# doc\nwhen HTTP_REQUEST {} priority 5\n# next\nwhen HTTP_RESPONSE {}\n",
        true,
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_same_row_comment_and_semicolon_do_not_attach() {
    for source in [
        b"set x 1 ;# t\n# d\nwhen HTTP_REQUEST {}\n".as_slice(),
        b"# doc\n;when HTTP_REQUEST {}\n".as_slice(),
    ] {
        assert_behavior_view(source, true);
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_nested_handler_and_proc_are_pending() {
    assert_behavior_view(
        b"if { 1 } {\n# a\nwhen HTTP_REQUEST {}\n# b\nproc f {} {}\n}\n",
        false,
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_nested_dynamic_procedure_stays_at_the_grammar_boundary() {
    let view = assert_behavior_view(b"if {1} {\n# doc\nproc f$x {} {}\n}", false);
    assert_eq!(view.associations.len(), 1);
    assert_eq!(
        view.associations[0].resolution,
        Resolution::Unresolved(UnresolvedReason::GrammarBoundary)
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_extra_blank_rows_break_adjacency() {
    assert_behavior_view(b"# doc\n\n\nwhen HTTP_REQUEST {}\n", true);
}

#[cfg(feature = "irules")]
#[test]
fn irules_crlf_and_final_line_boundary_keep_raw_coordinates() {
    assert_behavior_view(b"# audit\r\nwhen HTTP_REQUEST {}\r\n", false);

    assert_behavior_view(b"# audit\nproc f {} {}", false);
}

#[cfg(feature = "irules")]
#[test]
fn irules_tcl_horizontal_blank_bytes_keep_leading_rows_and_command_gaps() {
    for source in [
        b"\x0b# doc\nwhen A\x0c{}\n".as_slice(),
        b"\x0c# doc\nwhen A\x0b{}\n".as_slice(),
        b"# doc\n\x0bwhen A\x0c{}\n".as_slice(),
        b"# doc\n\x0cwhen A\x0b{}\n".as_slice(),
    ] {
        assert_behavior_view(source, false);
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_nonadjacent_command_keeps_owner_but_no_document() {
    assert_behavior_view(b"# doc\nset x 1\nwhen HTTP_REQUEST {}\n", true);
}

#[cfg(feature = "irules")]
#[test]
fn irules_recovered_proc_and_handler_do_not_resolve() {
    assert_behavior_view(
        b"# doc\nproc f {} {\nset x ]\n}\n# next\nwhen HTTP_REQUEST {}\n",
        false,
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_profile_gate_and_empty_source() {
    let parser = AnyParser::parse(LANG::Irules, b"".to_vec(), None, None).unwrap();
    let options = DocumentationOptions::default();
    let index = parser
        .documentation(&DocumentationContext::default(), &options)
        .unwrap();
    assert_eq!(index.profile(), Some(Profile::Irules));
    assert_eq!(index.documents().len(), 0);
    assert_eq!(index.facts().owners().len(), 1);
    let incompatible = DocumentationOptions {
        profile: Some(Profile::Ruff),
        ..options
    };
    assert!(matches!(
        parser.documentation(&DocumentationContext::default(), &incompatible),
        Err(CollectionError::UnsupportedProfile {
            language: LANG::Irules,
            profile: Profile::Ruff
        })
    ));
}

#[cfg(feature = "irules")]
#[test]
fn irules_directive_retention_does_not_change_prose_or_evidence() {
    let source = b"# audit\nwhen HTTP_REQUEST {}\n# stray\n";
    let parser = AnyParser::parse(LANG::Irules, source.to_vec(), None, None).unwrap();
    let context = DocumentationContext::default();
    let options = DocumentationOptions::default().with_unbound_evidence(true);
    let normal = parser.documentation(&context, &options).unwrap();
    let directives = parser
        .documentation(&context, &options.with_directive_evidence(true))
        .unwrap();
    assert_eq!(published(&directives), published(&normal));
    assert_eq!(normal.documents().len(), 1);
    assert_eq!(normal.evidence().len(), 1);
}

#[cfg(feature = "irules")]
#[test]
fn irules_directives_retention_does_not_change_collected_view() {
    let source = b"# audit\nwhen HTTP_REQUEST {}\n# stray\n";
    let parser = AnyParser::parse(LANG::Irules, source.to_vec(), None, None).unwrap();
    let context = DocumentationContext::default();
    let options = DocumentationOptions::default().with_unbound_evidence(true);
    let without = parser.documentation(&context, &options).unwrap();
    let with = parser
        .documentation(&context, &options.with_directive_evidence(true))
        .unwrap();
    assert_eq!(published(&with), published(&without));
}

#[cfg(feature = "irules")]
#[test]
fn irules_undocumented_owner_has_a_ready_projection() {
    let source = b"when HTTP_REQUEST {}\n";
    let parser = AnyParser::parse(LANG::Irules, source.to_vec(), None, None).unwrap();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let root = parser.ts_tree().root_node();
    let declaration = root
        .children(&mut root.walk())
        .find(|child| child.kind() == "when_event")
        .unwrap();
    let query = index
        .node_associations(crate::Node::from_tree_sitter(declaration))
        .unwrap();
    assert!(!query.projection_pending());
    assert_eq!(query.associations().len(), 0);
    assert_eq!(index.facts().owners().len(), 2);
}

#[cfg(feature = "irules")]
#[test]
fn irules_nonadjacent_command_owner_query_is_not_pending() {
    let source = b"# doc\nset x 1\nwhen HTTP_REQUEST {}\n";
    assert_behavior_view(source, true);
    let parser = AnyParser::parse(LANG::Irules, source.to_vec(), None, None).unwrap();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default().with_unbound_evidence(true),
        )
        .unwrap();
    let root = parser.ts_tree().root_node();
    let declaration = root
        .children(&mut root.walk())
        .find(|child| child.kind() == "when_event")
        .unwrap();
    let query = index
        .node_associations(crate::Node::from_tree_sitter(declaration))
        .unwrap();
    assert!(!query.projection_pending());
    assert_eq!(query.associations().len(), 0);
}

#[cfg(feature = "irules")]
#[test]
fn irules_unsupported_forms_do_not_invent_documents() {
    for source in [
        b"set s {\n# doc\nwhen HTTP_REQUEST {}\n}\n".as_slice(),
        b"set s \"# doc\nwhen HTTP_REQUEST {}\"\n".as_slice(),
    ] {
        assert_behavior_view(source, true);
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_comment_run_keeps_both_fragments_and_source_order() {
    let parser = AnyParser::parse(
        LANG::Irules,
        b"# a\n# b\nwhen HTTP_REQUEST {}\n".to_vec(),
        None,
        None,
    )
    .unwrap();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let doc = index.documents().next().unwrap();
    assert_eq!(doc.get().composition(), Composition::CommentRun);
    assert_eq!(doc.get().fragment_count(), 2);
    for (at, expected) in [(0, 0..3), (1, 4..7)] {
        let fragment = index.facts().document_fragment(doc, at).unwrap();
        assert_eq!(fragment.get().source().pieces()[0].range(), expected);
        assert_eq!(fragment.get().form(), FragmentForm::Comment);
    }
    let complete = index.complete_text(doc).unwrap().unwrap();
    assert_eq!(complete.text(), "a\nb");
    assert_eq!(complete.mappings().len(), 3);
}

#[cfg(feature = "irules")]
#[test]
fn irules_body_only_comment_and_leading_plus_body_are_distinct() {
    assert_behavior_view(b"when HTTP_REQUEST {\n# body\n}\n", true);

    assert_behavior_view(b"# lead\nwhen HTTP_REQUEST {\n# body\n}\n", true);
}

#[cfg(feature = "irules")]
#[test]
fn irules_comment_following_code_is_unattached_with_retain_unbound() {
    assert_behavior_view(b"set x 1 ;# trailing\n# doc\nwhen HTTP_REQUEST {}\n", true);
}

#[cfg(feature = "irules")]
#[test]
fn irules_unselected_comment_above_nested_code_is_not_a_file_document() {
    assert_behavior_view(
        b"# file?\nnamespace eval ns {\n# proc\nproc f {} {}\n}\n",
        true,
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_comment_after_terminator_is_not_a_leading_run() {
    assert_behavior_view(b"# doc\n; when HTTP_REQUEST {}\n", true);
}

#[cfg(feature = "irules")]
#[test]
fn irules_included_gap_before_owner_blocks_leading_attachment() {
    let source = b"# audit\nset a;when HTTP_REQUEST {}\n# kept\nwhen HTTP_RESPONSE {}\n";
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&LANG::Irules.tree_sitter_language().unwrap())
        .unwrap();
    let point = |at: usize| {
        let prefix = &source[..at];
        tree_sitter::Point::new(
            prefix
                .iter()
                .fold(0, |count, &byte| count + usize::from(byte == b'\n')),
            prefix
                .iter()
                .rposition(|&byte| byte == b'\n')
                .map_or(at, |lf| at - lf - 1),
        )
    };
    let ranges = [(0, 8), (14, source.len())].map(|(start_byte, end_byte)| tree_sitter::Range {
        start_byte,
        end_byte,
        start_point: point(start_byte),
        end_point: point(end_byte),
    });
    parser.set_included_ranges(&ranges).unwrap();
    let tree = parser.parse(source, None).unwrap();
    let index = collect(
        LANG::Irules,
        &tree,
        source,
        &DocumentationContext::default(),
        &DocumentationOptions {
            retain_unbound: true,
            ..DocumentationOptions::default()
        },
    )
    .unwrap();
    assert_eq!(index.documents().len(), 1);
    let doc = index.documents().next().unwrap();
    assert_eq!(index.complete_text(doc).unwrap().unwrap().text(), "kept");
    assert_eq!(
        index.associations().next().unwrap().get().resolution,
        Resolution::Resolved
    );
    assert_eq!(index.evidence().len(), 1);
}

/// A raw parse of the included byte ranges only.
#[cfg(feature = "irules")]
fn restricted(source: &[u8], ranges: &[Range<usize>]) -> tree_sitter::Tree {
    let point = |offset: usize| {
        let mut rows = source[..offset].rsplit(|byte| *byte == b'\n');
        let column = rows.next().map_or(0, <[u8]>::len);
        tree_sitter::Point::new(rows.count(), column)
    };
    let ranges: Vec<_> = ranges
        .iter()
        .map(|range| tree_sitter::Range {
            start_byte: range.start,
            end_byte: range.end,
            start_point: point(range.start),
            end_point: point(range.end),
        })
        .collect();
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&LANG::Irules.tree_sitter_language().unwrap())
        .unwrap();
    parser.set_included_ranges(&ranges).unwrap();
    parser.parse(source, None).unwrap()
}

/// The view without the mappings of the text, which split where two included ranges meet.
#[cfg(feature = "irules")]
fn unmapped(mut view: View) -> View {
    for document in &mut view.documents {
        document.mappings.clear();
    }
    view
}

/// Two included ranges that meet exclude no byte. Each source here parses whole as a run of
/// two rows above a handler, and every split of it into two such ranges gives the same view:
/// whether the upper row continues is read from the whole comment, not from the piece of it
/// before the split.
#[cfg(feature = "irules")]
#[test]
fn irules_adjacent_ranges_read_the_end_of_the_whole_comment() {
    let cases: [(&[u8], Option<&str>); 3] = [
        // expected: `# a \` (0..5) ends in one backslash, so Tcl reads `# b` as its rest.
        (b"# a \\\n# b\nwhen HTTP_REQUEST {}\n", None),
        // expected: `# a \ b` (0..7) holds a backslash and ends in `b`.
        (b"# a \\ b\n# c\nwhen HTTP_REQUEST {}\n", Some("a \\ b\nc")),
        // expected: `# a \\` (0..6) ends in an even run, which escapes itself.
        (b"# a \\\\\n# b\nwhen HTTP_REQUEST {}\n", Some("a \\\\\nb")),
    ];
    let context = DocumentationContext::default();
    for (source, text) in cases {
        let name = source.escape_ascii();
        let whole = view(source, false);
        assert_eq!(whole.documents.len(), 1, "{name}");
        assert_eq!(whole.documents[0].fragments.len(), 2, "{name}");
        assert_eq!(whole.documents[0].text.as_deref(), text, "{name}");
        assert_eq!(
            whole.documents[0].unavailable,
            text.is_none().then_some(UnavailableReason::GrammarBoundary),
            "{name}"
        );
        let whole = unmapped(whole);
        for split in 1..source.len() {
            let tree = restricted(source, &[0..split, split..source.len()]);
            let index = collect(
                LANG::Irules,
                &tree,
                source,
                &context,
                &DocumentationOptions::default(),
            )
            .unwrap();
            assert_eq!(unmapped(published(&index)), whole, "{name} at {split}");
        }
    }
}

/// An excluded byte in the upper row is not joined over: that row is no row of a run, and
/// the lower row may be the rest of it, so neither is a document.
#[cfg(feature = "irules")]
#[test]
fn irules_excluded_byte_in_a_continued_row_joins_nothing() {
    let source = b"# a \\\n# b\nwhen HTTP_REQUEST {}\n";
    let pending = |node: Range<usize>| AssessmentView {
        axis: AssessmentAxis::Selection,
        reason: "Excluded bytes prevent complete native-carrier assessment",
        node: Some(("comment", node)),
        document: None,
    };
    // expected: with `a` (2) excluded the grammar's comment is 0..5 and holds the gap, so
    // it is pending; with the backslash (4) excluded the comment ends at 4, and the gap
    // 4..6 before `# b` is not included.
    for (ranges, assessments) in [
        ([0..2, 3..source.len()], vec![pending(0..5)]),
        ([0..4, 5..source.len()], vec![]),
    ] {
        let tree = restricted(source, &ranges);
        let index = collect(
            LANG::Irules,
            &tree,
            source,
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
        assert_eq!(
            published(&index),
            View {
                owners: vec![("source_file", 0..31), ("when_event", 10..30)],
                documents: vec![],
                associations: vec![],
                assessments,
                evidence: vec![],
            },
            "{ranges:?}"
        );
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_body_comment_in_a_nested_braced_command_remains_evidence() {
    assert_behavior_view(
        b"when HTTP_REQUEST {\nif {1} {\n# note\nset x 1\n}\n}\n",
        true,
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_late_body_after_modifiers_is_not_one_command() {
    for source in [
        b"# doc\nwhen HTTP_REQUEST priority 100 timing on\n{\n}\n".as_slice(),
        b"# doc\nwhen HTTP_REQUEST priority 100\n{\n}\n".as_slice(),
        b"# doc\nwhen HTTP_REQUEST priority\n100 {}\n".as_slice(),
        b"# doc\nwhen A priority 1 timing on{}\n".as_slice(),
    ] {
        assert_behavior_view(source, false);
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_two_modifiers_without_space_before_body_are_unresolved() {
    let view = assert_behavior_view(b"# doc\nwhen A priority 1 timing on{}\n", false);
    assert_eq!(view.associations.len(), 1);
    assert_eq!(
        view.associations[0].resolution,
        Resolution::Unresolved(UnresolvedReason::GrammarBoundary)
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_blank_above_comment_does_not_detach_it() {
    for source in [
        b"when A {}\n\n# doc\nwhen B {}\n".as_slice(),
        b"set x 1\n\n# doc\nwhen HTTP_REQUEST {}\n".as_slice(),
    ] {
        let view = assert_behavior_view(source, true);
        assert_eq!(view.documents.len(), 1);
        assert_eq!(view.associations.len(), 1);
        assert_eq!(view.associations[0].resolution, Resolution::Resolved);
        assert_eq!(view.documents[0].text.as_deref(), Some("doc"));
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_crlf_preceding_continuations_remain_unattached() {
    for source in [
        b"set x 1 \\\r\n# doc\r\nwhen HTTP_REQUEST {}\r\n".as_slice(),
        b"set x 1 ;# t \\\r\n# d\r\nwhen HTTP_REQUEST {}\r\n".as_slice(),
    ] {
        let view = assert_behavior_view(source, true);
        assert_eq!(view.documents, []);
        assert!(
            view.evidence
                .iter()
                .any(|(_, range)| source[range.clone()].starts_with(b"# d"))
        );
    }
}

// A row that holds only a backslash is a blank to Tcl, before LF alone and before CR LF.
// The grammar reads it as nothing before LF and as a command, backslash and carriage
// return, before CR LF (#1802). Neither continues the line above into the comment.
#[cfg(feature = "irules")]
#[test]
fn irules_crlf_backslash_row_does_not_detach_the_comment_below() {
    for (source, comment) in [
        (
            b"set x 1\n\\\n# doc\nwhen HTTP_REQUEST {\n}\n".as_slice(),
            10..15,
        ),
        (
            b"set x 1\r\n\\\r\n# doc\r\nwhen HTTP_REQUEST {\r\n}\r\n".as_slice(),
            12..17,
        ),
    ] {
        let view = view(source, true);
        let name = source.escape_ascii();
        assert_eq!(view.documents.len(), 1, "{name}");
        assert_eq!(view.documents[0].fragments, [comment], "{name}");
        assert_eq!(view.documents[0].text.as_deref(), Some("doc"), "{name}");
        assert_eq!(view.associations.len(), 1, "{name}");
        assert_eq!(
            view.associations[0].resolution,
            Resolution::Resolved,
            "{name}"
        );
        assert_eq!(view.evidence, [], "{name}");
    }
}

// `{#*}` is a word to Tcl, and the grammar reads a comment from its `#` that takes the
// closing brace: the rest of the file is one recovery node with no handler. The search
// behind it finds the row of the first `when`, so the missing documents are pending.
#[cfg(feature = "irules")]
#[test]
fn irules_handler_behind_a_recovery_node_is_pending_evidence() {
    let hash = b"# doc a\nwhen HTTP_REQUEST {\nset m [string match {#*} [HTTP::uri]]\n}\n\n# doc b\nwhen HTTP_RESPONSE {\n}\n";
    // expected: `# doc a\n` is 0..8, and the recovery node runs to the last `}` at 98.
    assert_eq!(
        view(hash, false),
        View {
            owners: vec![("source_file", 0..hash.len())],
            documents: vec![],
            associations: vec![],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: HIDDEN,
                node: Some(("ERROR", 8..99)),
                document: None,
            }],
            evidence: vec![],
        }
    );
    // With `{x*}` both handlers and both leading documents are read, and nothing is
    // searched.
    let plain = b"# doc a\nwhen HTTP_REQUEST {\nset m [string match {x*} [HTTP::uri]]\n}\n\n# doc b\nwhen HTTP_RESPONSE {\n}\n";
    let read = view(plain, false);
    assert_eq!(read.documents.len(), 2);
    assert_eq!(read.assessments, []);
    // A recovery node in a handler body is the body's: no search starts there. The
    // second source puts a `when` row in a braced literal behind that node, which a
    // search started there would find.
    for inner in [
        b"when HTTP_REQUEST {\nset x ]\n}\n# doc\nwhen HTTP_RESPONSE {}\n".as_slice(),
        b"when HTTP_REQUEST {\nset x ]\nset s {\nwhen x\n}\n}\n# doc\nwhen HTTP_RESPONSE {}\n",
    ] {
        let read = view(inner, false);
        assert_eq!(read.documents.len(), 1, "{}", inner.escape_ascii());
        assert!(
            read.assessments
                .iter()
                .all(|assessment| assessment.reason != HIDDEN),
            "{}",
            inner.escape_ascii()
        );
    }
}

/// Included ranges that meet exclude no byte, so a split anywhere in the row of a hidden
/// handler or procedure, the blank after its first word included, leaves the search's
/// answer as it is for the whole source.
#[cfg(feature = "irules")]
#[test]
fn irules_hidden_command_split_by_adjacent_ranges_is_found() {
    let context = DocumentationContext::default();
    let options = DocumentationOptions::default();
    let hidden = |node: Range<usize>| View {
        owners: vec![("source_file", 0..node.end + 1)],
        documents: vec![],
        associations: vec![],
        assessments: vec![AssessmentView {
            axis: AssessmentAxis::Occurrence,
            reason: HIDDEN,
            node: Some(("ERROR", node)),
            document: None,
        }],
        evidence: vec![],
    };
    // expected: `{#*}` turns the handler into one recovery node, 0..59, whose own row is
    // searched; a quoted parameter list does the same for the procedure, 0..20.
    for (source, node) in [
        (
            b"when HTTP_REQUEST {\nset m [string match {#*} [HTTP::uri]]\n}\n".as_slice(),
            0..59,
        ),
        (b"proc f \"x\" {\n# doc\n}\n".as_slice(), 0..20),
    ] {
        let name = source.escape_ascii();
        let expected = hidden(node);
        assert_eq!(view(source, false), expected, "{name}");
        // Every split inside the first word and just after the blank behind it.
        let word = source.iter().position(|&byte| byte == b' ').unwrap();
        for split in 1..=word + 1 {
            let tree = restricted(source, &[0..split, split..source.len()]);
            let index = collect(LANG::Irules, &tree, source, &context, &options).unwrap();
            assert_eq!(published(&index), expected, "{name} at {split}");
        }
        // Every byte its own range.
        let bytes: Vec<_> = (0..source.len()).map(|at| at..at + 1).collect();
        let tree = restricted(source, &bytes);
        let index = collect(LANG::Irules, &tree, source, &context, &options).unwrap();
        assert_eq!(published(&index), expected, "{name} bytewise");
    }
    // An excluded byte inside the keyword, or where the blank after it stands, joins
    // nothing, though the buffer spells `when ` there: the recovery node is pending as an
    // owner, and so is its first word, which reaches over the excluded byte; no hidden
    // command is found. expected: the recovery node is 0..59, the word 0..4 and 0..17.
    let source: &[u8] = b"when HTTP_REQUEST {\nset m [string match {#*} [HTTP::uri]]\n}\n";
    for (ranges, word) in [([0..2, 3..60], 0..4), ([0..4, 5..60], 0..17)] {
        let tree = restricted(source, &ranges);
        let index = collect(LANG::Irules, &tree, source, &context, &options).unwrap();
        let owner = |node| AssessmentView {
            axis: AssessmentAxis::Owner,
            reason: "Recognized declaration requires a semantic projection",
            node: Some(node),
            document: None,
        };
        assert_eq!(
            published(&index),
            View {
                owners: vec![("source_file", 0..60)],
                documents: vec![],
                associations: vec![],
                assessments: vec![owner(("ERROR", 0..59)), owner(("simple_word", word))],
                evidence: vec![],
            },
            "{ranges:?}"
        );
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_continued_top_row_does_not_detach_middle_or_lower_rows() {
    let source = b"# a \\\n# b\nwhen HTTP_REQUEST {}\n";
    let view = assert_behavior_view(source, true);
    assert_eq!(view.documents.len(), 1);
    assert_eq!(view.documents[0].composition, Composition::CommentRun);
    assert_eq!(view.documents[0].fragments, [0..5, 6..9]);
    assert_eq!(view.documents[0].text, None);
    assert_eq!(
        view.documents[0].unavailable,
        Some(UnavailableReason::GrammarBoundary)
    );
    assert_eq!(view.associations[0].resolution, Resolution::Resolved);
    assert_eq!(view.evidence, []);

    let source = b"set x 1 \\\n# a\n# b\nwhen HTTP_REQUEST {}\n";
    let view = assert_behavior_view(source, true);
    assert_eq!(view.documents.len(), 1);
    assert_eq!(view.documents[0].fragments, [14..17]);
    assert_eq!(view.documents[0].text.as_deref(), Some("b"));
    assert_eq!(view.associations[0].resolution, Resolution::Resolved);
    assert_eq!(view.evidence, [(CandidateDisposition::Unattached, 10..13)]);
}

#[cfg(feature = "irules")]
#[test]
fn irules_initial_body_continuation_keeps_both_rows_pending() {
    let view = assert_behavior_view(b"when HTTP_REQUEST {\n# a \\\n# b\n}\n", true);
    assert_eq!(view.assessments.len(), 1);
    assert_eq!(view.evidence, []);
}

#[cfg(feature = "irules")]
#[test]
fn irules_static_escaped_names_and_bare_arguments_resolve() {
    for source in [
        b"# doc\nproc f args {}\n".as_slice(),
        b"# doc\nproc f x {}\n".as_slice(),
        b"# doc\nproc f\\ g {} {}\n".as_slice(),
    ] {
        let view = assert_behavior_view(source, false);
        assert_eq!(view.documents.len(), 1);
        assert_eq!(view.associations[0].resolution, Resolution::Resolved);
        assert_eq!(view.associations[0].owners.len(), 1);
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_nested_and_root_evidence_is_source_ordered() {
    let source = b"when HTTP_REQUEST {\nif {1} {\n# deep\n}\n}\n# top\nset x 1\n";
    let view = assert_behavior_view(source, true);
    assert_eq!(
        view.evidence,
        [
            (CandidateDisposition::Unattached, 29..35),
            (CandidateDisposition::Unattached, 40..45),
        ]
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_continued_command_before_comment_is_not_documentation() {
    assert_behavior_view(b"set x 1 \\\n# doc\nwhen HTTP_REQUEST {}\n", true);
}

#[cfg(feature = "irules")]
#[test]
fn irules_body_blank_same_row_and_multirow_assessment() {
    for (source, pending, evidence) in [
        (b"when HTTP_REQUEST {\n\n# late\n}\n".as_slice(), 1, 0),
        (b"when HTTP_REQUEST { # a\n}\n".as_slice(), 1, 0),
        (b"when HTTP_REQUEST {\n# a\n# b\n}\n".as_slice(), 1, 0),
    ] {
        let view = assert_behavior_view(source, true);
        assert_eq!(view.assessments.len(), pending);
        assert_eq!(view.evidence.len(), evidence);
    }
}

// Tcl's lead block may follow blank rows (`proc p {} {\n\n# doc\nset x 1\n}` gives `doc`),
// and the initial body block shares that boundary: blank and white-space rows before the
// first comment row do not end it, and a blank row after it does.
#[cfg(feature = "irules")]
#[test]
fn irules_blank_rows_before_the_initial_body_block_do_not_end_it() {
    let pending = |node: Range<usize>| AssessmentView {
        axis: AssessmentAxis::Occurrence,
        reason: "Initial iRules body block awaits source documentation support",
        node: Some(("comment", node)),
        document: None,
    };
    // expected: `when HTTP_REQUEST {` is 0..19; then one blank row, one row of two spaces,
    // or two blank rows with CR LF, before the comment, whose node holds its CR.
    for (source, comment) in [
        (
            b"when HTTP_REQUEST {\n\n# doc\nset x 1\n}\n".as_slice(),
            21..26,
        ),
        (
            b"when HTTP_REQUEST {\n  \n# doc\nset x 1\n}\n".as_slice(),
            23..28,
        ),
        (
            b"when HTTP_REQUEST {\r\n\r\n\r\n# doc\r\n}\r\n".as_slice(),
            25..31,
        ),
    ] {
        let view = view(source, true);
        let name = source.escape_ascii();
        assert_eq!(view.assessments, [pending(comment)], "{name}");
        assert_eq!(view.evidence, [], "{name}");
    }
    // A blank row after the first row ends the block: `# b` (26..29) is no row of it.
    let view = view(b"when HTTP_REQUEST {\n\n# a\n\n# b\n}\n", true);
    assert_eq!(view.assessments, [pending(21..24)]);
    assert_eq!(view.evidence, [(CandidateDisposition::Unattached, 26..29)]);
}

#[cfg(feature = "irules")]
#[test]
fn irules_body_comment_on_the_brace_row_opens_the_body_block() {
    // Tcl's lead block (`proc f {} {# a\n# b\n}` gives `a\nb`) starts on the first row of
    // the body text, which the opening brace's row holds; iRules body docs share that
    // boundary, so both rows are the pending initial block and neither is unattached.
    assert_behavior_view(b"when HTTP_REQUEST {# a\n# b\n}\n", true);
}

#[cfg(feature = "irules")]
#[test]
fn irules_body_comment_after_an_escaped_line_end_on_the_brace_row_opens_the_body_block() {
    // Tcl's `BodyRows` reads `# doc` as the first row of the body text, as tclsh does: the
    // backslash and the line end after the brace are one blank of the brace's row.
    assert_behavior_view(b"when HTTP_REQUEST { \\\n# doc\nset x 1\n}\n", true);
    assert_behavior_view(b"when HTTP_REQUEST { \\\r\n# doc\r\nset x 1\r\n}\r\n", true);
    assert_behavior_view(b"when HTTP_REQUEST {\\\r\n# doc\r\nset x 1\r\n}\r\n", true);
    // An escaped backslash before the line end joins nothing: the grammar reads it as a
    // command, and Tcl reads `\` as the body's first command, so no block opens.
    // expected: `# doc` (23..28) is an unattached candidate.
    let escaped = view(b"when HTTP_REQUEST { \\\\\n# doc\nset x 1\n}\n", true);
    assert_eq!(escaped.assessments, []);
    assert_eq!(
        escaped.evidence,
        [(CandidateDisposition::Unattached, 23..28)]
    );
    // A row that holds only a backslash, below the brace's row, joins the blank row
    // above `# doc` to it: `info body` is `\n # doc\nset x 1\n` for LF and CR LF alike,
    // and `# doc` is the first row. With CR LF the grammar reads the backslash as a
    // command. expected: `# doc` is 22..27, and 23..29 with its CR.
    let pending = |node: Range<usize>| AssessmentView {
        axis: AssessmentAxis::Occurrence,
        reason: "Initial iRules body block awaits source documentation support",
        node: Some(("comment", node)),
        document: None,
    };
    for (source, comment) in [
        (
            b"when HTTP_REQUEST {\n\\\n# doc\nset x 1\n}\n".as_slice(),
            22..27,
        ),
        (
            b"when HTTP_REQUEST {\n\\\r\n# doc\r\nset x 1\r\n}\r\n".as_slice(),
            23..29,
        ),
    ] {
        let found = view(source, true);
        let name = source.escape_ascii();
        assert_eq!(found.assessments, [pending(comment)], "{name}");
        assert_eq!(found.evidence, [], "{name}");
    }
    // A lone CR after the brace is still read as no line end: no block, as the note on
    // `lang_helpers::irules::BODY_ROW_KINDS` says. expected: `# doc` is 20..25.
    let lone = view(b"when HTTP_REQUEST {\r# doc\nset x 1\n}\n", true);
    assert_eq!(lone.assessments, []);
    assert_eq!(lone.evidence, [(CandidateDisposition::Unattached, 20..25)]);
}

#[cfg(feature = "irules")]
#[test]
fn irules_dynamic_names_are_unresolved() {
    for source in [
        b"# doc\nproc \"f\" {} {}\n".as_slice(),
        b"# doc\nproc {f} {} {}\n".as_slice(),
        b"# doc\nproc $name {} {}\n".as_slice(),
        b"# doc\nproc f$x {} {}\n".as_slice(),
    ] {
        let view = assert_behavior_view(source, false);
        assert_eq!(
            view.associations[0].resolution,
            Resolution::Unresolved(UnresolvedReason::Dynamic)
        );
    }
    assert_eq!(
        assert_behavior_view(b"# doc\nproc f {} {}\n", false).associations[0].resolution,
        Resolution::Resolved
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_mixed_substituted_procedure_names_are_dynamic() {
    let view = assert_behavior_view(b"# doc\nproc f$x {} {}\n", false);
    assert_eq!(view.associations.len(), 1);
    assert_eq!(
        view.associations[0].resolution,
        Resolution::Unresolved(UnresolvedReason::Dynamic)
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_two_unattached_candidates_preserve_source_order() {
    assert_behavior_view(b"# a\n\nset x 1\n# b\n\nwhen HTTP_REQUEST {}\n", true);

    let parser = AnyParser::parse(
        LANG::Irules,
        b"# a\n\nset x 1\n# b\n\nwhen HTTP_REQUEST {}\n".to_vec(),
        None,
        None,
    )
    .unwrap();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions {
                retain_unbound: true,
                ..DocumentationOptions::default()
            },
        )
        .unwrap();
    assert_eq!(
        published(&index).evidence,
        [
            (CandidateDisposition::Unattached, 0..3),
            (CandidateDisposition::Unattached, 13..16),
        ]
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_other_command_spellings_are_characterized() {
    for spelling in [
        "::proc", "\"proc\"", "{proc}", "::when", "\"when\"", "{when}",
    ] {
        let source = format!("# doc\n{spelling} f {{}} {{}}\n");
        let view = assert_behavior_view(source.as_bytes(), true);
        assert_eq!(view.documents, [], "{spelling}");
    }
    assert_eq!(
        assert_behavior_view(b"# doc\nproc f \"a b\" {}\n", true).documents,
        []
    );
}

#[cfg(feature = "irules")]
#[test]
fn irules_collection_charges_steps_and_bytes_on_wide_inputs() {
    for count in [64, 256] {
        let source = format!(
            "# doc\nwhen HTTP_REQUEST {{\n{} }}\n",
            "set x 1\n".repeat(count)
        );
        let parser = AnyParser::parse(LANG::Irules, source.into_bytes(), None, None).unwrap();
        let before = charges();
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        let after = charges();
        assert_eq!(index.documents().len(), 1);
        let steps = after.steps - before.steps;
        let bytes = after.bytes - before.bytes;
        // expected: the fixed root/handler setup charges 164 steps and 48 bytes (the
        // command scan takes no step for the included ranges; the handler's one
        // association charges a step for its owner set, none for its one owner);
        // each repeated command adds 62 structural steps and 16 scanned bytes.
        assert_eq!(steps, 62 * count + 164);
        assert_eq!(bytes, 16 * count + 48);
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_collection_charges_every_boundary_shape() {
    for (name, source, retain, expected) in [
        (
            "single",
            b"# doc\nwhen HTTP_REQUEST {}\n".as_slice(),
            false,
            (159, 44),
        ),
        ("run", b"# a\n# b\nwhen HTTP_REQUEST {}\n", false, (202, 50)),
        (
            "indented",
            b"  # doc\nwhen HTTP_REQUEST {}\n",
            false,
            (159, 50),
        ),
        (
            "continued-run",
            b"# a \\\n# b\nwhen HTTP_REQUEST {}\n",
            false,
            (190, 43),
        ),
        (
            "trim",
            b"set x 1 \\\n# a\n# b\nwhen HTTP_REQUEST {}\n",
            false,
            // The grammar reads `set x 1` as a recovery node, so the bytes behind it are
            // searched for a hidden handler: 18 before the handler, one after it, and
            // the start of each of the three rows.
            (262, 102),
        ),
        (
            "crlf",
            b"set x 1 \\\r\n# a\r\nwhen HTTP_REQUEST {}\r\n".as_slice(),
            false,
            // As in `trim`, the search behind the recovery node reads 16 bytes before
            // the handler and 2 after it, and the start of each of its two rows.
            (238, 85),
        ),
        (
            "modifier",
            b"# doc\nwhen HTTP_REQUEST priority 100 timing on {}\n",
            false,
            (241, 71),
        ),
        (
            "late-modifier",
            b"# doc\nwhen HTTP_REQUEST priority\n100 {}\n",
            false,
            (196, 49),
        ),
        ("bare-args", b"# doc\nproc f args {}\n", false, (190, 39)),
        (
            "escaped-name",
            b"# doc\nproc f\\ g {} {}\n",
            false,
            (232, 42),
        ),
        ("braced-args", b"# doc\nproc f {} {}\n", false, (202, 39)),
        (
            "body",
            b"when HTTP_REQUEST {\n# a \\\n# b\n}\n",
            false,
            (164, 54),
        ),
        (
            "unbound",
            b"when HTTP_REQUEST {\nif {1} {\n# deep\n}\n}\n# top\nset x 1\n",
            true,
            (370, 63),
        ),
        (
            "unbound-run",
            b"# a\n\nset x 1\n# b\n\nwhen HTTP_REQUEST {}\n",
            true,
            (244, 44),
        ),
        (
            "nested",
            b"if {1} {\n# doc\nproc f {} {}\n}\n",
            true,
            (335, 16),
        ),
    ] {
        let parser = AnyParser::parse(LANG::Irules, source.to_vec(), None, None).unwrap();
        let options = DocumentationOptions {
            retain_unbound: retain,
            ..DocumentationOptions::default()
        };
        let before = charges();
        parser
            .documentation(&DocumentationContext::default(), &options)
            .unwrap();
        let after = charges();
        // expected: each input has a fixed parse tree and exact source spelling.
        // The pair is total charged structural steps and visited bytes for that shape.
        // A document associated with its one owner charges one step for that owner's
        // set and none for the owner.
        // The command scan reads the source context's included ranges at no step;
        // `nested` never asks it.
        assert_eq!(
            (after.steps - before.steps, after.bytes - before.bytes),
            expected,
            "{name}"
        );
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_collection_cancels_at_every_checkpoint() {
    let source = format!(
        "# doc\nwhen HTTP_REQUEST {{\n{} }}\n",
        "set x 1\n".repeat(2_500)
    );
    let parser = AnyParser::parse(LANG::Irules, source.into_bytes(), None, None).unwrap();
    let context = DocumentationContext::default();
    let options = DocumentationOptions::default();
    let before = charges();
    let start = observations().polls;
    assert!(parser.documentation(&context, &options).is_ok());
    let after = charges();
    let steps = after.steps - before.steps;
    let bytes = after.bytes - before.bytes;
    assert!(
        steps >= STEP_INTERVAL,
        "step checkpoint not exercised: {steps}"
    );
    assert!(
        bytes >= BYTE_INTERVAL,
        "byte checkpoint not exercised: {bytes}"
    );
    let checkpoints = observations().polls - start;
    assert!(checkpoints > 2);
    for at in 1..=checkpoints {
        assert!(
            matches!(
                cancel_after(at, || parser.documentation(&context, &options)),
                Err(CollectionError::Cancelled)
            ),
            "{at}"
        );
    }
    assert!(cancel_after(checkpoints + 1, || parser.documentation(&context, &options)).is_ok());
}
