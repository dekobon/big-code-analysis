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
    let query = index.node_associations(node).unwrap();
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
        let query = index.node_associations(node).unwrap();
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
    let outermost = index.node_owners(wrappers[0]).unwrap();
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
/// reverse lookups, the most lists one owner is in, and the steps charged.
#[cfg(feature = "c")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReferrerEntries {
    associations: usize,
    assessments: usize,
    lists_per_owner: usize,
    steps: usize,
}

/// The number of stored lists each owner of `index` is in, by `OwnerId`.
#[cfg(any(
    feature = "bash",
    feature = "c",
    feature = "cpp",
    feature = "csharp",
    feature = "elixir",
    feature = "go",
    feature = "groovy",
    feature = "irules",
    feature = "java",
    feature = "javascript",
    feature = "kotlin",
    feature = "lua",
    feature = "objc",
    feature = "perl",
    feature = "php",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "tcl",
    feature = "typescript"
))]
fn lists_per_owner(index: &DocumentationIndex<'_>) -> Vec<usize> {
    (0..index.facts.owners.len())
        .map(|owner| index.facts.owner_lists.lists_of(OwnerId(owner)).len())
        .collect()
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
        associations: index.association_referrers.entries(),
        assessments: index.assessment_referrers.entries(),
        lists_per_owner: lists_per_owner(&index).into_iter().max().unwrap_or(0),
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
                "{shape} R={references} width={width}: associations {} assessments {} \
                 lists per owner {} steps {}",
                entries.associations, entries.assessments, entries.lists_per_owner, entries.steps
            )
        })
        .collect();
    for (_, _, _, entries) in cases {
        // expected: a declaration's one owner is held inline, so it is in no
        // slot list. The identifier shape stores only the plain name's list;
        // the signature shape only the exact matches' list and the complex
        // candidates' list, which share no owner. So every owner is in at
        // most one list, below the bound of two.
        assert_eq!(entries.lists_per_owner, 1, "{table:#?}");
    }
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

/// What collecting `lists` undocumented declarations of two names (one slot
/// list each), then [`two_list_source`] with one signature reference when
/// `reference`, cost: the steps without those of the sibling cache's
/// position searches, and the rows of the association and the assessment
/// referrer tables.
#[cfg(feature = "c")]
fn referrer_rows(lists: usize, reference: bool) -> (usize, usize, usize) {
    use std::fmt::Write as _;
    let mut source = String::new();
    for at in 0..lists {
        writeln!(source, "int a{at}, b{at};").unwrap();
    }
    source.push_str(&two_list_source(if reference {
        "/**@fn int f(int x)*/\n"
    } else {
        ""
    }));
    let parser = AnyParser::parse(LANG::C, source.into_bytes(), None, None).unwrap();
    assert!(!parser.root_node().has_error());
    assert!(parser.root_node().child_count() > crate::node::WIDE_PARENT);
    let steps = crate::documentation::budget::charges().steps;
    let before = observations();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let after = observations();
    assert_eq!(index.associations().len(), usize::from(reference));
    (
        crate::documentation::budget::charges().steps
            - steps
            - (after.sibling_slot_probes - before.sibling_slot_probes),
        index.association_referrers.list_rows(),
        index.assessment_referrers.list_rows(),
    )
}

#[cfg(feature = "c")]
#[test]
fn referrer_tables_charge_each_row_they_grow_by() {
    use crate::documentation::budget::STEP_INTERVAL;
    let few = 70;
    let many = few + STEP_INTERVAL + 1;
    let [with_few, with_many, without_few, without_many] =
        [(few, true), (many, true), (few, false), (many, false)]
            .map(|(lists, reference)| referrer_rows(lists, reference));
    let all = [with_few, with_many, without_few, without_many];
    // expected: the declarations' slot lists are lists 0 to n - 1, and the
    // reference's exact matches and complex candidates lists n and n + 1.
    // Its association names both, and so does its pending assessment, so
    // each table grows to n + 2 rows; without it neither grows.
    assert_eq!((with_few.1, with_few.2), (few + 2, few + 2), "{all:?}");
    assert_eq!((with_many.1, with_many.2), (many + 2, many + 2), "{all:?}");
    assert_eq!((without_many.1, without_many.2), (0, 0), "{all:?}");
    // expected: the reference adds the same work at either size, except
    // one step for each row of each table: 2 (many - few) more at `many`.
    assert_eq!(
        (with_many.0 - with_few.0) - (without_many.0 - without_few.0),
        2 * (many - few),
        "{all:?}"
    );
}

// The union of the languages the fixtures' extensions name, as for
// `every_fixture_source_matches_a_scan`: the walk routes each fixture by its
// extension and skips a disabled language.
#[cfg(any(
    feature = "bash",
    feature = "c",
    feature = "cpp",
    feature = "csharp",
    feature = "elixir",
    feature = "go",
    feature = "groovy",
    feature = "irules",
    feature = "java",
    feature = "javascript",
    feature = "kotlin",
    feature = "lua",
    feature = "objc",
    feature = "perl",
    feature = "php",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "tcl",
    feature = "typescript"
))]
#[test]
fn no_fixture_owner_is_in_more_than_two_lists() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/documentation/sources");
    let mut names: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    let mut checked = 0;
    for name in &names {
        let Some(language) = crate::get_language_for_file(std::path::Path::new(name)) else {
            continue;
        };
        if !language.is_enabled() {
            continue;
        }
        let source = crate::test_support::documentation::source(name);
        let parser = AnyParser::parse(language, source, None, None).unwrap();
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        let most = lists_per_owner(&index).into_iter().max().unwrap_or(0);
        assert!(most <= 2, "{name}: an owner is in {most} lists");
        checked += 1;
    }
    assert!(names.len() >= 40, "listed {} fixture sources", names.len());
    // expected: every fixture's extension names a language of `all-languages`.
    #[cfg(feature = "all-languages")]
    assert_eq!(checked, names.len());
    assert!(checked > 0);
}

/// The declarations of `owner_named_through_two_candidate_lists`, two exact
/// `f(int x)` and two complex `f(int values[2])`, then `references`.
#[cfg(feature = "c")]
fn two_list_source(references: &str) -> String {
    format!(
        "int f(int x);\nint f(int x);\nint f(int values[2]);\nint f(int values[2]);\n{references}"
    )
}

#[cfg(feature = "c")]
#[test]
fn a_named_candidate_reaches_the_two_list_bound() {
    let source = two_list_source("/** @fn f */\n/**@fn int f(int x)*/\n/** @fn f */\n");
    let parser = AnyParser::parse(LANG::C, source.into_bytes(), None, None).unwrap();
    assert!(!parser.root_node().has_error());
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    // expected: owner 0 is the file. Each of the four declarations (owners 1
    // to 4) is in the plain name's list and in one of the signature
    // reference's two lists (the exact matches 1 and 2, or the complex
    // candidates 3 and 4): two lists each, the bound.
    assert_eq!(lists_per_owner(&index), [0, 2, 2, 2, 2]);
}

/// The association sources of `owner`, an owner the collector made: its own
/// vector, then one per list it is in (at most two), empty where unused.
#[cfg(feature = "c")]
fn association_sources<'i>(
    index: &'i DocumentationIndex<'_>,
    owner: OwnerId,
) -> [&'i [AssociationId]; 3] {
    let referrers = &index.association_referrers;
    let mut sources = [referrers.owner(owner), &[], &[]];
    let lists = index.facts.owner_lists.lists_of(owner);
    assert!(lists.len() <= 2);
    for (source, &list) in sources[1..].iter_mut().zip(lists) {
        *source = referrers.list(list);
    }
    sources
}

#[cfg(feature = "c")]
fn merge_comparisons() -> usize {
    crate::documentation::index::owner_merge_comparisons::observed()
}

/// What reading one owner's prepared view of C `source` gave: the ordinals of
/// its associations and of its direct and scope assessments, the length of
/// each of its association sources, and the head comparisons each read cost.
#[cfg(feature = "c")]
#[derive(Debug, PartialEq, Eq)]
struct OwnerView {
    sources: [usize; 3],
    associations: Vec<usize>,
    association_comparisons: usize,
    assessments: Vec<usize>,
    assessment_comparisons: usize,
}

/// Prepares the view of the `owner`-th owner of C `source`, checks that
/// preparing it compares and reads nothing, then reads it.
#[cfg(feature = "c")]
fn owner_view(source: &str, owner: usize) -> OwnerView {
    let parser = AnyParser::parse(LANG::C, source.as_bytes().to_vec(), None, None).unwrap();
    assert!(!parser.root_node().has_error(), "{source}");
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let sources = association_sources(&index, OwnerId(owner)).map(<[_]>::len);
    let handle = index.facts().owners().nth(owner).unwrap();
    let (comparisons, reads) = (merge_comparisons(), observations().association_reads);
    let view = index.owner_associations(handle).unwrap();
    assert_eq!(
        (merge_comparisons(), observations().association_reads),
        (comparisons, reads),
        "{source}"
    );
    let associations: Vec<_> = view.associations().map(|record| record.ordinal).collect();
    let association_comparisons = merge_comparisons() - comparisons;
    assert_eq!(observations().association_reads - reads, associations.len());
    let comparisons = merge_comparisons();
    let assessments = view.assessments().map(|record| record.ordinal).collect();
    OwnerView {
        sources,
        associations,
        association_comparisons,
        assessments,
        assessment_comparisons: merge_comparisons() - comparisons,
    }
}

#[cfg(feature = "c")]
#[test]
fn an_owner_view_merges_its_sources_as_it_is_read() {
    // expected: three `f` share one name list, which both references name;
    // `f(char a)` (owner 3) has no other source. One source compares nothing.
    // Every candidate of `f` is simple, so no reference is pending.
    assert_eq!(
        owner_view(
            "void f(int a);\nvoid f(long a);\nvoid f(char a);\n/** @fn f */\n/** @fn f */\n",
            3,
        ),
        OwnerView {
            sources: [0, 2, 0],
            associations: vec![0, 1],
            association_comparisons: 0,
            assessments: vec![],
            assessment_comparisons: 0,
        }
    );
    // expected: `f(int x)` at 0..13 (owner 1) is in the plain name's list
    // (references 0 and 2) and the signature's exact list (reference 1). Each
    // of the first two reads compares the two heads; the last has one source
    // left. Each reference files one pending assessment on its sets, so the
    // assessments interleave alike.
    assert_eq!(
        owner_view(
            &two_list_source("/** @fn f */\n/**@fn int f(int x)*/\n/** @fn f */\n"),
            1,
        ),
        OwnerView {
            sources: [0, 2, 1],
            associations: vec![0, 1, 2],
            association_comparisons: 2,
            assessments: vec![0, 1, 2],
            assessment_comparisons: 2,
        }
    );
    // expected: `f(int y)` (owner 2) has its trailing comment on its own
    // vector (association 0) and `@fn f` on the name's list (association 1):
    // one comparison, then one source left.
    assert_eq!(
        owner_view("int f(int x);\nint f(int y); ///< trail\n/** @fn f */\n", 2),
        OwnerView {
            sources: [1, 1, 0],
            associations: vec![0, 1],
            association_comparisons: 1,
            assessments: vec![],
            assessment_comparisons: 0,
        }
    );
}

#[cfg(feature = "c")]
#[test]
fn reading_an_owner_qualifications_merges_nothing() {
    let source = two_list_source(&"/** @fn f */\n/**@fn int f(int x)*/\n".repeat(32));
    let parser = AnyParser::parse(LANG::C, source.into_bytes(), None, None).unwrap();
    assert!(!parser.root_node().has_error());
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    assert_eq!(index.associations().len(), 64);
    // Owner 1, `f(int x)` at 0..13, is in the plain name's list and the
    // signature's exact list.
    let owner = index.facts().owners().nth(1).unwrap();
    let (comparisons, reads) = (merge_comparisons(), observations().association_reads);
    let view = index.owner_associations(owner).unwrap();
    assert_eq!(view.qualifications().count(), 0);
    assert_eq!(
        (merge_comparisons(), observations().association_reads),
        (comparisons, reads)
    );
    let order: Vec<_> = view
        .associations()
        .map(|association| association.ordinal)
        .collect();
    assert_eq!(order, (0..64).collect::<Vec<_>>());
    assert_eq!(observations().association_reads - reads, 64);
    // expected: the 32 plain references (even ranks) and the 32 signature
    // references (odd ranks) alternate. Every read before the last compares
    // the two heads; the last, rank 63, has one source left: 63 comparisons,
    // within the bound of two per association read.
    assert_eq!(merge_comparisons() - comparisons, 63);
}

#[cfg(feature = "c")]
#[test]
fn an_owner_view_follows_index_order_not_creation_order() {
    // `f(int y)` (owner 2) has its trailing comment (association 0) on its own
    // vector and `@fn f` (association 1) on the name's list.
    let source = "int f(int x);\nint f(int y); ///< trail\n/** @fn f */\n";
    let parser = AnyParser::parse(LANG::C, source.as_bytes().to_vec(), None, None).unwrap();
    let mut index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let sources = association_sources(&index, OwnerId(2))
        .map(|ids| ids.iter().map(|id| id.0).collect::<Vec<_>>());
    assert_eq!(sources, [vec![0], vec![1], vec![]]);
    let ordered = |index: &DocumentationIndex<'_>| -> Vec<usize> {
        index.associations().map(|record| record.ordinal).collect()
    };
    assert_eq!(ordered(&index), [0, 1]);
    // None of the collected sources tried gives one owner two associations,
    // from two sources, whose creation order is opposite to their index
    // order. So the index order is reversed here, and the ranks with it.
    index.associations_ordered.reverse();
    index.association_ranks = vec![1, 0];
    assert_eq!(ordered(&index), [1, 0]);
    let owner = index.facts().owners().nth(2).unwrap();
    let view: Vec<_> = index
        .owner_associations(owner)
        .unwrap()
        .associations()
        .map(|record| record.ordinal)
        .collect();
    // expected: the owner's view keeps the index's order, [1 0], not the
    // creation order [0 1].
    assert_eq!(view, [1, 0]);
}

#[cfg(feature = "c")]
#[test]
fn an_owner_view_reads_every_list_it_is_in() {
    use crate::documentation::budget::{NoBudget, infallible};
    use crate::documentation::owner_sets::{OwnerSet, SetReferrers};
    // `f(int x)` (owner 1) and `f(int values[2])` (owner 2); each of the
    // eight signature references makes one association, in index order, and
    // one pending assessment, both naming the two owners inline.
    let source = format!(
        "int f(int x);\nint f(int values[2]);\n{}",
        "/**@fn int f(int x)*/\n".repeat(8)
    );
    let parser = AnyParser::parse(LANG::C, source.into_bytes(), None, None).unwrap();
    assert!(!parser.root_node().has_error());
    let mut index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    assert_eq!(index.associations().len(), 8);
    assert_eq!(index.assessments().len(), 8);
    // Owner 1 is put in three lists, one more than the collector makes, and
    // the records are spread over its own vector and the three lists.
    let lists: Vec<_> = (0..3)
        .map(|_| {
            index
                .facts
                .owner_lists
                .set_unchecked_for_tests(&[OwnerId(1), OwnerId(2)])
        })
        .collect();
    assert_eq!(index.facts.owner_lists.lists_of(OwnerId(1)).len(), 3);
    let sources = [OwnerSet::One(OwnerId(1)), lists[0], lists[1], lists[2]];
    let mut associations = SetReferrers::default();
    let mut assessments = SetReferrers::default();
    for _ in 0..index.facts.owners.len() {
        associations.add_owner();
        assessments.add_owner();
    }
    // Each source holds two records in order: associations 3 and 7 on the
    // owner, then 0 and 4, 1 and 5, 2 and 6 on the lists; assessments the
    // same way, rotated by one source.
    for ordinal in 0..8 {
        infallible(associations.push(
            sources[(ordinal + 1) % 4],
            AssociationId(ordinal),
            &NoBudget,
        ));
        infallible(assessments.push(sources[(ordinal + 2) % 4], AssessmentId(ordinal), &NoBudget));
    }
    index.association_referrers = associations;
    index.assessment_referrers = assessments;
    let owner = index.facts().owners().nth(1).unwrap();
    let view = index.owner_associations(owner).unwrap();
    assert_eq!(
        format!("{view:?}"),
        "OwnerAssociations { projection_pending: false, associations: 8, assessments: 8, \
         qualifications: 0, .. }"
    );
    let mut records = view.associations();
    let mut read = Vec::new();
    // expected: all eight, in index order, and an exact length before
    // every step.
    for left in (0..=8).rev() {
        assert_eq!(records.len(), left);
        if let Some(record) = records.next() {
            read.push(record.ordinal);
        }
    }
    assert_eq!(read, (0..8).collect::<Vec<_>>());
    let assessments: Vec<_> = view.assessments().map(|record| record.ordinal).collect();
    assert_eq!(assessments, (0..8).collect::<Vec<_>>());
}

/// What collecting one C source of named references cost: the qualification
/// records and memberships it made, the steps charged, and the probes of the
/// walk's sibling-cache position searches, each of which charges one step.
#[cfg(feature = "c")]
#[derive(Clone, Copy, Debug)]
struct ReferenceCost {
    qualifications: usize,
    memberships: usize,
    steps: usize,
    sibling_probes: usize,
}

/// `body` after seventy file-level declarations, so the file root has more
/// than `WIDE_PARENT` children at every size: the walk's sibling cache then
/// records it at every size alike.
#[cfg(feature = "c")]
fn wide_root(body: &str) -> String {
    use std::fmt::Write as _;
    let mut source = String::new();
    for at in 0..70 {
        writeln!(source, "int z{at};").unwrap();
    }
    source.push_str(body);
    source
}

/// Collects C `source`, which must parse without an error under a wide root
/// into `references` associations.
#[cfg(feature = "c")]
fn reference_cost(source: &str, references: usize) -> ReferenceCost {
    let parser = AnyParser::parse(LANG::C, source.as_bytes().to_vec(), None, None).unwrap();
    let root = parser.root_node();
    assert!(!root.has_error(), "{source}");
    assert!(root.child_count() > crate::node::WIDE_PARENT, "{source}");
    let steps = crate::documentation::budget::charges().steps;
    let before = observations();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let after = observations();
    let cost = ReferenceCost {
        qualifications: index.qualifications().len(),
        memberships: after.qualification_memberships - before.qualification_memberships,
        steps: crate::documentation::budget::charges().steps - steps,
        sibling_probes: after.sibling_slot_probes - before.sibling_slot_probes,
    };
    assert_eq!(index.associations().len(), references, "{source}");
    cost
}

#[cfg(feature = "c")]
#[test]
fn named_references_cost_no_work_per_candidate() {
    let plain = |references: usize, candidates: usize| {
        let source = wide_root(&format!(
            "{}{}",
            "void f(int a);\n".repeat(candidates),
            "/** @fn f */\n".repeat(references)
        ));
        reference_cost(&source, references)
    };
    let conditional = |references: usize, candidates: usize| {
        let source = wide_root(&format!(
            "#if A\n{}#endif\n{}",
            "void f(int a);\n".repeat(candidates),
            "/** @fn f */\n".repeat(references)
        ));
        reference_cost(&source, references)
    };
    let signature = |references: usize, each: usize| {
        let source = wide_root(&format!(
            "{}{}{}",
            "int f(int x);\n".repeat(each),
            "int f(int values[2]);\n".repeat(each),
            "/**@fn int f(int x)*/\n".repeat(references)
        ));
        reference_cost(&source, references)
    };
    let cases = [
        ("plain", 2, plain(8, 2), plain(16, 2)),
        ("plain", 64, plain(8, 64), plain(16, 64)),
        ("conditional", 2, conditional(8, 2), conditional(16, 2)),
        ("conditional", 64, conditional(8, 64), conditional(16, 64)),
        ("signature", 2, signature(8, 2), signature(16, 2)),
        ("signature", 32, signature(8, 32), signature(16, 32)),
    ];
    let table: Vec<_> = cases
        .iter()
        .flat_map(|(shape, width, few, many)| {
            [(8, few), (16, many)].map(|(references, cost)| {
                format!(
                    "{shape} R={references} width={width}: qualifications {} memberships {} \
                     steps {} sibling probes {}",
                    cost.qualifications, cost.memberships, cost.steps, cost.sibling_probes
                )
            })
        })
        .collect();
    for (shape, width, few, many) in cases {
        // expected: a conditional candidate has one record, reached by every
        // reference, filed on its owner and on its owner's node: C records and
        // 2 x C memberships at R = 8 and at R = 16. No other shape has one.
        let expected = if shape == "conditional" {
            (width, 2 * width)
        } else {
            (0, 0)
        };
        for cost in [few, many] {
            assert_eq!(
                (cost.qualifications, cost.memberships),
                expected,
                "{table:#?}"
            );
        }
    }
    // The steps eight more references add, without those of the sibling
    // cache's position searches.
    let added = |few: ReferenceCost, many: ReferenceCost| {
        (many.steps - many.sibling_probes) - (few.steps - few.sibling_probes)
    };
    for [narrow, wide] in cases.as_chunks::<2>().0 {
        let (shape, _, narrow_few, narrow_many) = *narrow;
        let (_, _, wide_few, wide_many) = *wide;
        // expected: eight more references cost the same steps at either
        // width, so none is charged per (reference, candidate). The one
        // width-dependent term is the walk's sibling cache: each reference
        // comment is a child of the file root, and finding its position
        // binary-searches the root's children, one step per probe. Plain and
        // signature candidates are root children too, so that search grows
        // with log2 of 70 + C + R (by 6 steps here), not with the candidates
        // a reference names. It is set aside by its probe count.
        assert_eq!(
            added(wide_few, wide_many),
            added(narrow_few, narrow_many),
            "{shape}: {table:#?}"
        );
        if shape == "conditional" {
            // expected: the candidates sit in one `preproc_if`, so the root is
            // as wide at either width and the steps are equal outright.
            assert_eq!(
                wide_many.steps - wide_few.steps,
                narrow_many.steps - narrow_few.steps,
                "{shape}: {table:#?}"
            );
        }
    }
}

#[cfg(feature = "c")]
#[test]
fn reading_a_candidate_owner_qualifications_reads_one_record() {
    let source = wide_root(&format!(
        "#if A\n{}#endif\n{}",
        "void f(int a);\n".repeat(64),
        "/** @fn f */\n".repeat(16)
    ));
    let parser = AnyParser::parse(LANG::C, source.into_bytes(), None, None).unwrap();
    assert!(!parser.root_node().has_error());
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    assert_eq!(index.associations().len(), 16);
    // The last owner is the last conditional `f`, a candidate of all sixteen
    // references.
    let owner = index.facts().owners().last().unwrap();
    let before = observations();
    let comparisons = merge_comparisons();
    let view = index.owner_associations(owner).unwrap();
    let records: Vec<_> = view.qualifications().collect();
    let after = observations();
    // expected: one record, read as one; the owner's sixteen associations
    // are neither read nor merged.
    assert_eq!(records.len(), 1);
    assert_eq!(after.qualification_reads - before.qualification_reads, 1);
    assert_eq!(after.association_reads - before.association_reads, 0);
    assert_eq!(merge_comparisons() - comparisons, 0);
    assert_eq!(index.qualified_owner(records[0]).unwrap(), Some(owner));
    assert_eq!(view.associations().len(), 16);
}

/// What collecting one enum of trailing members cost: the steps charged and
/// the walk's sibling-cache position probes, each of which charges one step.
#[cfg(feature = "c")]
#[derive(Clone, Copy, Debug)]
struct TrailingCost {
    steps: usize,
    sibling_probes: usize,
}

/// `k` trailing `///<` members after the comma of `A`, with `k` comments
/// between `A` and the enumerator before it. Thirty-two leading enumerators
/// keep the `enumerator_list` (2k + 71 children) wider than `WIDE_PARENT` at
/// every size, so the walk's sibling cache records it at every size alike.
#[cfg(feature = "c")]
fn trailing_members(k: usize) -> String {
    use std::fmt::Write as _;
    let mut source = String::from("enum E { ");
    for at in 0..32 {
        write!(source, "P{at}, ").unwrap();
    }
    source.push_str("X, ");
    source.push_str(&"/**/ ".repeat(k));
    source.push_str("A, ");
    source.push_str(&"///<x\n".repeat(k));
    source.push_str("B };");
    source
}

/// Collects [`trailing_members`] of `k`: `k` documents, each owned by `A`.
#[cfg(feature = "c")]
fn trailing_cost(k: usize) -> TrailingCost {
    let source = trailing_members(k);
    let parser = AnyParser::parse(LANG::C, source.into_bytes(), None, None).unwrap();
    let root = parser.root_node();
    assert!(!root.has_error());
    let list = root
        .preorder()
        .find(|node| node.kind() == "enumerator_list")
        .unwrap();
    assert!(list.child_count() > crate::node::WIDE_PARENT);
    let steps = crate::documentation::budget::charges().steps;
    let before = observations();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let after = observations();
    let cost = TrailingCost {
        steps: crate::documentation::budget::charges().steps - steps,
        sibling_probes: after.sibling_slot_probes - before.sibling_slot_probes,
    };
    assert_eq!(index.documents().len(), k);
    assert_eq!(index.associations().len(), k);
    for association in index.associations() {
        let Owner::Node(owner) = index.associated_owner(association, 0).unwrap().get() else {
            panic!("an enumerator owner");
        };
        assert_eq!(owner.node().kind(), "enumerator");
        assert_eq!(&index.source()[owner.node().byte_range()], b"A");
    }
    cost
}

#[cfg(feature = "c")]
#[test]
fn trailing_members_after_one_comma_find_its_enumerator_once() {
    let costs = [8, 16, 32, 64].map(|k| (k, trailing_cost(k)));
    let net = |cost: TrailingCost| cost.steps - cost.sibling_probes;
    for pair in costs.windows(2) {
        let [(k, few), (_, many)] = pair else {
            unreachable!()
        };
        // expected: doubling k adds k `/**/` comments and k `///<` members.
        // Each pair costs 84 steps (its walk, batch, classification,
        // composition and ordering, one of them the one search for the
        // comma's enumerator walking back over one more comment). Both
        // stretches are collected backwards and reversed in place at one step
        // per swap, 2 floor(k / 2), which adds k more at these even sizes:
        // 85 k, once the sibling-cache probes (k log k over the wide list)
        // are set aside. A search for each member walks back over all k
        // comments each time; it doubled as 3 k^2 + 86 k.
        assert_eq!(net(*many) - net(*few), 85 * k, "{costs:?}");
    }
}

/// A class whose `__init__` has `k` comments before its receiver `self` and
/// `m` documented members in its body, each written by `member(i)`.
#[cfg(feature = "python")]
fn python_init_source(k: usize, m: usize, member: impl Fn(usize) -> String) -> String {
    let mut source = format!("class C:\n def __init__({}self):\n", "#c\n".repeat(k));
    for at in 0..m {
        source.push_str(&member(at));
    }
    source
}

/// `m` docstring runs, each a string statement that the next statement, `1`,
/// ends.
#[cfg(feature = "python")]
fn python_init_runs(k: usize, m: usize) -> String {
    python_init_source(k, m, |_| "  \"\"\"d\"\"\"\n  1\n".to_owned())
}

/// `m` Sphinx `#:` comments, each above an assignment to an attribute of the
/// receiver.
#[cfg(feature = "python")]
fn python_init_comments(k: usize, m: usize) -> String {
    python_init_source(k, m, |at| format!("  #: d\n  self.a{at} = 1\n"))
}

/// What collecting one Python source cost: the steps charged, the walk's
/// sibling-cache position probes, each of which charges one step, and the
/// docstring runs scanned.
#[cfg(feature = "python")]
#[derive(Clone, Copy, Debug)]
struct InitCost {
    steps: usize,
    sibling_probes: usize,
    scans: usize,
}

/// Collects Python `source`, which must parse without an error into one
/// `parameters` node of `k` comments and the receiver, and whose collection
/// gives `documents` documents and `assessments` assessments.
#[cfg(feature = "python")]
fn python_init_cost(source: &str, k: usize, documents: usize, assessments: usize) -> InitCost {
    use crate::lang_helpers::python::docstring_runs_scanned;
    let parser = AnyParser::parse(LANG::Python, source.as_bytes().to_vec(), None, None).unwrap();
    let root = parser.root_node();
    assert!(!root.has_error(), "{source}");
    let parameters: Vec<_> = root
        .preorder()
        .filter(|node| node.kind() == "parameters")
        .collect();
    assert_eq!(parameters.len(), 1, "{source}");
    // expected: `(`, the k comments, `self` and `)`.
    assert_eq!(parameters[0].child_count(), k + 3, "{source}");
    let steps = crate::documentation::budget::charges().steps;
    let scans = docstring_runs_scanned::observed();
    let before = observations();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let after = observations();
    assert_eq!(index.documents().len(), documents, "{source}");
    assert_eq!(index.assessments().len(), assessments, "{source}");
    InitCost {
        steps: crate::documentation::budget::charges().steps - steps,
        sibling_probes: after.sibling_slot_probes - before.sibling_slot_probes,
        scans: docstring_runs_scanned::observed() - scans,
    }
}

/// The receiver of `__init__` is found once per function, not once for each
/// docstring run or `#:` comment in its body (PERF-4, #1654). Eight more runs
/// or comments cost the same steps behind 4 comments before `self` as behind
/// 64.
///
/// No sibling is looked up under a parent wider than `WIDE_PARENT`: the body
/// block holds at most 32 children, and the parameter list, 67 wide at
/// k = 64, is recorded by the walk but asked for no sibling. So the walk's
/// sibling-cache position probes are 0 at every size, and recording the
/// parameter list costs the same at m = 8 and m = 16.
#[cfg(feature = "python")]
#[test]
fn python_init_receiver_is_found_once_per_function() {
    let sizes = [(8, 4), (16, 4), (8, 64), (16, 64)];
    // expected: 1 document, the body's first string, which is the function's
    // docstring, and no assessment: every later string follows `1`, which is
    // no assignment. Each string is still the final member of its own run
    // and is scanned once: m scans.
    let runs = sizes.map(|(m, k)| python_init_cost(&python_init_runs(k, m), k, 1, 0));
    for ((m, _), cost) in sizes.iter().zip(runs) {
        assert_eq!(cost.scans, *m, "{runs:?}");
    }
    // expected: m assessments, one pending owner for each `#:` comment, and
    // no string to scan.
    let comments = sizes.map(|(m, k)| python_init_cost(&python_init_comments(k, m), k, 0, m));
    for cost in comments {
        assert_eq!(cost.scans, 0, "{comments:?}");
    }
    for cost in runs.iter().chain(&comments) {
        assert_eq!(cost.sibling_probes, 0, "{runs:?} {comments:?}");
    }
    // The steps eight more members add, behind 4 comments and behind 64.
    let added = |costs: [InitCost; 4]| {
        let [few, many, few_wide, many_wide] = costs.map(|cost| cost.steps);
        (many - few, many_wide - few_wide)
    };
    let (run_steps, comment_steps) = (added(runs), added(comments));
    // expected: eight more runs or comments cost the same steps at k = 4 and
    // at k = 64: the receiver search, which steps over the k comments, runs
    // once for the function. Searched again for each member, the eight added
    // members cost 8 x (64 - 4) = 480 steps more at k = 64.
    assert_eq!(
        (run_steps.1, comment_steps.1),
        (run_steps.0, comment_steps.0),
        "{runs:?} {comments:?}"
    );
}
