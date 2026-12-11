//! The prepared owner and node queries of `DocumentationIndex`, checked against
//! a brute-force scan of its public records. The scan reads public methods only,
//! so these tests stay valid whatever storage backs the queries.

use std::collections::{HashMap, HashSet};
#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "elixir",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "typescript"
))]
use std::fmt::Write as _;

use crate::documentation::*;
use crate::{AnyParser, LANG};

/// The position of each handle in one enumeration of the index.
type Positions<'i, T> = HashMap<FactRef<'i, T>, usize>;

fn positions<'i, T>(handles: impl Iterator<Item = FactRef<'i, T>>) -> Positions<'i, T> {
    handles
        .enumerate()
        .map(|(at, handle)| (handle, at))
        .collect()
}

/// The positions of `handles`, for messages and dumps.
fn at<'i, T>(
    positions: &Positions<'i, T>,
    handles: impl IntoIterator<Item = FactRef<'i, T>>,
) -> Vec<Option<usize>> {
    handles
        .into_iter()
        .map(|handle| positions.get(&handle).copied())
        .collect()
}

fn preorder(tree: &tree_sitter::Tree) -> Vec<tree_sitter::Node<'_>> {
    let mut nodes = Vec::new();
    let mut cursor = tree.walk();
    loop {
        nodes.push(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return nodes;
            }
        }
    }
}

/// The handles of every index-wide enumeration the checks compare against.
struct Enumerations<'i, 's> {
    associations: Positions<'i, Association<'s>>,
    assessments: Positions<'i, Assessment<'s>>,
    qualifications: Positions<'i, Qualification<'s>>,
}

impl<'i, 's> Enumerations<'i, 's> {
    fn of(index: &'i DocumentationIndex<'s>) -> Self {
        Self {
            associations: positions(index.associations()),
            assessments: positions(index.assessments()),
            qualifications: positions(index.qualifications()),
        }
    }
}

/// Checks every prepared owner and node query of `index` against a scan of the
/// public records, and returns how many assessments no owner query and no node
/// projection of `tree` reaches.
fn assert_owner_queries_match_a_scan(
    label: &str,
    index: &DocumentationIndex<'_>,
    tree: &tree_sitter::Tree,
) -> usize {
    let all = Enumerations::of(index);
    assert_association_owner_positions(label, index);
    let mut by_owner = HashMap::new();
    for (ordinal, owner) in index.facts().owners().enumerate() {
        let assessments =
            assert_owner_query(&format!("{label}: owner {ordinal}"), index, &all, owner);
        by_owner.insert(owner, assessments);
    }
    let by_node = assert_node_queries(label, index, &all, tree);
    assert_assessments_reachable(label, index, &all, &by_owner, &by_node)
}

/// Each owner position below `owner_count` succeeds and the next one is missing.
fn assert_association_owner_positions(label: &str, index: &DocumentationIndex<'_>) {
    for (position, association) in index.associations().enumerate() {
        let count = association.get().owner_count();
        for owner in 0..count {
            assert!(
                index.associated_owner(association, owner).is_ok(),
                "{label}: association {position} owner {owner} of {count}"
            );
        }
        assert_eq!(
            index.associated_owner(association, count).err(),
            Some(FactError::MissingRecord),
            "{label}: association {position} owner {count} of {count}"
        );
    }
}

/// Compares one owner's associations and qualifications with a scan of the
/// index-wide lists, and checks that its assessments are distinct records of
/// the index. Returns those assessments.
fn assert_owner_query<'i, 's>(
    label: &str,
    index: &'i DocumentationIndex<'s>,
    all: &Enumerations<'i, 's>,
    owner: FactRef<'i, Owner<'s>>,
) -> HashSet<FactRef<'i, Assessment<'s>>> {
    let query = index
        .owner_associations(owner)
        .unwrap_or_else(|error| panic!("{label}: {error}"));
    let mut expected = Vec::new();
    for association in index.associations() {
        for position in 0..association.get().owner_count() {
            if index.associated_owner(association, position).unwrap() == owner {
                expected.push(association);
            }
        }
    }
    assert_eq!(
        query.associations().len(),
        expected.len(),
        "{label}: association count"
    );
    assert!(
        query.associations().eq(expected.iter().copied()),
        "{label}: associations {:?}, scan {:?}",
        at(&all.associations, query.associations()),
        at(&all.associations, expected),
    );
    let expected: Vec<_> = index
        .qualifications()
        .filter(|&qualification| index.qualified_owner(qualification).unwrap() == Some(owner))
        .collect();
    assert_eq!(
        query.qualifications().len(),
        expected.len(),
        "{label}: qualification count"
    );
    assert!(
        query.qualifications().eq(expected.iter().copied()),
        "{label}: qualifications {:?}, scan {:?}",
        at(&all.qualifications, query.qualifications()),
        at(&all.qualifications, expected),
    );
    let mut seen = HashSet::new();
    for assessment in query.assessments() {
        assert!(
            all.assessments.contains_key(&assessment),
            "{label}: an assessment outside the index's {}",
            all.assessments.len()
        );
        assert!(
            seen.insert(assessment),
            "{label}: assessments {:?} repeat one",
            at(&all.assessments, query.assessments()),
        );
    }
    seen
}

/// Checks that the three node queries agree on every node of `tree`, and
/// returns the assessments the node projections reach.
fn assert_node_queries<'i, 's>(
    label: &str,
    index: &'i DocumentationIndex<'s>,
    all: &Enumerations<'i, 's>,
    tree: &tree_sitter::Tree,
) -> HashSet<FactRef<'i, Assessment<'s>>> {
    let mut reached = HashSet::new();
    for node in preorder(tree) {
        let label = format!("{label}: {} {:?}", node.kind(), node.byte_range());
        match (index.node_projection(node), index.node_owners(node)) {
            (Ok(projection), Ok(owners)) => {
                assert!(!projection.pending(), "{label}: pending");
                let owners: Vec<_> = owners.collect();
                assert!(
                    projection.owners().eq(owners.iter().copied()),
                    "{label}: projection and owner enumeration differ"
                );
                assert_node_associations(&label, index, all, node, &owners);
                reached.extend(projection.assessments());
            }
            (Ok(projection), Err(OwnerError::PendingOwner)) => {
                assert!(projection.pending(), "{label}: not pending");
                assert_eq!(projection.owners().len(), 0, "{label}");
                let query = index
                    .node_associations(node)
                    .unwrap_or_else(|error| panic!("{label}: {error}"));
                assert!(query.projection_pending(), "{label}: query not pending");
                assert_eq!(query.associations().len(), 0, "{label}");
                reached.extend(projection.assessments());
            }
            (Err(OwnerError::UnsupportedOwner), Err(OwnerError::UnsupportedOwner)) => {
                assert_eq!(
                    index.node_associations(node).err(),
                    Some(OwnerError::UnsupportedOwner),
                    "{label}"
                );
            }
            (projection, owners) => panic!(
                "{label}: projection {:?}, owners {:?}",
                projection.map(|projection| projection.pending()),
                owners.map(|owners| owners.len()),
            ),
        }
    }
    reached
}

/// `node_associations` of a node whose projection is `owners`: the one owner's
/// query, or the error for none or several.
fn assert_node_associations<'i, 's>(
    label: &str,
    index: &'i DocumentationIndex<'s>,
    all: &Enumerations<'i, 's>,
    node: tree_sitter::Node<'_>,
    owners: &[FactRef<'i, Owner<'s>>],
) {
    let query = index.node_associations(node);
    let owner = match owners {
        [owner] => owner,
        [] => return assert_eq!(query.err(), Some(OwnerError::UnsupportedOwner), "{label}"),
        _ => return assert_eq!(query.err(), Some(OwnerError::MultipleOwners), "{label}"),
    };
    let query = query.unwrap_or_else(|error| panic!("{label}: {error}"));
    let expected = index.owner_associations(*owner).unwrap();
    assert!(
        query.associations().eq(expected.associations()),
        "{label}: associations {:?}, owner's {:?}",
        at(&all.associations, query.associations()),
        at(&all.associations, expected.associations()),
    );
    assert!(
        query.qualifications().eq(expected.qualifications()),
        "{label}: node and owner qualifications differ"
    );
    assert!(
        query.assessments().eq(expected.assessments()),
        "{label}: node and owner assessments differ"
    );
}

/// Each assessment of a document with an owned association reaches one of that
/// association's owners or a node projection. Returns how many assessments
/// reach no owner and no node: those are recorded, not rejected.
fn assert_assessments_reachable<'i, 's>(
    label: &str,
    index: &'i DocumentationIndex<'s>,
    all: &Enumerations<'i, 's>,
    by_owner: &HashMap<FactRef<'i, Owner<'s>>, HashSet<FactRef<'i, Assessment<'s>>>>,
    by_node: &HashSet<FactRef<'i, Assessment<'s>>>,
) -> usize {
    let mut unreached = 0;
    for (position, assessment) in index.assessments().enumerate() {
        let reached_by_node = by_node.contains(&assessment);
        if let Some(document) = index.assessed_document(assessment).unwrap() {
            for association in index.associations() {
                let count = association.get().owner_count();
                if count == 0 || index.associated_document(association).unwrap() != document {
                    continue;
                }
                let reached_by_owner = (0..count).any(|owner| {
                    let owner = index.associated_owner(association, owner).unwrap();
                    by_owner[&owner].contains(&assessment)
                });
                assert!(
                    reached_by_owner || reached_by_node,
                    "{label}: assessment {position} reaches no owner of association {}",
                    all.associations[&association]
                );
            }
        }
        if !reached_by_node && !by_owner.values().any(|set| set.contains(&assessment)) {
            unreached += 1;
        }
    }
    unreached
}

#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "elixir",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "typescript"
))]
fn describe(owner: &Owner<'_>) -> String {
    match owner {
        Owner::File(_) => "file".to_owned(),
        Owner::Node(node) => format!("{} {:?}", node.node().kind(), node.node().byte_range()),
        Owner::Slot(slot) => {
            let pieces: Vec<_> = slot
                .source
                .pieces()
                .iter()
                .map(SourcePiece::range)
                .collect();
            format!("{:?} {} {pieces:?}", slot.role, slot.ordinal)
        }
        Owner::Group(group) => format!("group of {}", group.pieces.len()),
        _ => "other".to_owned(),
    }
}

/// One line per owner, in [`Facts::owners`] order: its position there, what it
/// is, and the positions of its associations, assessments and qualifications in
/// the index-wide enumerations. Only this pins the order of an owner's
/// assessments, which no scan of the records can derive.
#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "elixir",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "typescript"
))]
fn owner_dump(index: &DocumentationIndex<'_>) -> String {
    let all = Enumerations::of(index);
    let listed = |positions: Vec<Option<usize>>| {
        positions
            .into_iter()
            .map(|position| position.map_or("?".to_owned(), |at| at.to_string()))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut dump = String::new();
    for (ordinal, owner) in index.facts().owners().enumerate() {
        let query = index.owner_associations(owner).unwrap();
        writeln!(
            dump,
            "{ordinal} {}: associations [{}] assessments [{}] qualifications [{}]",
            describe(owner.get()),
            listed(at(&all.associations, query.associations())),
            listed(at(&all.assessments, query.assessments())),
            listed(at(&all.qualifications, query.qualifications())),
        )
        .unwrap();
    }
    dump
}

/// What one named shape produced under default options.
#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "elixir",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "typescript"
))]
#[derive(Debug)]
struct Shape {
    dump: String,
    unreached: usize,
    /// Each association's resolution and owner count, in index order.
    associations: Vec<(Resolution, usize)>,
    /// Each assessment's reason, in index order.
    assessments: Vec<&'static str>,
}

/// Collects `source` with default options and again with unbound evidence
/// retained, checks both against the scan, and describes the first.
#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "elixir",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "typescript"
))]
fn shape(language: LANG, source: &str) -> Shape {
    let parser = AnyParser::parse(language, source.as_bytes().to_vec(), None, None).unwrap();
    assert!(!parser.root_node().has_error(), "{source}");
    let context = DocumentationContext::default();
    let options = DocumentationOptions::default();
    let index = parser.documentation(&context, &options).unwrap();
    let unreached = assert_owner_queries_match_a_scan(source, &index, parser.ts_tree());
    let retained = parser
        .documentation(&context, &options.with_unbound_evidence(true))
        .unwrap();
    assert_owner_queries_match_a_scan(source, &retained, parser.ts_tree());
    Shape {
        dump: owner_dump(&index),
        unreached,
        associations: index
            .associations()
            .map(|association| {
                (
                    association.get().resolution,
                    association.get().owner_count(),
                )
            })
            .collect(),
        assessments: index
            .assessments()
            .map(|assessment| assessment.get().reason())
            .collect(),
    }
}

// The union of the languages the fixtures' extensions name: the sweep routes
// each fixture by its extension and skips a disabled language.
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
fn every_fixture_source_matches_a_scan() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/documentation/sources");
    let mut names: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    let mut checked = 0;
    let mut unreached = 0;
    for name in &names {
        let Some(language) = crate::get_language_for_file(std::path::Path::new(name)) else {
            continue;
        };
        if !language.is_enabled() {
            continue;
        }
        let source = crate::test_support::documentation::source(name);
        let parser = AnyParser::parse(language, source, None, None).unwrap();
        let context = DocumentationContext::default();
        for options in [
            DocumentationOptions::default(),
            DocumentationOptions::default().with_unbound_evidence(true),
        ] {
            let index = parser.documentation(&context, &options).unwrap();
            unreached += assert_owner_queries_match_a_scan(name, &index, parser.ts_tree());
        }
        checked += 1;
    }
    assert!(names.len() >= 40, "listed {} fixture sources", names.len());
    assert!(checked > 0);
    // expected: every fixture's extension names a language of `all-languages`,
    // so a full build checks each of the at least 40 listed.
    #[cfg(feature = "all-languages")]
    assert_eq!(checked, names.len());
    // expected: 0. Each pending assessment of the fixtures sits on an owner's
    // list or on a node's pending scope, and the walk visits every node.
    assert_eq!(unreached, 0);
}

#[cfg(feature = "c")]
#[test]
fn ambiguous_identifier_reference() {
    let shape = shape(
        LANG::C,
        "void f(int a);\nvoid f(long a);\nvoid f(char a);\n/** @fn f */\n/** @fn f */\n",
    );
    let ambiguous = (Resolution::Unresolved(UnresolvedReason::Ambiguous), 3);
    assert_eq!(shape.associations, [ambiguous, ambiguous]);
    assert_eq!(shape.unreached, 0);
    // expected: the file owns nothing. The three `f` declarations sit at 0..14,
    // 15..30 and 31..46, and each is a candidate of both references, so each
    // lists associations 0 and 1.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 declaration 0..14: associations [0 1] assessments [] qualifications []\n",
            "2 declaration 15..30: associations [0 1] assessments [] qualifications []\n",
            "3 declaration 31..46: associations [0 1] assessments [] qualifications []\n",
        )
    );
}

#[cfg(feature = "c")]
#[test]
fn ambiguous_reference_with_a_conditional_candidate() {
    let shape = shape(
        LANG::C,
        "void f(int a);\n#if A\nvoid f(long a);\n#else\nvoid g(void);\n#endif\nvoid f(char a);\n\
         /** @fn f */\n/** @fn f */\n",
    );
    let ambiguous = (Resolution::Unresolved(UnresolvedReason::Ambiguous), 3);
    assert_eq!(shape.associations, [ambiguous, ambiguous]);
    assert_eq!(shape.unreached, 0);
    // expected: `f(int)` at 0..14 is a plain candidate of both references.
    // `f(long)` at 21..36 sits in `#if A`, so it is a candidate of both and
    // carries one conditional qualification per reference (0 and 1); it reads
    // the pending scope of the `preproc_if` (assessment 0). `g` at 43..56 is no
    // candidate; it reads its `preproc_else` scope (1) and then the enclosing
    // `preproc_if` (0). `f(char)` at 64..79 is a plain candidate.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 declaration 0..14: associations [0 1] assessments [] qualifications []\n",
            "2 declaration 21..36: associations [0 1] assessments [0] qualifications [0 1]\n",
            "3 declaration 43..56: associations [] assessments [1 0] qualifications []\n",
            "4 declaration 64..79: associations [0 1] assessments [] qualifications []\n",
        )
    );
}

/// The source of `named_tests::unsupported_declared_signature_keeps_owner_and_blocks_false_unique_match`, in C.
#[cfg(feature = "c")]
#[test]
fn signature_reference_beside_a_complex_candidate() {
    let shape = shape(
        LANG::C,
        "/**local*/\nint f(int values[2]);\nint f(int x);\n/**@fn int f(int x)*/",
    );
    assert_eq!(
        shape.associations,
        [
            (Resolution::Resolved, 1),
            (Resolution::Unresolved(UnresolvedReason::Ambiguous), 2)
        ]
    );
    assert_eq!(
        shape.assessments,
        ["Exact named matching awaits supported signature grammar"]
    );
    assert_eq!(shape.unreached, 0);
    // expected: `/**local*/` resolves to the complex `f(int values[2])` at
    // 11..32 (association 0). The signature reference matches `f(int x)` at
    // 33..46 and also lists the complex candidate of the plain name, so it is
    // ambiguous over both (association 1) and its pending assessment 0 is
    // attached to each of the two owners.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 declaration 11..32: associations [0 1] assessments [0] qualifications []\n",
            "2 declaration 33..46: associations [1] assessments [0] qualifications []\n",
        )
    );
}

#[cfg(feature = "c")]
#[test]
fn one_comment_on_three_slots() {
    let shape = shape(LANG::C, "/** d */\nint a, b, c;\n");
    assert_eq!(shape.associations, [(Resolution::Resolved, 3)]);
    assert_eq!(shape.unreached, 0);
    // expected: the declaration at 9..21 encloses the three field slots `a`,
    // `b` and `c` at 13, 16 and 19; the one comment's association lists the
    // slots, not the declaration.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 declaration 9..21: associations [] assessments [] qualifications []\n",
            "2 Field 0 [13..14]: associations [0] assessments [] qualifications []\n",
            "3 Field 1 [16..17]: associations [0] assessments [] qualifications []\n",
            "4 Field 2 [19..20]: associations [0] assessments [] qualifications []\n",
        )
    );
}

#[cfg(feature = "cpp")]
#[test]
fn declaration_inside_two_template_wrappers() {
    let shape = shape(
        LANG::Cpp,
        "/** d */\ntemplate <typename T>\ntemplate <typename U>\nint a, b;\n",
    );
    assert_eq!(shape.associations, [(Resolution::Resolved, 2)]);
    assert_eq!(shape.unreached, 0);
    // expected: the comment's target is the outer `template_declaration`, whose
    // projection each wrapper copies from the declaration at 53..62: the two
    // field slots `a` at 57 and `b` at 60, both in the one association.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 declaration 53..62: associations [] assessments [] qualifications []\n",
            "2 Field 0 [57..58]: associations [0] assessments [] qualifications []\n",
            "3 Field 1 [60..61]: associations [0] assessments [] qualifications []\n",
        )
    );
}

#[cfg(feature = "ruby")]
#[test]
fn private_attribute_reader_with_a_comment() {
    let shape = shape(
        LANG::Ruby,
        "class C\n  # d\n  private attr_reader :a, :b\nend\n",
    );
    assert_eq!(shape.associations, []);
    assert_eq!(shape.unreached, 0);
    // expected: the `attr_reader` call at 24..42 owns the property slots `:a` at
    // 36..38 and `:b` at 40..42, but a visibility call projects only a method
    // argument, so `private` projects nothing and `# d` stays unattached (as
    // `ruby_tests` pins for `private attr_accessor`).
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 class 0..46: associations [] assessments [] qualifications []\n",
            "2 call 24..42: associations [] assessments [] qualifications []\n",
            "3 Property 0 [36..38]: associations [] assessments [] qualifications []\n",
            "4 Property 1 [40..42]: associations [] assessments [] qualifications []\n",
        )
    );
}

#[cfg(feature = "ruby")]
#[test]
fn attribute_reader_inside_a_modifier_wrapper() {
    let shape = shape(
        LANG::Ruby,
        "class C\n  # d\n  attr_reader :a, :b if x\nend\n",
    );
    assert_eq!(shape.associations, [(Resolution::Resolved, 2)]);
    assert_eq!(shape.unreached, 0);
    // expected: the `if` modifier is a YARD wrapper that copies the projection
    // of its body, the `attr_reader` call at 16..34, so `# d` resolves to both
    // property slots, `:a` at 28..30 and `:b` at 32..34.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 class 0..43: associations [] assessments [] qualifications []\n",
            "2 call 16..34: associations [] assessments [] qualifications []\n",
            "3 Property 0 [28..30]: associations [0] assessments [] qualifications []\n",
            "4 Property 1 [32..34]: associations [0] assessments [] qualifications []\n",
        )
    );
}

#[cfg(feature = "typescript")]
#[test]
fn exported_constant() {
    let shape = shape(LANG::Typescript, "/** d */ export const x = 1;\n");
    assert_eq!(shape.associations, [(Resolution::Resolved, 1)]);
    assert_eq!(shape.unreached, 0);
    // expected: the `export_statement` wrapper projects the declarator `x = 1`
    // at 22..27, which the one association names.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 variable_declarator 22..27: associations [0] assessments [] qualifications []\n",
        )
    );
}

#[cfg(feature = "elixir")]
#[test]
fn doc_above_three_function_clauses() {
    let shape = shape(
        LANG::Elixir,
        "defmodule M do\n  @doc \"d\"\n  def f(0), do: 0\n  def f(1), do: 1\n  def f(n), do: n\nend\n",
    );
    assert_eq!(shape.associations, [(Resolution::Resolved, 1)]);
    assert_eq!(shape.unreached, 0);
    // expected: `defmodule M` (0..83) is an owner with no document of its own;
    // the three `def f` clauses form one group, which the `@doc` documents.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 call 0..83: associations [] assessments [] qualifications []\n",
            "2 group of 3: associations [0] assessments [] qualifications []\n",
        )
    );
}

/// The source of `python_tests::python_additional_and_attribute_runs_are_told_apart`
/// whose two runs `python_attribute_run` files as assessments.
#[cfg(feature = "python")]
#[test]
fn attribute_docstring_runs() {
    let shape = shape(
        LANG::Python,
        "class C:\n    x = 1\n    \"x doc\"\n    def __init__(self):\n        self.a = 1\n        \"a doc\"\n",
    );
    assert_eq!(shape.associations, []);
    let run = "Python attribute docstring awaits binding-owner projection";
    assert_eq!(shape.assessments, [run, run]);
    assert_eq!(shape.unreached, 0);
    // expected: the run after `x = 1` (23..30) is filed on the class (assessment
    // 0) and the run after `self.a = 1` (82..89) on `__init__` (assessment 1); no
    // document is produced.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 class_definition 0..89: associations [] assessments [0] qualifications []\n",
            "2 function_definition 35..89: associations [] assessments [1] qualifications []\n",
        )
    );
}

#[cfg(feature = "rust")]
#[test]
fn module_with_two_documented_functions() {
    let shape = shape(
        LANG::Rust,
        "mod m {\n    /// f\n    fn f() {}\n    /// g\n    fn g() {}\n}\n",
    );
    assert_eq!(
        shape.associations,
        [(Resolution::Resolved, 1), (Resolution::Resolved, 1)]
    );
    assert_eq!(shape.unreached, 0);
    // expected: `mod m` (0..57) has no document; `/// f` documents `fn f` at
    // 22..31 (association 0) and `/// g` documents `fn g` at 46..55 (1).
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 mod_item 0..57: associations [] assessments [] qualifications []\n",
            "2 function_item 22..31: associations [0] assessments [] qualifications []\n",
            "3 function_item 46..55: associations [1] assessments [] qualifications []\n",
        )
    );
}

#[cfg(feature = "ruby")]
#[test]
fn private_method_definition_with_a_comment() {
    let shape = shape(LANG::Ruby, "class C\n  # d\n  private def f; end\nend\n");
    assert_eq!(shape.associations, [(Resolution::Resolved, 1)]);
    assert_eq!(shape.unreached, 0);
    // expected: the `private` call copies the projection of its method argument,
    // `def f; end` at 24..34, so `# d` resolves to that method.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 class 0..38: associations [] assessments [] qualifications []\n",
            "2 method 24..34: associations [0] assessments [] qualifications []\n",
        )
    );
}
