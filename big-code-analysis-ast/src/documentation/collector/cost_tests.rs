use crate::documentation::*;
use crate::{AnyParser, LANG};

#[cfg(feature = "rust")]
#[test]
fn deep_and_wide_source_walks_visit_every_node_once() {
    for size in [40, 80, 160] {
        for source in [
            format!(
                "{}///audit\nfn f() {{}}{}",
                "mod m {".repeat(size),
                "}".repeat(size)
            ),
            "///audit\nfn f() {}\n".repeat(size),
        ] {
            let parser = AnyParser::parse(LANG::Rust, source.into_bytes(), None, None).unwrap();
            let nodes = parser.root_node().preorder().count();
            let before = observations();
            let index = parser
                .documentation(
                    &DocumentationContext::default(),
                    &DocumentationOptions::default(),
                )
                .unwrap();
            let after = observations();
            assert_eq!(after.visits - before.visits, nodes);
            assert_eq!(after.child_batches - before.child_batches, nodes);
            assert_eq!(
                after.target_classifications - before.target_classifications,
                nodes - 1
            );
            assert_eq!(
                after.target_computations - before.target_computations,
                nodes - 1
            );
            assert_eq!(after.renders - before.renders, index.documents().len());
        }
    }
}

#[cfg(feature = "c")]
#[test]
fn owner_fanout_does_not_multiply_rendered_text_or_mapping_storage() {
    for width in [2, 40, 80] {
        let names = (0..width)
            .map(|at| format!("v{at}"))
            .collect::<Vec<_>>()
            .join(",");
        let source = format!("/**{}*/\nint {names};", "audit".repeat(400));
        let parser = AnyParser::parse(LANG::C, source.into_bytes(), None, None).unwrap();
        let before = observations();
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        assert_eq!(index.documents().len(), 1);
        let document = index.documents().next().unwrap();
        let text = index.complete_text(document).unwrap().unwrap();
        assert_eq!(text.text().len(), 2000);
        assert_eq!(text.mappings().len(), 1);
        let association = index.associations().next().unwrap();
        assert_eq!(association.get().owner_count(), width);
        assert_eq!(observations().renders - before.renders, 1);
        assert_eq!(observations().copy_chunks - before.copy_chunks, 1);
    }
}

#[cfg(feature = "rust")]
#[test]
fn pending_scope_relations_are_shared_instead_of_copied_per_owner() {
    let source = format!("#![doc(hidden)]\n{}", "fn f() {}\n".repeat(300));
    let parser = AnyParser::parse(LANG::Rust, source.into_bytes(), None, None).unwrap();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    assert_eq!(index.assessments().len(), 3);
    let node = parser.root_node().children().last().unwrap();
    let query = index.node_associations(node.as_tree_sitter()).unwrap();
    assert_eq!(query.associations().count(), 0);
    assert_eq!(query.assessments().count(), 2);
}

#[cfg(feature = "java")]
#[test]
fn java_undocumented_registry_charges_actual_memo_queries() {
    for size in [16, 32, 64] {
        let source = format!(
            "{}void f() {{}}{}",
            "class C {".repeat(size),
            "}".repeat(size)
        );
        let parser = AnyParser::parse(LANG::Java, source.into_bytes(), None, None).unwrap();
        let nodes = parser.root_node().preorder().count();
        let before = observations();
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        let after = observations();
        assert_eq!(index.facts().owners().len(), size + 2);
        assert_eq!(
            after.target_computations - before.target_computations,
            nodes - 1
        );
        assert_eq!(after.memo_probes - before.memo_probes, nodes - 1);
        assert_eq!(after.field_lookups - before.field_lookups, 0);
        assert_eq!(after.fold_slot_probes - before.fold_slot_probes, 0);
    }
}

#[cfg(feature = "c")]
#[test]
fn hidden_declarator_fields_are_read_once_per_child_batch() {
    for size in [16, 32, 64] {
        let source = format!("/**audit*/\nint a{};", "[1]".repeat(size));
        let parser = AnyParser::parse(LANG::C, source.into_bytes(), None, None).unwrap();
        let before = observations();
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        let after = observations();
        // Each array declarator has four children; the declaration has three.
        assert_eq!(after.field_requests - before.field_requests, size * 4 + 3);
        assert_eq!(index.associations().len(), 1);
        assert_eq!(after.renders - before.renders, 1);
    }
}

#[cfg(feature = "rust")]
#[test]
fn late_owner_queries_never_scan_other_owners_or_empty_ancestor_scopes() {
    for size in [16, 32, 64] {
        let source = format!(
            "#![doc(hidden)]\n{}///audit\nfn last() {{}}",
            "fn f() {}\n".repeat(size)
        );
        let parser = AnyParser::parse(LANG::Rust, source.into_bytes(), None, None).unwrap();
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        let node = parser.root_node().children().last().unwrap();
        let before = observations();
        let query = index.node_associations(node.as_tree_sitter()).unwrap();
        assert_eq!(query.associations().len(), 1);
        assert_eq!(query.assessments().count(), 2);
        let after = observations();
        assert_eq!(after.identity_probes - before.identity_probes, 1);
        assert_eq!(
            after.assessment_scope_reads - before.assessment_scope_reads,
            4
        );
        assert_eq!(after.renders - before.renders, 0);
        assert_eq!(after.field_lookups - before.field_lookups, 0);
    }
}

#[cfg(feature = "c")]
#[test]
fn growing_text_at_fixed_fanout_is_built_once_in_bounded_chunks() {
    use crate::documentation::budget::BYTE_INTERVAL;
    for length in [BYTE_INTERVAL - 1, BYTE_INTERVAL, BYTE_INTERVAL * 2 + 1] {
        let source = format!("/**{}*/\nint a, b;", "x".repeat(length));
        let parser = AnyParser::parse(LANG::C, source.into_bytes(), None, None).unwrap();
        let before = observations();
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        assert_eq!(index.documents().len(), 1);
        assert_eq!(index.associations().len(), 1);
        assert_eq!(index.associations().next().unwrap().get().owner_count(), 2);
        let document = index.documents().next().unwrap();
        let text = index.complete_text(document).unwrap().unwrap();
        assert_eq!(text.text(), "x".repeat(length));
        assert_eq!(text.mappings().len(), 1);
        let after = observations();
        assert_eq!(after.renders - before.renders, 1);
        assert_eq!(
            after.copy_chunks - before.copy_chunks,
            length.div_ceil(BYTE_INTERVAL)
        );
        for _ in 0..32 {
            let retained = index.complete_text(document).unwrap().unwrap();
            assert!(std::ptr::eq(retained.text(), text.text()));
            assert!(std::ptr::eq(retained.mappings(), text.mappings()));
        }
        assert_eq!(observations().renders, after.renders);
        assert_eq!(observations().copy_chunks, after.copy_chunks);
    }
}

/// What collecting one wrapper chain cost: the steps charged, and the owner
/// lists and list elements the index retains.
#[cfg(any(feature = "cpp", feature = "ruby"))]
#[derive(Clone, Copy, Debug)]
struct ChainCost {
    steps: usize,
    lists: usize,
    elements: usize,
}

/// Collects `source`, which must parse without an error into `depth` nested
/// `wrapper` nodes, the outermost of which projects `width` owners.
#[cfg(any(feature = "cpp", feature = "ruby"))]
fn chain_cost(
    language: LANG,
    source: &str,
    wrapper: &str,
    depth: usize,
    width: usize,
) -> ChainCost {
    let parser = AnyParser::parse(language, source.as_bytes().to_vec(), None, None).unwrap();
    let root = parser.root_node();
    assert!(!root.has_error(), "{source}");
    let wrappers: Vec<_> = root
        .preorder()
        .filter(|node| node.kind() == wrapper)
        .collect();
    assert_eq!(wrappers.len(), depth, "{source}");
    let before = crate::documentation::budget::charges().steps;
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let steps = crate::documentation::budget::charges().steps - before;
    let outermost = index.node_owners(wrappers[0].as_tree_sitter()).unwrap();
    assert_eq!(outermost.len(), width, "{source}");
    ChainCost {
        steps,
        lists: index.facts.owner_lists.lists(),
        elements: index.facts.owner_lists.elements(),
    }
}

/// Checks that eight more wrapper levels add no owner storage, and cost the
/// same steps at width 1 as at width 64.
#[cfg(any(feature = "cpp", feature = "ruby"))]
fn assert_depth_is_independent_of_width(cost: impl Fn(usize, usize) -> ChainCost) {
    let [shallow, deep, shallow_wide, deep_wide] =
        [(8, 1), (16, 1), (8, 64), (16, 64)].map(|(depth, width)| cost(depth, width));
    let all = [shallow, deep, shallow_wide, deep_wide];
    let storage = |cost: ChainCost| (cost.lists, cost.elements);
    assert_eq!(storage(shallow), storage(deep), "{all:?}");
    assert_eq!(storage(shallow_wide), storage(deep_wide), "{all:?}");
    // expected: the declaration's 64 slots are the one list; every other owner
    // is held inline, and each wrapper names its child's list.
    assert_eq!(storage(deep_wide), (1, 64), "{all:?}");
    // expected: a wrapper charges one step for each child it reads and none for
    // each owner it stands for. The one width-dependent term is the walk's
    // sibling cache: 64 slots make the declaration (C++) or argument list (Ruby)
    // wider than `WIDE_PARENT`, and the cache charges one step for each depth
    // slot it adds above that parent, so one for each of the 16 - 8 extra levels.
    assert_eq!(
        deep_wide.steps - shallow_wide.steps,
        deep.steps - shallow.steps + (16 - 8),
        "{all:?}"
    );
}

#[cfg(feature = "cpp")]
#[test]
fn cpp_template_depth_adds_no_owner_storage_or_per_owner_work() {
    assert_depth_is_independent_of_width(|depth, width| {
        let names = (0..width)
            .map(|at| format!("a{at}"))
            .collect::<Vec<_>>()
            .join(", ");
        let source = format!("{}int {names};", "template <typename T>\n".repeat(depth));
        chain_cost(LANG::Cpp, &source, "template_declaration", depth, width)
    });
}

#[cfg(feature = "ruby")]
#[test]
fn ruby_modifier_depth_adds_no_owner_storage_or_per_owner_work() {
    assert_depth_is_independent_of_width(|depth, width| {
        let names = (0..width)
            .map(|at| format!(":a{at}"))
            .collect::<Vec<_>>()
            .join(", ");
        let source = format!(
            "class C\n  attr_reader {names}{}\nend\n",
            " if x".repeat(depth)
        );
        chain_cost(LANG::Ruby, &source, "if_modifier", depth, width)
    });
}

/// Collects C `source`, which must parse without an error into `references`
/// associations of `owners` owners each, and returns the owner lists and list
/// elements the index retains. Associations and projections hold no owner id
/// of their own beyond the inline one of a single-owner set.
#[cfg(feature = "c")]
fn reference_storage(source: &str, references: usize, owners: usize) -> (usize, usize) {
    let parser = AnyParser::parse(LANG::C, source.as_bytes().to_vec(), None, None).unwrap();
    assert!(!parser.root_node().has_error(), "{source}");
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    assert_eq!(index.associations().len(), references, "{source}");
    for association in index.associations() {
        assert_eq!(association.get().owner_count(), owners, "{source}");
    }
    (
        index.facts.owner_lists.lists(),
        index.facts.owner_lists.elements(),
    )
}

#[cfg(feature = "c")]
#[test]
fn repeated_named_references_add_no_owner_storage() {
    let identifier = |references: usize, candidates: usize| {
        let source = format!(
            "{}{}",
            "void f(int a);\n".repeat(candidates),
            "/** @fn f */\n".repeat(references)
        );
        reference_storage(&source, references, candidates)
    };
    let signature = |references: usize, each: usize| {
        let source = format!(
            "{}{}{}",
            "int f(int x);\n".repeat(each),
            "int f(int values[2]);\n".repeat(each),
            "/**@fn int f(int x)*/\n".repeat(references)
        );
        reference_storage(&source, references, 2 * each)
    };
    let cases = [
        ("identifier", 1, identifier(8, 1), identifier(16, 1)),
        ("identifier", 64, identifier(8, 64), identifier(16, 64)),
        ("signature", 2, signature(8, 2), signature(16, 2)),
        ("signature", 32, signature(8, 32), signature(16, 32)),
    ];
    for (shape, width, few, many) in cases {
        assert_eq!(few, many, "{shape} at width {width}: {cases:?}");
    }
    let [
        identifier_one,
        identifier_wide,
        signature_few,
        signature_wide,
    ] = cases.map(|(_, _, few, _)| few);
    // expected: one candidate is held inline, and each declaration projects
    // its one owner inline, so no list is stored.
    assert_eq!(identifier_one, (0, 0), "{cases:?}");
    // expected: the 64 candidates of `f` are one list, built by the first
    // reference and shared by the others.
    assert_eq!(identifier_wide, (1, 64), "{cases:?}");
    // expected: the N exact matches of `int f(int x)` are one list and the N
    // complex `int f(int values[2])` candidates of `f` another: two lists of
    // N, so (2, 4) at N = 2 and (2, 64) at N = 32.
    assert_eq!(signature_few, (2, 4), "{cases:?}");
    assert_eq!(signature_wide, (2, 64), "{cases:?}");
}

/// What collecting one C source of named references retained in the owners'
/// reverse lookups, and the steps it charged.
#[cfg(feature = "c")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReferrerEntries {
    associations: usize,
    assessments: usize,
    steps: usize,
}

/// Collects C `source`, which must parse without an error into `references`
/// associations of `owners` owners each.
#[cfg(feature = "c")]
fn referrer_entries(source: &str, references: usize, owners: usize) -> ReferrerEntries {
    let parser = AnyParser::parse(LANG::C, source.as_bytes().to_vec(), None, None).unwrap();
    assert!(!parser.root_node().has_error(), "{source}");
    let before = crate::documentation::budget::charges().steps;
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let steps = crate::documentation::budget::charges().steps - before;
    assert_eq!(index.associations().len(), references, "{source}");
    for association in index.associations() {
        assert_eq!(association.get().owner_count(), owners, "{source}");
    }
    ReferrerEntries {
        associations: index.associations_by_owner.iter().map(Vec::len).sum(),
        assessments: index.assessments_by_owner.iter().map(Vec::len).sum(),
        steps,
    }
}

#[cfg(feature = "c")]
#[test]
fn named_references_are_recorded_once_per_owner_set() {
    let identifier = |references: usize, candidates: usize| {
        let source = format!(
            "{}{}",
            "void f(int a);\n".repeat(candidates),
            "/** @fn f */\n".repeat(references)
        );
        referrer_entries(&source, references, candidates)
    };
    let signature = |references: usize, each: usize| {
        let source = format!(
            "{}{}{}",
            "int f(int x);\n".repeat(each),
            "int f(int values[2]);\n".repeat(each),
            "/**@fn int f(int x)*/\n".repeat(references)
        );
        referrer_entries(&source, references, 2 * each)
    };
    let cases = [
        ("identifier", 8, 2, identifier(8, 2)),
        ("identifier", 16, 2, identifier(16, 2)),
        ("identifier", 8, 64, identifier(8, 64)),
        ("identifier", 16, 64, identifier(16, 64)),
        ("signature", 8, 2, signature(8, 2)),
        ("signature", 16, 2, signature(16, 2)),
        ("signature", 8, 32, signature(8, 32)),
        ("signature", 16, 32, signature(16, 32)),
    ];
    let table: Vec<_> = cases
        .iter()
        .map(|(shape, references, width, entries)| {
            format!(
                "{shape} R={references} width={width}: associations {} assessments {} steps {}",
                entries.associations, entries.assessments, entries.steps
            )
        })
        .collect();
    for (shape, references, _, entries) in cases {
        // expected: an identifier reference is one association on the name's
        // one list and files no assessment; a signature reference refers to
        // the exact matches' list and the complex candidates' list, with one
        // association and one pending assessment, so two entries of each.
        let expected = if shape == "identifier" {
            (references, 0)
        } else {
            (2 * references, 2 * references)
        };
        assert_eq!(
            (entries.associations, entries.assessments),
            expected,
            "{table:#?}"
        );
    }
}
