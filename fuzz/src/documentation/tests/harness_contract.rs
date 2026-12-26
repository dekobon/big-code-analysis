use super::*;
use crate::documentation::{
    identity,
    observation::{self, Event},
    properties,
};

#[test]
fn decoder_mode_table_is_independent() {
    use Mode::{ActiveScope, CancelledScope, IncludedRanges, Raw};
    let cases = [
        (0, Raw, false, false),
        (1, Raw, true, false),
        (2, Raw, false, true),
        (3, Raw, true, true),
        (4, IncludedRanges, false, false),
        (5, IncludedRanges, true, false),
        (6, IncludedRanges, false, true),
        (7, IncludedRanges, true, true),
        (8, CancelledScope, false, false),
        (9, CancelledScope, true, false),
        (10, CancelledScope, false, true),
        (11, CancelledScope, true, true),
        (12, ActiveScope, false, false),
        (13, ActiveScope, true, false),
        (14, ActiveScope, false, true),
        (15, ActiveScope, true, true),
    ];
    for (byte, mode, repeat, identity) in cases {
        let bytes = [0, byte, 0x61, 0xff, b'\r'];
        let input = Input::decode(&bytes).unwrap();
        assert_eq!(
            (input.mode, input.extra.repeat, input.extra.identity),
            (mode, repeat, identity)
        );
        assert_eq!(input.options.profile(), Some(Profile::Rust));
        assert!(input.options.unbound_evidence() && input.options.directive_evidence());
        assert_eq!(input.source, &[0xff, b'\r']);
    }
}

/// Tags 8, 14 and 21 (phpDocumentor, `RDoc`, helper) are retired: the decoder
/// rejects them under any language, and every other version-one tag still
/// decodes to the request it always named.
#[test]
fn decoder_rejects_retired_profile_tags_and_keeps_every_other_tag() {
    let named = [
        (1, Profile::Rust),
        (2, Profile::Python),
        (3, Profile::Javadoc),
        (4, Profile::Kdoc),
        (5, Profile::Groovydoc),
        (6, Profile::CsharpXml),
        (7, Profile::BcaPhpSource),
        (9, Profile::Jsdoc),
        (10, Profile::BcaTypescriptSource),
        (11, Profile::Doxygen),
        (12, Profile::GoDoc),
        (13, Profile::Yard),
        (15, Profile::Ldoc),
        (16, Profile::Pod),
        (17, Profile::Elixir),
        (18, Profile::Shdoc),
        (19, Profile::Ruff),
        (20, Profile::Irules),
    ];
    for language in 0..25 {
        for tag in 0..32u8 {
            let decoded = Input::decode(&[language, 0, tag]).map(|input| input.options.profile());
            let expected = match tag {
                0 => Ok(None),
                8 | 14 | 21 => Err(Skip::RetiredProfile),
                22.. => Err(Skip::UnknownProfile),
                _ => Ok(named
                    .iter()
                    .find(|(named, _)| *named == tag)
                    .map(|&(_, profile)| profile)),
            };
            assert_eq!(decoded, expected, "language {language} tag {tag}");
        }
    }
    // expected: 18 named tags, plus 0 (no request) and the 3 retired ones,
    // fill the 22-entry version-one table.
    assert_eq!(named.len() + 1 + 3, 22);
}

/// The most owner and node calls one property pass makes. It samples
/// `MAX_QUERIES / 2` owners and as many tree nodes. An owner costs its owner
/// query, and for an associated node owner the query of its node's owners
/// (`node_owner_answers_for_itself`): 2. A node costs its projection, owners
/// and associations, and for a projection of one owner that owner's query: 4.
const QUERY_CEILING: usize = (MAX_QUERIES / 2) * 2 + (MAX_QUERIES / 2) * 4;

fn operations(events: &[Event]) -> Vec<Event> {
    let subjects = events
        .iter()
        .filter(|event| matches!(event, Event::NodeProjection))
        .count();
    let queries = events
        .iter()
        .filter(|event| {
            matches!(
                event,
                Event::OwnerQuery
                    | Event::NodeProjection
                    | Event::NodeOwners
                    | Event::NodeAssociations
            )
        })
        .count();
    assert!(subjects <= 4);
    assert!(queries <= QUERY_CEILING, "query ceiling: {events:?}");
    events
        .iter()
        .copied()
        .filter(|event| {
            !matches!(
                event,
                Event::OwnerQuery
                    | Event::NodeProjection
                    | Event::NodeOwners
                    | Event::NodeAssociations
            )
        })
        .collect()
}

/// A JavaScript source on which one property pass makes `QUERY_CEILING`
/// calls: every sampled owner is an associated node owner, and every sampled
/// node projects one owner. The unclosed object literal is recovered, and its
/// shorthand `qS` is the last owner and the last node.
#[test]
fn one_property_pass_reaches_the_query_ceiling() {
    // The leading space and final `S` select distinct owners and nodes (indices below).
    let mut source = String::from(" ");
    for at in 0..7 {
        write!(source, "/**d*/\nfunction f{at}() {{}}\n").unwrap();
    }
    source.push_str("({a:1, /**d*/ qS");
    let bytes = [&[7, 0, 0][..], source.as_bytes()].concat();
    let (result, events) = observation::capture(|| {
        exercise_with(&bytes, |index, tree| {
            // expected: the file, seven functions, pair `a:1` and `qS`; 81 nodes.
            assert_eq!(index.unwrap().facts().owners().len(), 10);
            assert_eq!(properties::preorder(tree).len(), 81);
            Ok(())
        })
    });
    assert_eq!(result, Ok(Outcome::Checked));
    let queries = [
        Event::OwnerQuery,
        Event::NodeProjection,
        Event::NodeAssociations,
        Event::NodeOwners,
    ]
    .map(|kind| events.iter().filter(|event| **event == kind).count());
    // expected: the leading space (32) picks owners 9, 2, 4 and 7 of 10 (`qS`,
    // f1, f3, f6), each associated: 4 owner queries and 4 queries of their
    // nodes' owners. The last byte `S` (83) picks nodes 80, 2, 22 and 42 of 81
    // (`qS`, f0, f2, f4), each projecting one owner: 4 projections, owners and
    // associations, and 4 owner queries more. 8 + 4 + 4 + 8 = 24.
    assert_eq!(queries, [8, 4, 4, 8]);
    assert_eq!(queries.iter().sum::<usize>(), QUERY_CEILING);
    operations(&events);
}

#[test]
#[allow(clippy::too_many_lines)] // Explicit independent outcomes for all sixteen mode combinations.
fn mode_calls_and_active_scope_are_observed() {
    use Event::{
        ActiveWitness, CloneRejected, Collection, EditRejected, IncludedParse, Parse, Repeat,
        ShiftRejected,
    };
    let success = Collection(Ok(()));
    let cancelled = Collection(Err(CollectionError::Cancelled));
    let payload = b"///audit\nfn f() {}";
    let cases = [
        (0, vec![Parse, success]),
        (1, vec![Parse, success, success, Repeat]),
        (
            2,
            vec![Parse, success, CloneRejected, ShiftRejected, EditRejected],
        ),
        (
            3,
            vec![
                Parse,
                success,
                CloneRejected,
                ShiftRejected,
                EditRejected,
                success,
                Repeat,
            ],
        ),
        (4, vec![IncludedParse(18), success]),
        (5, vec![IncludedParse(18), success, success, Repeat]),
        (
            6,
            vec![
                IncludedParse(18),
                success,
                CloneRejected,
                ShiftRejected,
                EditRejected,
            ],
        ),
        (
            7,
            vec![
                IncludedParse(18),
                success,
                CloneRejected,
                ShiftRejected,
                EditRejected,
                success,
                Repeat,
            ],
        ),
        (8, vec![Parse, cancelled, success]),
        (9, vec![Parse, cancelled, success, success, Repeat]),
        (
            10,
            vec![
                Parse,
                cancelled,
                success,
                CloneRejected,
                ShiftRejected,
                EditRejected,
            ],
        ),
        (
            11,
            vec![
                Parse,
                cancelled,
                success,
                CloneRejected,
                ShiftRejected,
                EditRejected,
                success,
                Repeat,
            ],
        ),
        (12, vec![Parse, success, ActiveWitness]),
        (13, vec![Parse, success, success, Repeat, ActiveWitness]),
        (
            14,
            vec![
                Parse,
                success,
                CloneRejected,
                ShiftRejected,
                EditRejected,
                ActiveWitness,
            ],
        ),
        (
            15,
            vec![
                Parse,
                success,
                CloneRejected,
                ShiftRejected,
                EditRejected,
                success,
                Repeat,
                ActiveWitness,
            ],
        ),
    ];
    for (mode, expected) in cases {
        let bytes = [vec![0, mode, 0], payload.to_vec()].concat();
        let (result, events) = observation::capture(|| {
            exercise_with(&bytes, |index, _| {
                let index = index.unwrap();
                assert_eq!(text(index).text(), "audit");
                assert_eq!(
                    index.associations().next().unwrap().get().resolution(),
                    Resolution::Resolved
                );
                Ok(())
            })
        });
        assert_eq!(result, Ok(Outcome::Checked), "mode {mode}");
        assert_eq!(operations(&events), expected, "mode {mode}");
        // expected: the one property pass of each mode queries both owners, the file
        // and `f` (the selector `/` picks both of two), and 4 of the 15 tree nodes (the
        // selector `}` picks `}`, the doc comment, the name and the block, none of them
        // a declaration), each with one projection, association and owner query. `f`
        // is a node owner with an association, so its node is asked for its owners
        // once more: 4 + 1 owner queries of nodes.
        let queries = [
            Event::OwnerQuery,
            Event::NodeProjection,
            Event::NodeAssociations,
            Event::NodeOwners,
        ]
        .map(|kind| events.iter().filter(|event| **event == kind).count());
        assert_eq!(queries, [2, 4, 4, 5], "mode {mode}");
        assert_eq!(
            exercise(b"\0\0\0///audit\nfn f() {}"),
            Ok(Outcome::Checked),
            "restoration after {mode}"
        );
    }
}

#[test]
fn observation_scope_restores_on_rejection_skip_and_unwind() {
    for bytes in [&[25, 0, 0][..], &[0, 4, 0], &[0, 4, 0, 0]] {
        let (result, events) = observation::capture(|| exercise(bytes));
        assert!(matches!(result, Ok(Outcome::Skipped(_))));
        assert_eq!(events, []);
    }
    // Python's convention requested for Rust source is rejected after the parse.
    let (result, events) = observation::capture(|| exercise(&[0, 0, 2]));
    let error = CollectionError::unsupported_profile(LANG::Rust, Profile::Python);
    assert_eq!(result, Ok(Outcome::Rejected(error)));
    assert_eq!(events, [Event::Parse, Event::Collection(Err(error))]);
    let ((), outer) = observation::capture(|| {
        exercise(&[0, 0, 2]).unwrap();
        assert!(
            std::panic::catch_unwind(|| observation::capture(|| panic!("recorder unwind control")))
                .is_err()
        );
        exercise(&[0, 0, 2]).unwrap();
    });
    // expected: both runs, the first recorded before the inner scope unwound. A
    // recorder the unwind did not restore would hold the second run only.
    assert_eq!(outer, events.repeat(2));
}

#[test]
fn evidence_validation_rejects_same_id_changed_context_and_wrong_document() {
    let parser = AnyParser::parse(
        LANG::Cpp,
        b"/**one*/\nvoid f();\n/**two*/\nvoid g();".to_vec(),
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
    let documents: Vec<_> = index.documents().collect();
    assert_eq!(documents.len(), 2);
    let node = index
        .document_fragment(documents[0], 0)
        .unwrap()
        .get()
        .node()
        .unwrap();
    let mut references = identity::References::default();
    references.insert(documents[0], node);
    assert_eq!(references.validate(documents[0], node), Ok(()));
    assert_eq!(
        references.validate(documents[1], node),
        Err("qualification reference evidence is not a document fragment")
    );
    let mut edited = node.node().as_tree_sitter();
    edited.edit(&tree_sitter::InputEdit {
        start_byte: 0,
        old_end_byte: 0,
        new_end_byte: 1,
        start_position: tree_sitter::Point::new(0, 0),
        old_end_position: tree_sitter::Point::new(0, 0),
        new_end_position: tree_sitter::Point::new(0, 1),
    });
    assert_eq!(node.node().id(), edited.id());
    let edited = SourceContext::new(parser.ts_tree(), parser.code())
        .node(edited)
        .unwrap();
    let owner = index
        .associated_owner(index.associations().next().unwrap(), 0)
        .unwrap();
    let Owner::Node(owner_node) = owner.get() else {
        panic!("real declaration owner")
    };
    assert_eq!(identity::candidate(owner.get(), *owner_node), Ok(()));
    assert_eq!(
        identity::candidate(owner.get(), edited),
        Err("qualification candidate evidence differs from owner")
    );
    let root = SourceContext::new(parser.ts_tree(), parser.code())
        .node(parser.ts_tree().root_node())
        .unwrap();
    assert_eq!(
        identity::candidate(owner.get(), root),
        Err("qualification candidate evidence differs from owner")
    );
    let file = index
        .facts()
        .owners()
        .find(|owner| matches!(owner.get(), Owner::File(_)))
        .unwrap();
    assert_eq!(identity::candidate(file.get(), root), Ok(()));
    assert_eq!(
        references.validate(documents[0], edited),
        Err("qualification reference evidence is not a document fragment")
    );
    assert_eq!(
        identity::evidence(Some(node), Some(edited)),
        Err("nondeterministic node evidence")
    );
    // The ID bucket must retain distinct contexts rather than overwrite one.
    references.insert(documents[0], edited);
    assert_eq!(references.validate(documents[0], node), Ok(()));
    assert_eq!(references.validate(documents[0], edited), Ok(()));
}

#[test]
fn inherited_512_construct_source_still_reaches_documentation() {
    use arbitrary::{Arbitrary, Unstructured};
    let nesting =
        crate::nested::Nesting::arbitrary(&mut Unstructured::new(&[0, 255, 1, 0])).unwrap();
    let source = nesting.render();
    assert_eq!(source.len(), 1050);
    let ast = Ast::parse(big_code_analysis::Source::from_bytes(LANG::Rust, source)).unwrap();
    assert!(!ast.as_tree_sitter().root_node().has_error());
    let (result, events) = observation::capture(|| check_ast(&ast));
    assert_eq!(result, Ok(Outcome::Checked));
    assert_eq!(operations(&events), [Event::Collection(Ok(()))]);
}

/// The producer mutation `fuzz/check_documentation_producers.py` is running, or
/// an empty name. The driver writes the case to a token file it deletes when the
/// run ends, so a variable left exported in a shell names no file, and an
/// ordinary `make fuzz-check` cannot be flipped into expecting the injected
/// failure, which would let a real producer regression of that shape pass.
fn producer_case() -> String {
    std::env::var_os("BCA_FUZZ_PRODUCER_TOKEN")
        .and_then(|token| std::fs::read_to_string(token).ok())
        .unwrap_or_default()
}

#[test]
fn producer_qualification_runtime_and_registry_controls() {
    let mutation = producer_case();
    for (name, class) in [
        ("cpp-candidate-qualification", "candidate-qualification"),
        ("cpp-reference-qualification", "reference-qualification"),
    ] {
        let bytes = std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("corpus/documentation")
                .join(name),
        )
        .unwrap();
        let input = Input::decode(&bytes).unwrap();
        let parser = AnyParser::parse(input.language, input.source.to_vec(), None, None).unwrap();
        let index = parser
            .documentation(&DocumentationContext::default(), &input.options)
            .unwrap();
        assert_eq!(index.documents().len(), 1);
        assert_eq!(index.associations().len(), 1);
        let candidate = class == "candidate-qualification";
        assert_eq!(
            index.associations().next().unwrap().get().owner_count(),
            if candidate { 2 } else { 1 }
        );
        let affected = mutation.starts_with(if candidate {
            "candidate-"
        } else {
            "reference-"
        });
        let expected = if affected && mutation.ends_with("root") {
            Err(if candidate {
                "qualification candidate evidence differs from owner"
            } else {
                "qualification reference evidence is not a document fragment"
            })
        } else {
            Ok(Outcome::Checked)
        };
        assert_eq!(exercise(&bytes), expected, "runtime {name} {mutation}");
        let registry = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            edge(class, Some(&index), parser.ts_tree());
        }));
        assert_eq!(registry.is_err(), affected, "registry {name} {mutation}");
        if let Err(panic) = registry {
            let message = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("");
            let expected = if mutation.ends_with("resolution") {
                "seed association resolution"
            } else if candidate {
                "candidate source evidence"
            } else {
                "reference source evidence"
            };
            assert!(
                message.contains(expected),
                "wrong registry rejection: {message}"
            );
        }
    }
}

#[test]
fn producer_second_collection_repeat_control() {
    let mutation = producer_case();
    let source = if mutation == "repeat-binding" || mutation == "repeat-scope" {
        b"/**audit*/\nexport function f() {}".as_slice()
    } else {
        b"/**audit*/\nint a, b;".as_slice()
    };
    let language = if mutation == "repeat-binding" || mutation == "repeat-scope" {
        LANG::Javascript
    } else {
        LANG::C
    };
    let parser = AnyParser::parse(language, source.to_vec(), None, None).unwrap();
    assert!(!parser.ts_tree().root_node().has_error());
    let first = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    assert_eq!(
        properties::check(&first, parser.ts_tree(), parser.code()),
        Ok(())
    );
    assert_eq!(text(&first).text(), "audit");
    if language == LANG::C {
        edge("shared", Some(&first), parser.ts_tree());
    } else {
        let association = first.associations().next().unwrap();
        assert_eq!(
            association.get().binding().unwrap().node().kind(),
            "export_statement"
        );
        assert_eq!(association.get().lexical_scope().node().kind(), "program");
    }
    let second = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let expected = match mutation.as_str() {
        "repeat-slot" => Err("nondeterministic slot fields"),
        "repeat-binding" | "repeat-scope" => Err("nondeterministic node evidence"),
        _ => Ok(()),
    };
    assert_eq!(
        properties::repeat(&first, &second),
        expected,
        "second collection {mutation}"
    );
}

#[test]
fn repeat_checks_nondefault_context_and_options() {
    let parser = AnyParser::parse(LANG::Rust, b"///audit\nfn f() {}".to_vec(), None, None).unwrap();
    let context = DocumentationContext::default().with_logical_filename("named.rs");
    let options = DocumentationOptions::default()
        .with_profile(Profile::Rust)
        .with_unbound_evidence(true)
        .with_directive_evidence(true);
    let first = parser.documentation(&context, &options).unwrap();
    for (context, options) in [
        (DocumentationContext::default(), options.clone()),
        (
            context.clone(),
            DocumentationOptions::default()
                .with_unbound_evidence(true)
                .with_directive_evidence(true),
        ),
        (
            context.clone(),
            options.clone().with_unbound_evidence(false),
        ),
        (
            context.clone(),
            options.clone().with_directive_evidence(false),
        ),
    ] {
        let second = parser.documentation(&context, &options).unwrap();
        assert_eq!(
            properties::repeat(&first, &second),
            Err("nondeterministic index context/options")
        );
    }
    let second = parser.documentation(&context, &options).unwrap();
    assert_eq!(properties::repeat(&first, &second), Ok(()));
}

/// `node_owners` may answer `PendingOwner` for an associated node owner only
/// for a recovered Doxygen candidate: under the Doxygen profile, at a node
/// with recovered syntax, whose owner has a `GrammarBoundary` candidate
/// qualification. The committed seed's recovered C++ candidate passes; the
/// same answer for the error-free JavaScript declarator of
/// `/**audit*/\nconst a = 1;\n` is rejected.
#[test]
fn a_pending_node_owner_is_accepted_only_for_a_recovered_doxygen_candidate() {
    let bytes = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("corpus/documentation/cpp-candidate-qualification"),
    )
    .unwrap();
    let input = Input::decode(&bytes).unwrap();
    let parser = AnyParser::parse(input.language, input.source.to_vec(), None, None).unwrap();
    let index = parser
        .documentation(&DocumentationContext::default(), &input.options)
        .unwrap();
    let association = index.associations().next().unwrap();
    // expected: `void f(int x = );` in `#if FLAG` is the recovered candidate,
    // owner 1 of the ambiguous reference; `void f(void);` is owner 0.
    let recovered = index.associated_owner(association, 0).unwrap();
    let Owner::Node(node) = recovered.get() else {
        panic!("a node owner")
    };
    assert_eq!(
        &index.source()[node.node().byte_range()],
        b"void f(int x = );"
    );
    assert!(matches!(
        index.node_owners(node.node()).map(Iterator::count),
        Err(OwnerError::PendingOwner)
    ));
    assert_eq!(
        properties::node_owner_answer(&index, recovered, Err(OwnerError::PendingOwner)),
        Ok(())
    );
    let other = index.associated_owner(association, 1).unwrap();
    assert_eq!(
        properties::node_owner_answer(&index, other, Err(OwnerError::PendingOwner)),
        Err("pending node owner is not a recovered Doxygen candidate")
    );
    let parser = AnyParser::parse(
        LANG::Javascript,
        b"/**audit*/\nconst a = 1;\n".to_vec(),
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
    let association = index.associations().next().unwrap();
    let declarator = index.associated_owner(association, 0).unwrap();
    assert!(
        matches!(declarator.get(), Owner::Node(node) if node.node().kind() == "variable_declarator")
    );
    assert_eq!(
        properties::node_owner_answer(&index, declarator, Ok(true)),
        Ok(())
    );
    assert_eq!(
        properties::node_owner_answer(&index, declarator, Err(OwnerError::PendingOwner)),
        Err("pending node owner is not a recovered Doxygen candidate")
    );
}

/// A documented JavaScript declaration's owner is its first declarator, and
/// the declarator's node answers `node_owners` with that owner. The header
/// tags are the version-one table's JavaScript (7) and Mozjs (8), default
/// profile.
#[test]
fn jsdoc_declarator_owner_answers_for_its_node() {
    for tag in [7, 8] {
        let bytes = [&[tag, 0, 0][..], b"/**audit*/\nconst a = 1;\n"].concat();
        let (result, events) = observation::capture(|| exercise(&bytes));
        assert_eq!(result, Ok(Outcome::Checked), "tag {tag}");
        // expected: the owner pass queries both owners, the file and `a = 1`
        // (of two, the selector `/` picks both), and asks the declarator's
        // node for its owners, the one owner with an association: 2 owner
        // queries, and one node-owner query more than the node pass's 4.
        let queries = [Event::OwnerQuery, Event::NodeOwners]
            .map(|kind| events.iter().filter(|event| **event == kind).count());
        assert_eq!(queries, [2, 5], "tag {tag}");
    }
}
