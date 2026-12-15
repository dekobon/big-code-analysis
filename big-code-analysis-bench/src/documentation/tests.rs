use super::*;
use big_code_analysis_ast::LANG;
use big_code_analysis_ast::documentation::*;

#[test]
fn recovery_and_conditional_semantics_reject_shape_preserving_substitutions() {
    for key in ["recovery-depth", "conditional-depth"] {
        let probe = REGISTRY.iter().find(|p| p.key() == key).unwrap();
        for size in [4, 32] {
            let source = String::from_utf8(probe.source(size).unwrap()).unwrap();
            for replacement in ["wrong", "@file", "@fn absent"] {
                let changed = source.replace("audit", replacement);
                let parsed = Parsed::Ordinary(
                    big_code_analysis::Ast::parse(big_code_analysis::Source::new(
                        probe.language,
                        changed.as_bytes(),
                    ))
                    .unwrap(),
                );
                let index = parsed.collect(probe).unwrap();
                let nodes = parsed.nodes();
                let count = |kind| nodes.iter().filter(|(n, _)| n.kind() == kind).count();
                // Pin the original weaker conditions before requiring the new
                // text/attachment oracle to reject each counterexample.
                assert_eq!(
                    parsed.tree().root_node().has_error(),
                    key == "recovery-depth"
                );
                assert_eq!(count("struct_specifier"), size);
                if key == "recovery-depth" {
                    assert_eq!(count("field_declaration"), size + 31);
                    assert!(
                        nodes
                            .iter()
                            .any(|(n, depth)| n.kind() == "field_declaration_list"
                                && n.has_error()
                                && n.child_count() >= 64
                                && *depth >= size)
                    );
                    assert_eq!(index.documents().len(), 32);
                } else {
                    assert_eq!(count("preproc_if"), size);
                    assert_eq!(index.documents().len(), 1);
                }
                let Err(error) = Prepared::new(probe, size, &parsed, &index) else {
                    panic!("accepted {key}/{size}/{replacement}")
                };
                let expected = match replacement {
                    "wrong" => "exact source piece range/bytes",
                    "@file" if key == "recovery-depth" => "combined fixture binding/scope identity",
                    "@fn absent" if key == "conditional-depth" => "direct attachment must have Q=0",
                    _ => "combined fixture resolution/owner count",
                };
                assert_eq!(error.0, expected, "{key}/{size}/{replacement}");
            }
        }
    }
}

#[test]
fn original_registry_ids_sizes_and_options_are_preserved() {
    // expected: 138 walk probes and 3 `vcs/*` probes, then the two
    // `loc/python-init-commented-params*` probes (#1654).
    assert_eq!(
        crate::shapes::PROBES.len() + crate::vcs::VCS_PROBES.len(),
        143
    );
    let expected = [
        "documentation/cold/depth",
        "documentation/cold/width",
        "documentation/cold/fragments",
        "documentation/cold/single-line-lua",
        "documentation/cold/single-line-jsdoc",
        "documentation/cold/c-slots",
        "documentation/cold/wide-error",
        "documentation/cold/missing",
        "documentation/cold/names",
        "documentation/secondary/single-line-php",
        "documentation/secondary/single-line-ruby",
        "documentation/secondary/single-line-doxygen",
        "documentation/secondary/text-fixed-fanout",
        "documentation/secondary/fanout-fixed-text",
        "documentation/secondary/visible-declarator-depth",
        "documentation/secondary/ruby-modifiers",
        "documentation/secondary/java-undocumented",
        "documentation/secondary/pending-scope",
        "documentation/prepared/owner",
        "documentation/prepared/late-map",
        "documentation/prepared/retained",
        "documentation/prepared/late-owner",
        "documentation/ranges/cold",
        "documentation/remediation/inline-spans",
        "documentation/remediation/gathered-disposition",
        "documentation/remediation/complex-signatures",
        "documentation/remediation/order-multiple-chunks",
        "documentation/remediation/text-budget-boundary",
        "documentation/remediation/go-fold",
        "documentation/remediation/ruby-fold",
        "documentation/remediation/multiline-adjacent-ranges",
    ];
    assert_eq!(
        REGISTRY[..31].iter().map(|p| p.id).collect::<Vec<_>>(),
        expected
    );
    for (at, probe) in REGISTRY[..31].iter().enumerate() {
        assert_eq!(
            probe.sizes,
            if at < 23 {
                [256, 512, 1024]
            } else {
                [1024, 2048, 4096]
            }
        );
        let options = probe.options();
        assert_eq!(options.profile(), None);
        assert!(!options.unbound_evidence() && !options.directive_evidence());
    }
    // expected: 27 added probes, then `qualifications/pair-document`, then
    // the three diagonal probes, then `remediation/doxygen-trailing-members`.
    assert_eq!(REGISTRY.len() - 31, 32);
}

#[test]
#[allow(clippy::too_many_lines)] // One pinned key per fixture.
fn every_fixture_keeps_its_registry_key() {
    use fixtures::{AdditionalFixture as A, Fixture, OriginalFixture as O, RustFixture as R};
    // expected: generated by running `Fixture::as_str` at 989cde1e, one row
    // per fixture in declaration order. The keys of the first 46 registry
    // entries are hashed by
    // `infrastructure_registry_preserves_every_original_cell_and_policy`.
    let expected = [
        (Fixture::Original(O::Depth), "depth"),
        (Fixture::Original(O::Width), "width"),
        (Fixture::Original(O::Fragments), "fragments"),
        (Fixture::Original(O::SingleLineLua), "single-line-lua"),
        (Fixture::Original(O::SingleLineJsdoc), "single-line-jsdoc"),
        (Fixture::Original(O::CSlots), "c-slots"),
        (Fixture::Original(O::WideError), "wide-error"),
        (Fixture::Original(O::Missing), "missing"),
        (Fixture::Original(O::Names), "names"),
        (Fixture::Original(O::SingleLinePhp), "single-line-php"),
        (Fixture::Original(O::SingleLineRuby), "single-line-ruby"),
        (
            Fixture::Original(O::SingleLineDoxygen),
            "single-line-doxygen",
        ),
        (Fixture::Original(O::TextFixedFanout), "text-fixed-fanout"),
        (Fixture::Original(O::FanoutFixedText), "fanout-fixed-text"),
        (
            Fixture::Original(O::VisibleDeclaratorDepth),
            "visible-declarator-depth",
        ),
        (Fixture::Original(O::RubyModifiers), "ruby-modifiers"),
        (Fixture::Original(O::JavaUndocumented), "java-undocumented"),
        (Fixture::Original(O::PendingScope), "pending-scope"),
        (Fixture::Additional(A::Prepared), "prepared"),
        (Fixture::Additional(A::Ranges), "ranges"),
        (Fixture::Additional(A::InlineSpans), "inline-spans"),
        (
            Fixture::Additional(A::GatheredDisposition),
            "gathered-disposition",
        ),
        (
            Fixture::Additional(A::ComplexSignatures),
            "complex-signatures",
        ),
        (
            Fixture::Additional(A::TextBudgetBoundary),
            "text-budget-boundary",
        ),
        (Fixture::Additional(A::GoFold), "go-fold"),
        (Fixture::Additional(A::RubyFold), "ruby-fold"),
        (
            Fixture::Additional(A::MultilineAdjacentRanges),
            "multiline-adjacent-ranges",
        ),
        (
            Fixture::Additional(A::QualifiedCandidates),
            "qualified-candidates",
        ),
        (
            Fixture::Additional(A::QualifiedReferences),
            "qualified-references",
        ),
        (
            Fixture::Additional(A::QualifiedUnrelated),
            "qualified-unrelated",
        ),
        (Fixture::Additional(A::QualifiedPairs), "qualified-pairs"),
        (Fixture::Additional(A::PendingAncestry), "pending-ancestry"),
        (Fixture::Additional(A::PendingLate), "pending-late"),
        (Fixture::Additional(A::WideDepth), "wide-depth"),
        (Fixture::Additional(A::RecoveryDepth), "recovery-depth"),
        (Fixture::Additional(A::CommentRunDepth), "comment-run-depth"),
        (
            Fixture::Additional(A::ConditionalDepth),
            "conditional-depth",
        ),
        (Fixture::Additional(A::NoMatchingTarget), "missing-name"),
        (Fixture::Additional(A::Rejected), "rejected"),
        (Fixture::Additional(A::Directives), "directives"),
        (
            Fixture::Additional(A::TrailingEnumerators),
            "trailing-enumerators",
        ),
        (
            Fixture::Additional(A::ReferenceDiagonal),
            "reference-diagonal",
        ),
        (
            Fixture::Additional(A::TemplateSlotsDiagonal),
            "template-slots-diagonal",
        ),
        (
            Fixture::Additional(A::ModifierSlotsDiagonal),
            "modifier-slots-diagonal",
        ),
        (
            Fixture::Additional(A::TrailingMembersAfterComma),
            "trailing-members-after-comma",
        ),
        (Fixture::Rust(R::Mixed), "rust-mixed"),
        (Fixture::Rust(R::Cooked), "rust-cooked"),
        (Fixture::Rust(R::Raw), "rust-raw"),
        (Fixture::Rust(R::AttributeWidth), "rust-attribute-width"),
        (Fixture::Rust(R::AttributeDepth), "rust-attribute-depth"),
        (
            Fixture::Rust(R::AttributeDepthWidth),
            "rust-attribute-depth-width",
        ),
        (
            Fixture::Rust(R::EscapesContiguous),
            "rust-escapes-contiguous",
        ),
        (Fixture::Rust(R::EscapesSplit), "rust-escapes-split"),
    ];
    // expected: one row per fixture, 53 in all, each with its own key.
    assert_eq!(expected.len(), 53);
    for (at, (fixture, key)) in expected.iter().enumerate() {
        assert_eq!(fixture.as_str(), *key, "{fixture:?}");
        assert!(
            expected[..at]
                .iter()
                .all(|(other, other_key)| other != fixture && other_key != key),
            "{fixture:?} or {key} pinned twice"
        );
        assert!(
            REGISTRY.iter().any(|probe| probe.fixture == *fixture),
            "{fixture:?} is not registered"
        );
    }
    for probe in REGISTRY {
        assert!(
            expected
                .iter()
                .any(|(fixture, _)| *fixture == probe.fixture),
            "{}",
            probe.id
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)] // One declared growth contract per registered fixture.
fn declared_growth_axes_match_full_size_input_and_output_counts() {
    for probe in REGISTRY {
        let counts: Vec<_> = probe
            .sizes
            .into_iter()
            .map(|size| {
                let parsed = Parsed::new(probe, size).unwrap();
                let index = parsed.collect(probe).unwrap();
                Prepared::new(probe, size, &parsed, &index)
                    .unwrap_or_else(|e| panic!("{} size {size}: {e}", probe.id))
                    .counts()
            })
            .collect();
        for (pair, sizes) in counts.windows(2).zip(probe.sizes.windows(2)) {
            if probe.class == StatisticClass::FixedOutputRatio
                || probe.class == StatisticClass::LogMapRatio
            {
                // expected: every fixed-output query yields at least one
                // record, except the last document's of `qualified-unrelated`,
                // whose qualifications are all candidate records.
                let unrelated_document = probe.key() == "qualified-unrelated"
                    && probe.operation == fixtures::Operation::DocumentQualifications;
                assert_eq!(
                    pair[0].query_output == 0,
                    unrelated_document,
                    "{}",
                    probe.id
                );
                assert_eq!(pair[0].query_output, pair[1].query_output, "{}", probe.id);
            }
            if matches!(
                probe.key(),
                "width"
                    | "qualified-unrelated"
                    | "qualified-candidates"
                    | "qualified-references"
                    | "qualified-pairs"
                    | "trailing-enumerators"
                    | "reference-diagonal"
                    | "trailing-members-after-comma"
            ) {
                assert_eq!(
                    pair[0].depth, pair[1].depth,
                    "{}: fixed lexical depth",
                    probe.id
                );
            }
            if matches!(
                probe.key(),
                "wide-depth"
                    | "pending-ancestry"
                    | "pending-late"
                    | "conditional-depth"
                    | "recovery-depth"
                    | "template-slots-diagonal"
                    | "modifier-slots-diagonal"
            ) {
                assert!(
                    pair[1].depth >= pair[0].depth + sizes[0],
                    "{}: growing lexical depth",
                    probe.id
                );
            }
            match probe.key() {
                "qualified-candidates" | "qualified-unrelated" | "qualified-pairs" => {
                    assert_eq!(pair[1].qualifications, pair[0].qualifications * 2);
                    assert_eq!(pair[1].edges, pair[0].edges * 2);
                }
                "qualified-references" => {
                    // expected: the two conditional candidates have one
                    // record each, however many documents reach them.
                    assert_eq!(pair[0].qualifications, 2);
                    assert_eq!(pair[1].qualifications, 2);
                    assert_eq!(pair[1].edges, pair[1].documents * 2);
                }
                "wide-depth" => {
                    assert_eq!(pair[0].width, pair[1].width);
                    assert_eq!(pair[0].documents, 32);
                    assert_eq!(pair[1].documents, 32);
                }
                "reference-diagonal" => {
                    // expected: n references, each a document whose
                    // association lists the same n candidates, so E = n * n
                    // logical edges (four times as many per doubling), while
                    // each candidate has one record however many references
                    // reach it, so Q = n.
                    for (counts, &n) in pair.iter().zip(sizes) {
                        assert_eq!(counts.documents, n, "{}", probe.id);
                        assert_eq!(counts.edges, n * n, "{}", probe.id);
                        assert_eq!(counts.qualifications, n, "{}", probe.id);
                    }
                }
                "trailing-members-after-comma" => {
                    // expected: one `enumerator_list` of 35 enumerators, k
                    // `/**/` comments, k `///<x` rows, 34 commas and two
                    // braces (2k + 71 children, the widest node); one
                    // document and one owner edge per row, no qualification.
                    for (counts, &k) in pair.iter().zip(sizes) {
                        assert_eq!(counts.width, 2 * k + 71, "{}", probe.id);
                        assert_eq!(
                            (counts.documents, counts.edges, counts.qualifications),
                            (k, k, 0),
                            "{}",
                            probe.id
                        );
                    }
                }
                "template-slots-diagonal" | "modifier-slots-diagonal" => {
                    // expected: n wrappers over one declaration of n slots,
                    // and no document. C++: the innermost of n nested
                    // template_declarations is at depth n and its
                    // `typename T` identifier at n + 3; the declaration holds
                    // `int`, n names, n - 1 commas and `;` (2n + 1). Ruby:
                    // the innermost if_modifier is at depth n + 2 (under
                    // program, class and body), and a symbol of its call's
                    // argument list at n + 5; the list holds n symbols and
                    // n - 1 commas (2n - 1).
                    let cpp = probe.key() == "template-slots-diagonal";
                    for (counts, &n) in pair.iter().zip(sizes) {
                        let (depth, width) = if cpp {
                            (n + 3, 2 * n + 1)
                        } else {
                            (n + 5, 2 * n - 1)
                        };
                        assert_eq!((counts.depth, counts.width), (depth, width), "{}", probe.id);
                        assert_eq!(
                            (counts.documents, counts.edges, counts.qualifications),
                            (0, 0, 0),
                            "{}",
                            probe.id
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)] // One exact work contract per prepared operation.
fn prepared_query_counters_charge_only_declared_output() {
    use fixtures::Operation;
    for size in [32, 64, 128] {
        for probe in REGISTRY.iter().filter(|p| {
            !matches!(
                p.operation,
                Operation::Collect | Operation::Render | Operation::EvidencePair
            )
        }) {
            let parsed = Parsed::new(probe, size).unwrap();
            let index = parsed.collect(probe).unwrap();
            let prepared = Prepared::new(probe, size, &parsed, &index).unwrap();
            let before = observations();
            prepared.execute().unwrap();
            let after = observations();
            assert_eq!(after.renders - before.renders, 0, "{}", probe.id);
            assert_eq!(after.copy_chunks - before.copy_chunks, 0, "{}", probe.id);
            assert_eq!(after.visits - before.visits, 0, "{}", probe.id);
            assert_eq!(
                after.carrier_children - before.carrier_children,
                0,
                "{}",
                probe.id
            );
            assert_eq!(
                after.attribute_children - before.attribute_children,
                0,
                "{}",
                probe.id
            );
            assert_eq!(
                after.decoded_units - before.decoded_units,
                0,
                "{}",
                probe.id
            );
            assert_eq!(after.piece_copies - before.piece_copies, 0, "{}", probe.id);
            assert_eq!(
                after.projection_visits - before.projection_visits,
                0,
                "{}",
                probe.id
            );
            assert_eq!(after.memo_probes - before.memo_probes, 0, "{}", probe.id);
            assert_eq!(
                after.fold_slot_probes - before.fold_slot_probes,
                0,
                "{}",
                probe.id
            );
            assert_eq!(
                after.sibling_slot_probes - before.sibling_slot_probes,
                0,
                "{}",
                probe.id
            );
            match probe.operation {
                Operation::Owner => {
                    assert_eq!(after.association_reads - before.association_reads, 1);
                    assert_eq!(after.identity_probes - before.identity_probes, 1);
                }
                Operation::OwnerQualifications | Operation::DocumentQualifications => {
                    // expected: the one record read, except the last document
                    // of `qualified-unrelated`, which has no reference record.
                    let read = usize::from(
                        probe.operation == Operation::OwnerQualifications
                            || probe.key() == "qualified-pairs",
                    );
                    assert_eq!(
                        after.qualification_reads - before.qualification_reads,
                        read,
                        "{}",
                        probe.id
                    );
                    assert_eq!(after.association_reads - before.association_reads, 0);
                }
                Operation::Pending => {
                    // Two records plus one exhausted-scope read per populated
                    // ancestor, and the final None read; the query starts at leaf.
                    let expected = if probe.key() == "pending-ancestry" {
                        3 * size + 1
                    } else {
                        4
                    };
                    assert_eq!(
                        after.assessment_scope_reads - before.assessment_scope_reads,
                        expected,
                        "{}",
                        probe.id
                    );
                }
                Operation::Map => {
                    assert_eq!(after.map_runs_visited - before.map_runs_visited, 1);
                    // Rust's slice partition_point uses floor(log2(S)) + 2
                    // comparisons for this non-power-of-two S=2n-1 ladder.
                    assert_eq!(
                        after.map_searches - before.map_searches,
                        (2 * size - 1).ilog2() as usize + 2
                    );
                }
                Operation::MapPieces => {
                    assert_eq!(after.map_runs_visited - before.map_runs_visited, 1);
                    // expected: partition_point on S=n (power of two) makes log2(n)+1 comparisons.
                    assert_eq!(
                        after.map_searches - before.map_searches,
                        size.ilog2() as usize + 1
                    );
                }
                Operation::Retained => {
                    assert_eq!(after.association_reads - before.association_reads, 0);
                    assert_eq!(after.map_runs_visited - before.map_runs_visited, 0);
                }
                _ => unreachable!(),
            }
        }
    }
}

#[test]
fn added_collection_axes_charge_actual_visits_and_qualification_memberships() {
    for size in [32, 64, 128] {
        for probe in &REGISTRY[31..] {
            let parsed = Parsed::new(probe, size).unwrap();
            let nodes = parsed.nodes().len();
            let before = observations();
            let index = parsed.collect(probe).unwrap();
            let after = observations();
            assert_eq!(after.visits - before.visits, nodes, "{}", probe.id);
            assert_eq!(
                after.child_batches - before.child_batches,
                nodes,
                "{}",
                probe.id
            );
            assert_eq!(
                after.target_classifications - before.target_classifications,
                nodes - 1,
                "{}",
                probe.id
            );
            assert_eq!(
                after.target_computations - before.target_computations,
                nodes - 1,
                "{}",
                probe.id
            );
            if probe.key().starts_with("qualified-") || probe.key() == "reference-diagonal" {
                // expected: (candidate records, reference records). A
                // candidate has one record however many references reach it,
                // so the diagonal's n candidates have n for its n references;
                // only a pair's reference, inside its conditional, has one.
                let (candidates, references) = match probe.key() {
                    "qualified-references" => (2, 0),
                    "qualified-pairs" => (size, size),
                    _ => (size, 0),
                };
                // expected: a candidate record is filed on its owner and its
                // owner's node, a reference record on its document.
                assert_eq!(
                    after.qualification_memberships - before.qualification_memberships,
                    2 * candidates + references,
                    "{}",
                    probe.id
                );
                assert_eq!(index.qualifications().len(), candidates + references);
                if probe.key() == "qualified-candidates" {
                    // Per candidate: name key 3, one signature scan 12, and
                    // the hash/copy of void\0f\0(\0), as (void) keys as (), 20.
                    // Repeated keys compare 11 bytes; the single `f` reference
                    // scans/hashes/compares 4 bytes.
                    assert_eq!(after.name_bytes - before.name_bytes, 46 * size - 7);
                    assert_eq!(after.key_bytes_stored - before.key_bytes_stored, 11);
                    assert_eq!(after.name_candidates - before.name_candidates, 2 * size - 1);
                }
            }
        }
    }
}

#[test]
fn preserved_scope_folds_and_field_axes_charge_search_work() {
    for size in [32, 64, 128] {
        for (key, slots) in [
            ("go-fold", 4 * (size / 16) + 5),
            ("ruby-fold", 4 * (size / 16) - 1),
        ] {
            let probe = REGISTRY.iter().find(|p| p.key() == key).unwrap();
            let parsed = Parsed::new(probe, size).unwrap();
            let before = observations();
            let index = parsed.collect(probe).unwrap();
            assert_eq!(
                observations().fold_slot_probes - before.fold_slot_probes,
                slots,
                "{key}"
            );
            assert_eq!(index.documents().len(), usize::from(key == "ruby-fold"));
        }
        let probe = REGISTRY
            .iter()
            .find(|p| p.key() == "java-undocumented")
            .unwrap();
        let parsed = Parsed::new(probe, size).unwrap();
        let before = observations();
        let index = parsed.collect(probe).unwrap();
        assert_eq!(
            observations().memo_probes - before.memo_probes,
            parsed.nodes().len() - 1
        );
        assert_eq!(observations().field_lookups - before.field_lookups, 0);
        assert_eq!(index.facts().owners().len(), size + 2);
        let probe = REGISTRY
            .iter()
            .find(|p| p.key() == "visible-declarator-depth")
            .unwrap();
        let parsed = Parsed::new(probe, size).unwrap();
        let before = observations();
        let index = parsed.collect(probe).unwrap();
        // Four children per visible array declarator, three on the declaration.
        assert_eq!(
            observations().field_requests - before.field_requests,
            4 * size + 3
        );
        assert_eq!(index.documents().len(), 1);
    }
}

#[test]
fn documented_wide_batch_slot_search_is_independent_of_lexical_depth() {
    let probe = REGISTRY.iter().find(|p| p.key() == "wide-depth").unwrap();
    let mut expected = None;
    for depth in [32, 64, 128] {
        let parsed = Parsed::new(probe, depth).unwrap();
        let before = observations();
        let index = parsed.collect(probe).unwrap();
        let reads = observations().sibling_slot_probes - before.sibling_slot_probes;
        assert_eq!(index.documents().len(), 32);
        assert!(
            reads > 0,
            "wide documented parent must exercise recorded sibling slots"
        );
        if let Some(expected) = expected {
            assert_eq!(reads, expected);
        } else {
            expected = Some(reads);
        }
    }
}

#[test]
fn fresh_render_axes_build_once_and_fanout_keeps_one_text() {
    for size in [32, 64, 128] {
        for probe in REGISTRY
            .iter()
            .filter(|p| p.operation == fixtures::Operation::Render)
        {
            let parsed = Parsed::new(probe, size).unwrap();
            let index = parsed.collect(probe).unwrap();
            let prepared = Prepared::new(probe, size, &parsed, &index).unwrap();
            let before = observations();
            prepared.execute().unwrap();
            let after = observations();
            assert_eq!(after.renders - before.renders, 1);
            assert_eq!(
                after.copy_chunks - before.copy_chunks,
                if probe.key() == "prepared" {
                    2 * size - 1
                } else {
                    1
                }
            );
            assert_eq!(
                after.intersection_searches - before.intersection_searches,
                0
            );
            assert_eq!(after.visits - before.visits, 0);
            assert_eq!(index.documents().len(), 1);
            assert_eq!(
                index.associations().next().unwrap().get().owner_count(),
                if probe.language == LANG::C { 2 } else { 1 }
            );
        }
    }
}

#[test]
fn large_fresh_render_preserves_bounded_copy_work() {
    let probe = REGISTRY
        .iter()
        .find(|p| p.id == "documentation/render/bytes")
        .unwrap();
    for size in probe.sizes {
        let parsed = Parsed::new(probe, size).unwrap();
        let index = parsed.collect(probe).unwrap();
        let prepared = Prepared::new(probe, size, &parsed, &index).unwrap();
        let before = observations();
        prepared.execute().unwrap();
        let after = observations();
        assert_eq!(after.renders - before.renders, 1);
        assert_eq!(
            after.copy_chunks - before.copy_chunks,
            (6 * size - 1).div_ceil(16 * 1024)
        );
        assert_eq!(prepared.counts().rendered_bytes, 6 * size - 1);
        assert_eq!(prepared.counts().map_segments, 1);
        assert_eq!(prepared.counts().edges, 2);
    }
}

#[test]
fn evidence_pair_executes_both_off_and_on_collections() {
    use big_code_analysis_ast::documentation::streaming::{markers, positional};

    for probe in REGISTRY
        .iter()
        .filter(|p| p.operation == fixtures::Operation::EvidencePair)
    {
        let parsed = Parsed::new(probe, 32).unwrap();
        let index = parsed.collect(probe).unwrap();
        let prepared = Prepared::new(probe, 32, &parsed, &index).unwrap();
        let before = observations();
        let marker_evidence = markers::evidence_built::observed();
        let positional_evidence = positional::evidence_built::observed();
        prepared.execute().unwrap();
        let after = observations();
        assert_eq!(after.visits - before.visits, 2 * parsed.nodes().len());
        assert_eq!(
            after.child_batches - before.child_batches,
            2 * parsed.nodes().len()
        );
        assert_eq!(
            after.renders - before.renders,
            if probe.key() == "rejected" { 2 } else { 0 }
        );
        // Off/on materializes one selected Java member plus all 32 members,
        // or zero Go directives plus all 32 directives.
        assert_eq!(
            markers::evidence_built::observed() - marker_evidence,
            if probe.key() == "rejected" { 33 } else { 0 }
        );
        assert_eq!(
            positional::evidence_built::observed() - positional_evidence,
            if probe.key() == "directives" { 32 } else { 0 }
        );
    }
}

#[test]
fn new_generated_names_keep_affine_bytes() {
    for key in ["qualified-unrelated", "qualified-pairs", "missing-name"] {
        let probe = REGISTRY.iter().find(|p| p.key() == key).unwrap();
        let [a, b, c] = probe.sizes.map(|size| probe.source(size).unwrap().len());
        assert_eq!(c - b, 2 * (b - a), "{key}");
    }
}

#[test]
fn unmatched_reference_retains_distinct_keys_without_owner_edges() {
    let probe = REGISTRY.iter().find(|p| p.key() == "missing-name").unwrap();
    for size in [32, 64, 128] {
        let parsed = Parsed::new(probe, size).unwrap();
        let before = observations();
        let index = parsed.collect(probe).unwrap();
        let after = observations();
        // Each fixed-width f00000000 name stores nine bytes; its normalized
        // void\0f00000000\0(\0) signature, (void) keying as (), stores 18,
        // regardless of bucket collisions.
        assert_eq!(after.key_bytes_stored - before.key_bytes_stored, 27 * size);
        assert_eq!(index.associations().len(), 1);
        let association = index.associations().next().unwrap();
        assert_eq!(
            association.get().resolution(),
            Resolution::Unresolved(UnresolvedReason::NoMatchingTarget)
        );
        assert_eq!(association.get().owner_count(), 0);
    }
}

#[test]
fn candidate_reference_overlap_and_unknown_signature_controls_are_distinct() {
    for (source, subject, reasons) in [
        (
            "#if FLAG\nvoid f(int x = );\n#endif\nvoid f(void);\n/**@fn f*/",
            QualificationSubject::Candidate,
            vec![
                UnresolvedReason::Conditional,
                UnresolvedReason::GrammarBoundary,
            ],
        ),
        (
            "void f(void);\n#if FLAG\n/**@fn f*/\n#endif",
            QualificationSubject::Reference,
            vec![UnresolvedReason::Conditional],
        ),
    ] {
        let ast = big_code_analysis::Ast::parse(big_code_analysis::Source::new(
            LANG::Cpp,
            source.as_bytes(),
        ))
        .unwrap();
        let index = collect(
            ast.language(),
            ast.as_tree_sitter(),
            ast.source(),
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
        let qualifications: Vec<_> = index.qualifications().collect();
        assert_eq!(
            qualifications
                .iter()
                .map(|q| q.get().reason())
                .collect::<Vec<_>>(),
            reasons
        );
        for q in qualifications {
            assert_eq!(q.get().subject(), subject);
            assert_eq!(
                index.qualified_owner(q).unwrap().is_some(),
                subject == QualificationSubject::Candidate
            );
            assert_eq!(
                index.qualified_document(q).unwrap(),
                (subject == QualificationSubject::Reference)
                    .then(|| index.documents().next().unwrap())
            );
        }
    }
    let ast = big_code_analysis::Ast::parse(big_code_analysis::Source::new(
        LANG::Cpp,
        b"void f(int x[2]);\n/**@fn void absent(int x[2])*/",
    ))
    .unwrap();
    let index = collect(
        ast.language(),
        ast.as_tree_sitter(),
        ast.source(),
        &DocumentationContext::default(),
        &DocumentationOptions::default(),
    )
    .unwrap();
    assert_eq!(index.documents().len(), 1);
    assert_eq!(index.associations().len(), 0);
    assert!(
        index
            .assessments()
            .any(|a| a.get().axis() == AssessmentAxis::Owner)
    );
}

#[test]
fn semantic_validation_rejects_a_fixture_with_its_measured_axis_removed() {
    let probe = REGISTRY.iter().find(|p| p.key() == "width").unwrap();
    let parsed = Parsed::new(probe, 32).unwrap();
    let index = parsed.collect(probe).unwrap();
    assert!(Prepared::new(probe, 64, &parsed, &index).is_err());
    let probe = REGISTRY
        .iter()
        .find(|p| p.key() == "qualified-candidates")
        .unwrap();
    let parsed = Parsed::new(probe, 32).unwrap();
    let index = parsed.collect(probe).unwrap();
    assert!(Prepared::new(probe, 64, &parsed, &index).is_err());
}

#[test]
fn diagonal_probes_preserve_their_registry_positions_and_large_ladders() {
    // expected: appended after entry 58, in this order, each a collection on
    // [1024, 2048, 4096], where the wrapper copy fails the bound.
    let expected = [
        ("qualifications/diagonal", "reference-diagonal", LANG::Cpp),
        (
            "structure/template-slots-diagonal",
            "template-slots-diagonal",
            LANG::Cpp,
        ),
        (
            "structure/modifier-slots-diagonal",
            "modifier-slots-diagonal",
            LANG::Ruby,
        ),
    ];
    for (probe, (id, key, language)) in REGISTRY[59..62].iter().zip(expected) {
        assert_eq!(probe.id, format!("documentation/{id}"));
        assert_eq!(probe.key(), key);
        assert_eq!(probe.language, language);
        assert_eq!(probe.sizes, [1024, 2048, 4096], "{id}");
        assert_eq!(probe.operation, fixtures::Operation::Collect, "{id}");
        assert_eq!(probe.class, StatisticClass::Exponent, "{id}");
        assert_eq!(probe.bound, 1.50, "{id}");
    }
}

#[test]
fn trailing_members_probe_is_the_last_collection_on_the_model_ladder() {
    // expected: appended after the diagonal probes; every field but its id,
    // fixture and dimensions is the one of `doxygen-trailing-enumerators`.
    let model = REGISTRY
        .iter()
        .find(|p| p.id == "documentation/remediation/doxygen-trailing-enumerators")
        .unwrap();
    assert_eq!(REGISTRY.len(), 63);
    let probe = REGISTRY[62];
    assert_eq!(
        probe.id,
        "documentation/remediation/doxygen-trailing-members"
    );
    assert_eq!(probe.key(), "trailing-members-after-comma");
    assert_eq!(
        probe.dimensions,
        "grow k trailing ///< members after one comma beside k comments; D=k, one enum"
    );
    assert_eq!(probe.language, model.language);
    assert_eq!(probe.sizes, model.sizes);
    assert_eq!(probe.operation, model.operation);
    assert_eq!(probe.class, model.class);
    assert_eq!(probe.bound, model.bound);
    assert_eq!(probe.timing, model.timing);
    assert_eq!(probe.policy, model.policy);
    let options = |probe: &SourceProbe| {
        let options = probe.options();
        (
            options.profile(),
            options.unbound_evidence(),
            options.directive_evidence(),
        )
    };
    assert_eq!(options(&probe), options(model));
}

#[test]
fn trailing_members_validation_rejects_a_rung_without_its_shape() {
    let probe = REGISTRY
        .iter()
        .find(|p| p.key() == "trailing-members-after-comma")
        .unwrap();
    let parsed = Parsed::new(probe, 32).unwrap();
    let index = parsed.collect(probe).unwrap();
    Prepared::new(probe, 32, &parsed, &index).unwrap();
    let error = Prepared::new(probe, 64, &parsed, &index).err().unwrap();
    assert_eq!(error.0, "trailing members comments");
    // The same counts with the rows after `B,` (so they document `B`), and
    // with every other row spelling `y`.
    for (source, expected) in [
        (
            format!(
                "enum E {{ {}, X, {}A, B, {}C }};",
                (0..31)
                    .map(|at| format!("P{at}"))
                    .collect::<Vec<_>>()
                    .join(", "),
                "/**/ ".repeat(32),
                "///<x\n".repeat(32)
            ),
            "a trailing member documents the enumerator before its comma",
        ),
        (
            format!(
                "enum E {{ {}, X, {}A, {}B }};",
                (0..32)
                    .map(|at| format!("P{at}"))
                    .collect::<Vec<_>>()
                    .join(", "),
                "/**/ ".repeat(32),
                "///<x\n///<y\n".repeat(16)
            ),
            "trailing members document text",
        ),
        // The same comments before `P0`, where the search for the comma's
        // enumerator never walks over them.
        (
            format!(
                "enum E {{ {}{}, X, A, {}B }};",
                "/**/ ".repeat(32),
                (0..32)
                    .map(|at| format!("P{at}"))
                    .collect::<Vec<_>>()
                    .join(", "),
                "///<x\n".repeat(32)
            ),
            "trailing members comments stand between `X,` and `A`",
        ),
    ] {
        let parsed = Parsed::Ordinary(
            big_code_analysis::Ast::parse(big_code_analysis::Source::new(
                probe.language,
                source.as_bytes(),
            ))
            .unwrap(),
        );
        assert!(!parsed.tree().root_node().has_error(), "{source}");
        let index = parsed.collect(probe).unwrap();
        let error = Prepared::new(probe, 32, &parsed, &index).err().unwrap();
        assert_eq!(error.0, expected, "{source}");
    }
}

#[test]
fn diagonal_validation_rejects_a_rung_with_either_factor_wrong() {
    for (key, expected) in [
        ("reference-diagonal", "diagonal D/A counts"),
        ("template-slots-diagonal", "diagonal wrapper depth"),
        ("modifier-slots-diagonal", "diagonal wrapper depth"),
    ] {
        let probe = REGISTRY.iter().find(|p| p.key() == key).unwrap();
        let parsed = Parsed::new(probe, 32).unwrap();
        let index = parsed.collect(probe).unwrap();
        Prepared::new(probe, 32, &parsed, &index).unwrap();
        let error = Prepared::new(probe, 64, &parsed, &index).err().unwrap();
        assert_eq!(error.0, expected, "{key}");
    }
    // One factor grown without the other: 32 references to 64 candidates,
    // and 32 wrappers over 64 slots in each language.
    for (key, source, expected) in [
        (
            "reference-diagonal",
            format!(
                "#if FLAG\n{}#endif\n{}",
                "void f(int a);\n".repeat(64),
                "/**@fn f*/\n".repeat(32)
            ),
            "diagonal association resolution/owner count",
        ),
        (
            "template-slots-diagonal",
            format!(
                "{}int {};",
                "template <typename T>\n".repeat(32),
                (0..64)
                    .map(|at| format!("a{at}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            "diagonal wrapper owner width",
        ),
        (
            "modifier-slots-diagonal",
            format!(
                "class C\n  attr_reader {}{}\nend\n",
                (0..64)
                    .map(|at| format!(":a{at}"))
                    .collect::<Vec<_>>()
                    .join(", "),
                " if x".repeat(32)
            ),
            "diagonal wrapper owner width",
        ),
    ] {
        let probe = REGISTRY.iter().find(|p| p.key() == key).unwrap();
        let parsed = Parsed::Ordinary(
            big_code_analysis::Ast::parse(big_code_analysis::Source::new(
                probe.language,
                source.as_bytes(),
            ))
            .unwrap(),
        );
        assert!(!parsed.tree().root_node().has_error(), "{key}");
        let index = parsed.collect(probe).unwrap();
        let error = Prepared::new(probe, 32, &parsed, &index).err().unwrap();
        assert_eq!(error.0, expected, "{key}");
    }
}

#[test]
fn included_range_probes_reject_an_ordinary_parse_of_the_same_source() {
    for (key, expected) in [
        ("ranges", "ranges included range count"),
        (
            "multiline-adjacent-ranges",
            "multiline adjacent ranges included range count",
        ),
    ] {
        let probe = REGISTRY.iter().find(|p| p.key() == key).unwrap();
        let restricted = Parsed::new(probe, 32).unwrap();
        assert!(matches!(restricted, Parsed::Restricted { .. }), "{key}");
        let index = restricted.collect(probe).unwrap();
        Prepared::new(probe, 32, &restricted, &index).unwrap();
        // The same bytes through the facade: the same documents and text,
        // and no included-range work to measure.
        let ordinary = Parsed::Ordinary(
            big_code_analysis::Ast::parse(big_code_analysis::Source::new(
                probe.language,
                restricted.source(),
            ))
            .unwrap(),
        );
        assert_eq!(ordinary.source(), restricted.source(), "{key}");
        let index = ordinary.collect(probe).unwrap();
        let error = Prepared::new(probe, 32, &ordinary, &index).err().unwrap();
        assert_eq!(error.0, expected, "{key}");
    }
}

/// A restricted parse of `source` with one included range per `unit` bytes;
/// with `rows` false every range point stays on row 0.
fn restricted_parse(probe: &SourceProbe, source: &[u8], unit: usize, rows: bool) -> Parsed {
    use big_code_analysis_ast::tree_sitter::{Parser, Point, Range};
    let mut point = Point::new(0, 0);
    let mut ranges = Vec::new();
    for (at, chunk) in source.chunks(unit).enumerate() {
        let start_point = point;
        for &byte in chunk {
            point = if rows && byte == b'\n' {
                Point::new(point.row + 1, 0)
            } else {
                Point::new(point.row, point.column + 1)
            };
        }
        ranges.push(Range {
            start_byte: at * unit,
            end_byte: at * unit + chunk.len(),
            start_point,
            end_point: point,
        });
    }
    let mut parser = Parser::new();
    parser
        .set_language(&probe.language.tree_sitter_language().unwrap())
        .unwrap();
    parser.set_included_ranges(&ranges).unwrap();
    let tree = parser.parse(source, None).unwrap();
    assert_eq!(tree.included_ranges(), ranges);
    Parsed::Restricted {
        source: source.to_vec(),
        tree,
        language: probe.language,
    }
}

#[test]
fn included_range_validators_reject_wrong_coordinates_and_pieces() {
    // Each fixture's range unit, a unit whose parse gives other fragment
    // pieces (`None`: the ordinary parse), and its validator's two messages.
    for (key, unit, other_unit, coordinates, pieces) in [
        (
            "ranges",
            fixtures::WIDTH_UNIT.len(),
            Some(1),
            "ranges included range coordinates",
            "ranges fragment pieces",
        ),
        (
            "multiline-adjacent-ranges",
            1,
            None,
            "multiline adjacent ranges included range coordinates",
            "multiline adjacent ranges fragment pieces",
        ),
    ] {
        let probe = REGISTRY.iter().find(|p| p.key() == key).unwrap();
        let source = probe.source(32).unwrap();
        let canonical = Parsed::new(probe, 32).unwrap();
        let rebuilt = restricted_parse(probe, &source, unit, true);
        assert_eq!(
            rebuilt.tree().included_ranges(),
            canonical.tree().included_ranges(),
            "{key}"
        );
        let index = rebuilt.collect(probe).unwrap();
        Prepared::new(probe, 32, &rebuilt, &index).unwrap();
        // The same bytes per range, every point on row 0.
        let flat = restricted_parse(probe, &source, unit, false);
        let index = flat.collect(probe).unwrap();
        let error = Prepared::new(probe, 32, &flat, &index).err().unwrap();
        assert_eq!(error.0, coordinates, "{key}");
        // The canonical parse with the documents of a parse whose fragments
        // have other pieces: bytewise ranges, or one range for the file.
        let other = other_unit.map_or_else(
            || {
                Parsed::Ordinary(
                    big_code_analysis::Ast::parse(big_code_analysis::Source::new(
                        probe.language,
                        &source,
                    ))
                    .unwrap(),
                )
            },
            |unit| restricted_parse(probe, &source, unit, true),
        );
        let index = other.collect(probe).unwrap();
        let error = Prepared::new(probe, 32, &canonical, &index).err().unwrap();
        assert_eq!(error.0, pieces, "{key}");
    }
}
