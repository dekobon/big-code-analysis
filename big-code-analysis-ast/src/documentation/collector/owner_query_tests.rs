//! The prepared owner and node queries of `DocumentationIndex`, checked against
//! a brute-force scan of its public records. The scan reads public methods only,
//! so these tests stay valid whatever storage backs the queries.

use std::collections::{HashMap, HashSet};
#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "elixir",
    feature = "javascript",
    feature = "mozjs",
    feature = "perl",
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

/// Compares `actual` with `expected` element by element, and checks that the
/// iterator reports its exact remaining length before each step and at its end.
fn assert_exact<T: PartialEq>(
    label: &str,
    mut actual: impl ExactSizeIterator<Item = T>,
    expected: &[T],
) {
    for (position, wanted) in expected.iter().enumerate() {
        assert_eq!(
            actual.len(),
            expected.len() - position,
            "{label}: length before element {position}"
        );
        assert!(
            actual.next().as_ref() == Some(wanted),
            "{label}: element {position} of {}",
            expected.len()
        );
    }
    assert_eq!(actual.len(), 0, "{label}: length at the end");
    assert!(
        actual.next().is_none(),
        "{label}: more than {} elements",
        expected.len()
    );
}

/// Each handle is a record of the index-wide enumeration `all`, listed once.
/// Returns the handles in the order given.
fn assert_distinct_records<'i, T>(
    label: &str,
    all: &Positions<'i, T>,
    handles: impl Iterator<Item = FactRef<'i, T>>,
) -> Vec<FactRef<'i, T>> {
    let handles: Vec<_> = handles.collect();
    let mut seen = HashSet::new();
    for &handle in &handles {
        assert!(
            all.contains_key(&handle),
            "{label}: a record outside the index's {}",
            all.len()
        );
        assert!(
            seen.insert(handle),
            "{label}: {:?} repeat a record",
            at(all, handles.iter().copied()),
        );
    }
    handles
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

/// Each owner position below `owner_count` succeeds with an owner the
/// association lists once, and the next position is missing.
fn assert_association_owner_positions(label: &str, index: &DocumentationIndex<'_>) {
    for (position, association) in index.associations().enumerate() {
        let count = association.get().owner_count();
        let mut seen = HashSet::new();
        for owner in 0..count {
            let Ok(handle) = index.associated_owner(association, owner) else {
                panic!("{label}: association {position} owner {owner} of {count}");
            };
            assert!(
                seen.insert(handle),
                "{label}: association {position} lists the owner at {owner} twice"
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
        at(&all.associations, expected.iter().copied()),
    );
    assert_exact(
        &format!("{label}: associations"),
        query.associations(),
        &expected,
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
        at(&all.qualifications, expected.iter().copied()),
    );
    assert_exact(
        &format!("{label}: qualifications"),
        query.qualifications(),
        &expected,
    );
    assert_distinct_records(
        &format!("{label}: assessments"),
        &all.assessments,
        query.assessments(),
    )
    .into_iter()
    .collect()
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
        match (
            index.node_projection(crate::Node::from_tree_sitter(node)),
            index.node_owners(crate::Node::from_tree_sitter(node)),
        ) {
            (Ok(projection), Ok(owners)) => {
                assert!(!projection.pending(), "{label}: pending");
                let owners: Vec<_> = owners.collect();
                assert!(
                    projection.owners().eq(owners.iter().copied()),
                    "{label}: projection and owner enumeration differ"
                );
                assert_exact(
                    &format!("{label}: projection owners"),
                    projection.owners(),
                    &owners,
                );
                assert_exact(
                    &format!("{label}: node owners"),
                    index
                        .node_owners(crate::Node::from_tree_sitter(node))
                        .unwrap(),
                    &owners,
                );
                let distinct: HashSet<_> = owners.iter().copied().collect();
                assert_eq!(distinct.len(), owners.len(), "{label}: an owner twice");
                assert_node_associations(&label, index, all, node, &owners);
                reached.extend(assert_distinct_records(
                    &format!("{label}: scope assessments"),
                    &all.assessments,
                    projection.assessments(),
                ));
            }
            (Ok(projection), Err(OwnerError::PendingOwner)) => {
                assert!(projection.pending(), "{label}: not pending");
                assert_eq!(projection.owners().len(), 0, "{label}");
                let scope = assert_distinct_records(
                    &format!("{label}: scope assessments"),
                    &all.assessments,
                    projection.assessments(),
                );
                assert_pending_query(&label, index, all, node, &scope);
                reached.extend(scope);
            }
            (Err(OwnerError::UnsupportedOwner), Err(OwnerError::UnsupportedOwner)) => {
                assert_eq!(
                    index
                        .node_associations(crate::Node::from_tree_sitter(node))
                        .err(),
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

/// `node_associations` of a node whose projection is pending: no association,
/// exactly the assessments of the node's pending scope `scope` in their order,
/// and qualifications that are distinct records of the index in index order.
fn assert_pending_query<'i, 's>(
    label: &str,
    index: &'i DocumentationIndex<'s>,
    all: &Enumerations<'i, 's>,
    node: tree_sitter::Node<'_>,
    scope: &[FactRef<'i, Assessment<'s>>],
) {
    let query = index
        .node_associations(crate::Node::from_tree_sitter(node))
        .unwrap_or_else(|error| panic!("{label}: {error}"));
    assert!(query.projection_pending(), "{label}: query not pending");
    assert_exact(
        &format!("{label}: pending associations"),
        query.associations(),
        &[],
    );
    assert!(
        query.assessments().eq(scope.iter().copied()),
        "{label}: pending query assessments {:?}, projection's {:?}",
        at(&all.assessments, query.assessments()),
        at(&all.assessments, scope.iter().copied()),
    );
    let qualifications = assert_distinct_records(
        &format!("{label}: pending qualifications"),
        &all.qualifications,
        query.qualifications(),
    );
    assert_exact(
        &format!("{label}: pending qualifications"),
        query.qualifications(),
        &qualifications,
    );
    let order = at(&all.qualifications, qualifications);
    assert!(
        order.windows(2).all(|pair| pair[0] < pair[1]),
        "{label}: pending qualifications {order:?} leave the index order"
    );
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
    let query = index.node_associations(crate::Node::from_tree_sitter(node));
    let owner = match owners {
        [owner] => owner,
        [] => return assert_eq!(query.err(), Some(OwnerError::UnsupportedOwner), "{label}"),
        _ => return assert_eq!(query.err(), Some(OwnerError::MultipleOwners), "{label}"),
    };
    let query = query.unwrap_or_else(|error| panic!("{label}: {error}"));
    assert!(!query.projection_pending(), "{label}: query pending");
    let expected = index.owner_associations(*owner).unwrap();
    let associations: Vec<_> = expected.associations().collect();
    assert_exact(
        &format!("{label}: node associations"),
        query.associations(),
        &associations,
    );
    let qualifications: Vec<_> = expected.qualifications().collect();
    assert_exact(
        &format!("{label}: node qualifications"),
        query.qualifications(),
        &qualifications,
    );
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
    feature = "javascript",
    feature = "mozjs",
    feature = "perl",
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
    feature = "javascript",
    feature = "mozjs",
    feature = "perl",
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

/// One line per association, in index order: the positions of its owners in
/// [`Facts::owners`], in the association's own order. The owner dump lists an
/// association under each owner but cannot show this order.
#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "elixir",
    feature = "javascript",
    feature = "mozjs",
    feature = "perl",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "typescript"
))]
fn association_dump(index: &DocumentationIndex<'_>) -> String {
    let owners = positions(index.facts().owners());
    let mut dump = String::new();
    for (ordinal, association) in index.associations().enumerate() {
        let listed: Vec<_> = (0..association.get().owner_count())
            .map(|position| owners[&index.associated_owner(association, position).unwrap()])
            .map(|at| at.to_string())
            .collect();
        writeln!(dump, "{ordinal}: owners [{}]", listed.join(" ")).unwrap();
    }
    dump
}

/// One line per node of `tree` that has a projection, in preorder: its kind and
/// range, then either `pending` or the positions of its owners in
/// [`Facts::owners`] in projection order, then the positions of the assessments
/// of its pending scope and of its `node_associations` query, and that query's
/// qualifications. A node with several owners has no query (`-`). This pins
/// which node answers for which owners, which an owner dump cannot.
#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "elixir",
    feature = "javascript",
    feature = "mozjs",
    feature = "perl",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "typescript"
))]
fn node_dump(index: &DocumentationIndex<'_>, tree: &tree_sitter::Tree) -> String {
    let all = Enumerations::of(index);
    let owners = positions(index.facts().owners());
    let listed = |positions: Vec<Option<usize>>| {
        positions
            .into_iter()
            .map(|position| position.map_or("?".to_owned(), |at| at.to_string()))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut dump = String::new();
    for node in preorder(tree) {
        let Ok(projection) = index.node_projection(crate::Node::from_tree_sitter(node)) else {
            continue;
        };
        let projected = if projection.pending() {
            "pending".to_owned()
        } else {
            format!("owners [{}]", listed(at(&owners, projection.owners())))
        };
        let query = index
            .node_associations(crate::Node::from_tree_sitter(node))
            .map_or_else(
                |_| "-".to_owned(),
                |query| {
                    format!(
                        "assessments [{}] qualifications [{}]",
                        listed(at(&all.assessments, query.assessments())),
                        listed(at(&all.qualifications, query.qualifications())),
                    )
                },
            );
        writeln!(
            dump,
            "{} {:?}: {projected} scope [{}] query {query}",
            node.kind(),
            node.byte_range(),
            listed(at(&all.assessments, projection.assessments())),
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
    feature = "javascript",
    feature = "mozjs",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "typescript"
))]
#[derive(Debug)]
struct Shape {
    dump: String,
    /// [`association_dump`]: each association's owners, in its own order.
    owners: String,
    /// [`node_dump`]: each projected node's owners and assessments.
    nodes: String,
    unreached: usize,
    /// Each association's resolution and owner count, in index order.
    associations: Vec<(Resolution, usize)>,
    /// Each assessment's reason, in index order.
    assessments: Vec<String>,
}

/// Collects `source` with default options and again with unbound evidence
/// retained, checks both against the scan, and describes the first.
#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "elixir",
    feature = "javascript",
    feature = "mozjs",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "typescript"
))]
fn shape(language: LANG, source: &str) -> Shape {
    let shape = recovered_shape(language, source);
    assert!(!shape.recovered, "{source}");
    shape.shape
}

/// A [`Shape`] and whether its source parsed with a syntax error.
#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "elixir",
    feature = "javascript",
    feature = "mozjs",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "typescript"
))]
struct RecoveredShape {
    shape: Shape,
    recovered: bool,
}

/// [`shape`] for a source that may hold a syntax error.
#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "elixir",
    feature = "javascript",
    feature = "mozjs",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "typescript"
))]
fn recovered_shape(language: LANG, source: &str) -> RecoveredShape {
    let parser = AnyParser::parse(language, source.as_bytes().to_vec(), None, None).unwrap();
    let recovered = parser.root_node().has_error();
    let context = DocumentationContext::default();
    let options = DocumentationOptions::default();
    let index = parser.documentation(&context, &options).unwrap();
    let unreached = assert_owner_queries_match_a_scan(source, &index, parser.ts_tree());
    let retained = parser
        .documentation(&context, &options.with_unbound_evidence(true))
        .unwrap();
    assert_owner_queries_match_a_scan(source, &retained, parser.ts_tree());
    let shape = Shape {
        dump: owner_dump(&index),
        owners: association_dump(&index),
        nodes: node_dump(&index, parser.ts_tree()),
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
            .map(|assessment| assessment.get().reason().to_owned())
            .collect(),
    };
    RecoveredShape { shape, recovered }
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
    // expected: each reference lists the three declarations in source order (owners 1, 2, 3),
    // and each declaration node projects its own owner.
    assert_eq!(
        shape.owners,
        concat!("0: owners [1 2 3]\n", "1: owners [1 2 3]\n",)
    );
    assert_eq!(
        shape.nodes,
        concat!(
            "translation_unit 0..73: owners [0] scope [] query assessments [] qualifications []\n",
            "declaration 0..14: owners [1] scope [] query assessments [] qualifications []\n",
            "declaration 15..30: owners [2] scope [] query assessments [] qualifications []\n",
            "declaration 31..46: owners [3] scope [] query assessments [] qualifications []\n",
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
    // carries one conditional qualification (0), however many references
    // reach it; it reads the pending scope of the `preproc_if` (assessment
    // 0). `g` at 43..56 is no candidate and, though conditional, has no
    // qualification; it reads its `preproc_else` scope (1) and then the
    // enclosing `preproc_if` (0). `f(char)` at 64..79 is a plain candidate.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 declaration 0..14: associations [0 1] assessments [] qualifications []\n",
            "2 declaration 21..36: associations [0 1] assessments [0] qualifications [0]\n",
            "3 declaration 43..56: associations [] assessments [1 0] qualifications []\n",
            "4 declaration 64..79: associations [0 1] assessments [] qualifications []\n",
        )
    );
    // expected: each reference lists owners 1, 2, 4 in source order. `preproc_if` and
    // `preproc_else` are pending nodes; a pending node's query returns exactly the
    // assessments of its scope, so `preproc_else` reads [1 0] like the `g` inside it.
    assert_eq!(
        shape.owners,
        concat!("0: owners [1 2 4]\n", "1: owners [1 2 4]\n",)
    );
    assert_eq!(
        shape.nodes,
        concat!(
            "translation_unit 0..106: owners [0] scope [] query assessments [] qualifications []\n",
            "declaration 0..14: owners [1] scope [] query assessments [] qualifications []\n",
            "preproc_if 15..63: pending scope [0] query assessments [0] qualifications []\n",
            "declaration 21..36: owners [2] scope [0] query assessments [0] qualifications [0]\n",
            "preproc_else 37..56: pending scope [1 0] query assessments [1 0] qualifications []\n",
            "declaration 43..56: owners [3] scope [1 0] query assessments [1 0] qualifications []\n",
            "declaration 64..79: owners [4] scope [] query assessments [] qualifications []\n",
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
    // expected: association 1 lists the exact signature match first (owner 2), then the
    // complex candidate of the plain name (owner 1).
    assert_eq!(
        shape.owners,
        concat!("0: owners [1]\n", "1: owners [2 1]\n",)
    );
    assert_eq!(
        shape.nodes,
        concat!(
            "translation_unit 0..68: owners [0] scope [] query assessments [] qualifications []\n",
            "declaration 11..32: owners [1] scope [] query assessments [0] qualifications []\n",
            "declaration 33..46: owners [2] scope [] query assessments [0] qualifications []\n",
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
    // expected: the association and the declaration node both list the slots in
    // declarator order; a node with three owners has no single-owner query.
    assert_eq!(shape.owners, "0: owners [2 3 4]\n");
    assert_eq!(
        shape.nodes,
        concat!(
            "translation_unit 0..22: owners [0] scope [] query assessments [] qualifications []\n",
            "declaration 9..21: owners [2 3 4] scope [] query -\n",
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
    // expected: both `template_declaration` wrappers and the declaration project the
    // same two slots in declarator order.
    assert_eq!(shape.owners, "0: owners [2 3]\n");
    assert_eq!(
        shape.nodes,
        concat!(
            "translation_unit 0..63: owners [0] scope [] query assessments [] qualifications []\n",
            "template_declaration 9..62: owners [2 3] scope [] query -\n",
            "template_declaration 31..62: owners [2 3] scope [] query -\n",
            "declaration 53..62: owners [2 3] scope [] query -\n",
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
    // expected: the `attr_reader` call projects its two slots in argument order; no node
    // projects them for the `private` call.
    assert_eq!(shape.owners, "");
    assert_eq!(
        shape.nodes,
        concat!(
            "program 0..47: owners [0] scope [] query assessments [] qualifications []\n",
            "class 0..46: owners [1] scope [] query assessments [] qualifications []\n",
            "call 24..42: owners [3 4] scope [] query -\n",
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
    // expected: `body_statement`, the `if_modifier` and the call all project the two
    // slots in argument order.
    assert_eq!(shape.owners, "0: owners [3 4]\n");
    assert_eq!(
        shape.nodes,
        concat!(
            "program 0..44: owners [0] scope [] query assessments [] qualifications []\n",
            "class 0..43: owners [1] scope [] query assessments [] qualifications []\n",
            "body_statement 16..39: owners [3 4] scope [] query -\n",
            "if_modifier 16..39: owners [3 4] scope [] query -\n",
            "call 16..34: owners [3 4] scope [] query -\n",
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
    // expected: the export statement, the lexical declaration and the declarator all
    // project the declarator's owner.
    assert_eq!(shape.owners, "0: owners [1]\n");
    assert_eq!(
        shape.nodes,
        concat!(
            "program 0..29: owners [0] scope [] query assessments [] qualifications []\n",
            "export_statement 9..28: owners [1] scope [] query assessments [] qualifications []\n",
            "lexical_declaration 16..28: owners [1] scope [] query assessments [] qualifications []\n",
            "variable_declarator 22..27: owners [1] scope [] query assessments [] qualifications []\n",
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
    // expected: each of the three clause nodes projects the one group owner.
    assert_eq!(shape.owners, "0: owners [2]\n");
    assert_eq!(
        shape.nodes,
        concat!(
            "source 0..84: owners [0] scope [] query assessments [] qualifications []\n",
            "call 0..83: owners [1] scope [] query assessments [] qualifications []\n",
            "call 28..43: owners [2] scope [] query assessments [] qualifications []\n",
            "call 46..61: owners [2] scope [] query assessments [] qualifications []\n",
            "call 64..79: owners [2] scope [] query assessments [] qualifications []\n",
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
    // expected: each definition node's query reads the assessment filed on its owner; its
    // pending scope is empty, so the assessment is a direct one.
    assert_eq!(shape.owners, "");
    assert_eq!(
        shape.nodes,
        concat!(
            "module 0..90: owners [0] scope [] query assessments [] qualifications []\n",
            "class_definition 0..89: owners [1] scope [] query assessments [0] qualifications []\n",
            "function_definition 35..89: owners [2] scope [] query assessments [1] qualifications []\n",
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
    // expected: each function node projects its own owner.
    assert_eq!(shape.owners, concat!("0: owners [2]\n", "1: owners [3]\n",));
    assert_eq!(
        shape.nodes,
        concat!(
            "source_file 0..58: owners [0] scope [] query assessments [] qualifications []\n",
            "mod_item 0..57: owners [1] scope [] query assessments [] qualifications []\n",
            "function_item 22..31: owners [2] scope [] query assessments [] qualifications []\n",
            "function_item 46..55: owners [3] scope [] query assessments [] qualifications []\n",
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
    // expected: the `body_statement`, the `private` call and the method all project the
    // method's owner.
    assert_eq!(shape.owners, "0: owners [2]\n");
    assert_eq!(
        shape.nodes,
        concat!(
            "program 0..39: owners [0] scope [] query assessments [] qualifications []\n",
            "class 0..38: owners [1] scope [] query assessments [] qualifications []\n",
            "body_statement 16..34: owners [2] scope [] query assessments [] qualifications []\n",
            "call 16..34: owners [2] scope [] query assessments [] qualifications []\n",
            "method 24..34: owners [2] scope [] query assessments [] qualifications []\n",
        )
    );
}

#[cfg(feature = "c")]
#[test]
fn direct_assessments_before_the_pending_scope() {
    let shape = shape(
        LANG::C,
        "#if A\nint f(int values[2]);\nint f(int x);\n/**@fn int f(int x)*/\n/**@fn int f(int x)*/\n#endif\n",
    );
    let ambiguous = (Resolution::Unresolved(UnresolvedReason::Ambiguous), 2);
    assert_eq!(shape.associations, [ambiguous, ambiguous]);
    let named = "Exact named matching awaits supported signature grammar";
    assert_eq!(
        shape.assessments,
        [
            named,
            named,
            "Recognized declaration requires a semantic projection"
        ]
    );
    assert_eq!(shape.unreached, 0);
    // expected: each signature reference is ambiguous over `f(int x)` at 28..41
    // (the exact match) and the complex `f(int values[2])` at 6..27, and files
    // one pending assessment on both owners (0 for the first reference, 1 for
    // the second). Both declarations sit in `#if A`, whose pending scope holds
    // assessment 2. An owner lists its direct assessments in creation order and
    // then its pending scope: [0 1 2], never [2 0 1]. Each declaration has one
    // conditional qualification however many references reach it, and each
    // reference comment one of its own. Ordered by node start, the candidate
    // records at 6..27 and 28..41 (0 and 1) precede the reference records of
    // the comments further down (2 and 3).
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 declaration 6..27: associations [0 1] assessments [0 1 2] qualifications [0]\n",
            "2 declaration 28..41: associations [0 1] assessments [0 1 2] qualifications [1]\n",
        )
    );
    // expected: both associations list the exact match (owner 2) before the
    // complex candidate (owner 1).
    assert_eq!(
        shape.owners,
        concat!("0: owners [2 1]\n", "1: owners [2 1]\n",)
    );
    // expected: a declaration node's own scope is only assessment 2; its query
    // adds the owner's two direct assessments in front.
    assert_eq!(
        shape.nodes,
        concat!(
            "translation_unit 0..93: owners [0] scope [] query assessments [] qualifications []\n",
            "preproc_if 0..92: pending scope [2] query assessments [2] qualifications []\n",
            "declaration 6..27: owners [1] scope [2] query assessments [0 1 2] qualifications [0]\n",
            "declaration 28..41: owners [2] scope [2] query assessments [0 1 2] qualifications [1]\n",
        )
    );
}

#[cfg(feature = "cpp")]
#[test]
fn recovered_candidate_keeps_its_pending_query() {
    let RecoveredShape { shape, recovered } = recovered_shape(
        LANG::Cpp,
        "#if FLAG\nvoid f(int x = );\n#endif\nvoid f(void);\n/**@fn f*/",
    );
    // `void f(int x = );` is a syntax error the grammar recovers from.
    assert!(recovered);
    assert_eq!(
        shape.associations,
        [(Resolution::Unresolved(UnresolvedReason::Ambiguous), 2)]
    );
    let projection = "Recognized declaration requires a semantic projection";
    assert_eq!(
        shape.assessments,
        [
            "Complex signature awaits exact named matching",
            "Exact named matching awaits supported signature grammar",
            projection,
            projection,
        ]
    );
    assert_eq!(shape.unreached, 0);
    // expected: the recovered declaration at 9..26 is an owner whose node stays
    // pending. Its direct assessment is the reference's (1); its pending scope
    // is its own two (0, 3) and then the enclosing `preproc_if`'s (2). It
    // carries the Conditional and GrammarBoundary qualifications (0, 1).
    // `f(void)` at 34..47 has only the reference's assessment.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 declaration 9..26: associations [0] assessments [1 0 3 2] qualifications [0 1]\n",
            "2 declaration 34..47: associations [0] assessments [1] qualifications []\n",
        )
    );
    assert_eq!(shape.owners, "0: owners [1 2]\n");
    // expected: the pending declaration node answers with its scope [0 3 2],
    // without the owner's direct assessment, and with both qualifications.
    assert_eq!(
        shape.nodes,
        concat!(
            "translation_unit 0..58: owners [0] scope [] query assessments [] qualifications []\n",
            "preproc_if 0..33: pending scope [2] query assessments [2] qualifications []\n",
            "declaration 9..26: pending scope [0 3 2] query assessments [0 3 2] qualifications [0 1]\n",
            "declaration 34..47: owners [2] scope [] query assessments [1] qualifications []\n",
        )
    );
}

#[cfg(feature = "elixir")]
#[test]
fn pending_value_above_two_function_clauses() {
    let shape = shape(
        LANG::Elixir,
        "defmodule M do\n  @doc false\n  def f(0), do: 0\n  def f(n), do: n\nend\n",
    );
    assert_eq!(shape.associations, [(Resolution::Resolved, 1)]);
    assert_eq!(
        shape.assessments,
        ["Elixir documentation attribute value awaits decoding"]
    );
    assert_eq!(shape.unreached, 0);
    // expected: `@doc false` is a value the adapter does not decode yet, so its
    // document's assessment is filed directly on the group of the two clauses.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 call 0..67: associations [] assessments [] qualifications []\n",
            "2 group of 2: associations [0] assessments [0] qualifications []\n",
        )
    );
    assert_eq!(shape.owners, "0: owners [2]\n");
    // expected: both clause nodes answer for the group and read its assessment.
    assert_eq!(
        shape.nodes,
        concat!(
            "source 0..68: owners [0] scope [] query assessments [] qualifications []\n",
            "call 0..67: owners [1] scope [] query assessments [] qualifications []\n",
            "call 30..45: owners [2] scope [] query assessments [0] qualifications []\n",
            "call 48..63: owners [2] scope [] query assessments [0] qualifications []\n",
        )
    );
}

/// The fixture `perl-mixed.pl`: the two assessments the Perl reader files on
/// the file owner.
#[cfg(feature = "perl")]
#[test]
fn file_owner_lists_its_assessments_in_creation_order() {
    let source = crate::test_support::documentation::source("perl-mixed.pl");
    let parser = AnyParser::parse(LANG::Perl, source, None, None).unwrap();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    assert_eq!(
        assert_owner_queries_match_a_scan("perl-mixed.pl", &index, parser.ts_tree()),
        0
    );
    let reasons: Vec<_> = index
        .assessments()
        .map(|assessment| assessment.get().reason())
        .collect();
    assert_eq!(
        reasons,
        [
            "Perl data section is not read for POD blocks",
            "POD block mixes documentation with comment regions",
        ]
    );
    // expected: the file is the only owner. It owns the POD document's
    // association and lists both assessments in creation order.
    assert_eq!(
        owner_dump(&index),
        "0 file: associations [0] assessments [0 1] qualifications []\n"
    );
    assert_eq!(association_dump(&index), "0: owners [0]\n");
    // expected: the assessments are filed on the file owner, not on the root
    // node's pending scope, so the root's projection has an empty scope while
    // its query reads the owner's two.
    let root = node_dump(&index, parser.ts_tree());
    assert_eq!(
        root.lines().next(),
        Some("source_file 0..121: owners [0] scope [] query assessments [0 1] qualifications []")
    );
}

#[cfg(feature = "c")]
#[test]
fn owner_named_through_two_candidate_lists() {
    let shape = shape(
        LANG::C,
        "int f(int x);\nint f(int x);\nint f(int values[2]);\nint f(int values[2]);\n\
         /** @fn f */\n/**@fn int f(int x)*/\n/** @fn f */\n",
    );
    let ambiguous = (Resolution::Unresolved(UnresolvedReason::Ambiguous), 4);
    assert_eq!(shape.associations, [ambiguous, ambiguous, ambiguous]);
    let named = "Exact named matching awaits supported signature grammar";
    assert_eq!(shape.assessments, [named, named, named]);
    assert_eq!(shape.unreached, 0);
    // expected: the two exact `f(int x)` at 0..13 and 14..27 and the two complex
    // `f(int values[2])` at 28..49 and 50..71 are the four candidates of the
    // plain name. References 0 and 2 name `f`; reference 1 gives a signature,
    // whose exact matches are the first two and whose complex candidates are
    // the last two. So every declaration is reached through the name's list
    // (associations 0 and 2) and through one of the signature's two lists
    // (association 1), and lists the three in index order, never [0 2 1]. Each
    // reference files one pending assessment on all four, in creation order.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 declaration 0..13: associations [0 1 2] assessments [0 1 2] qualifications []\n",
            "2 declaration 14..27: associations [0 1 2] assessments [0 1 2] qualifications []\n",
            "3 declaration 28..49: associations [0 1 2] assessments [0 1 2] qualifications []\n",
            "4 declaration 50..71: associations [0 1 2] assessments [0 1 2] qualifications []\n",
        )
    );
    // expected: the name's list and the signature's two lists both give the
    // four owners in source order.
    assert_eq!(
        shape.owners,
        concat!(
            "0: owners [1 2 3 4]\n",
            "1: owners [1 2 3 4]\n",
            "2: owners [1 2 3 4]\n",
        )
    );
    assert_eq!(
        shape.nodes,
        concat!(
            "translation_unit 0..120: owners [0] scope [] query assessments [] qualifications []\n",
            "declaration 0..13: owners [1] scope [] query assessments [0 1 2] qualifications []\n",
            "declaration 14..27: owners [2] scope [] query assessments [0 1 2] qualifications []\n",
            "declaration 28..49: owners [3] scope [] query assessments [0 1 2] qualifications []\n",
            "declaration 50..71: owners [4] scope [] query assessments [0 1 2] qualifications []\n",
        )
    );
}

/// The nodes of `kind` in `tree`, in preorder.
#[cfg(any(feature = "javascript", feature = "mozjs"))]
fn nodes_of<'t>(tree: &'t tree_sitter::Tree, kind: &str) -> Vec<tree_sitter::Node<'t>> {
    preorder(tree)
        .into_iter()
        .filter(|node| node.kind() == kind)
        .collect()
}

/// `node_owners` of `node`, which must succeed.
#[cfg(any(feature = "javascript", feature = "mozjs"))]
fn owners_of<'i, 's>(
    index: &'i DocumentationIndex<'s>,
    node: tree_sitter::Node<'_>,
) -> Vec<FactRef<'i, Owner<'s>>> {
    index
        .node_owners(crate::Node::from_tree_sitter(node))
        .unwrap_or_else(|error| panic!("{} {:?}: {error}", node.kind(), node.byte_range()))
        .collect()
}

/// `node_associations` of `node`, which must succeed.
#[cfg(any(feature = "javascript", feature = "mozjs"))]
fn associations_of<'i, 's>(
    index: &'i DocumentationIndex<'s>,
    node: tree_sitter::Node<'_>,
) -> Vec<FactRef<'i, Association<'s>>> {
    let query = index
        .node_associations(crate::Node::from_tree_sitter(node))
        .unwrap_or_else(|error| panic!("{} {:?}: {error}", node.kind(), node.byte_range()));
    assert!(!query.projection_pending(), "{}", node.kind());
    query.associations().collect()
}

/// A documented `const a = 1;` and an undocumented `const b = 2;` in `language`:
/// the association names the declarator, and both the declaration and the
/// declarator answer every node query for that one owner.
#[cfg(any(feature = "javascript", feature = "mozjs"))]
fn documented_declarator_answers_for_itself(language: LANG) {
    let source = "/**audit*/\nconst a = 1;\nconst b = 2;\n";
    let shape = shape(language, source);
    assert_eq!(shape.associations, [(Resolution::Resolved, 1)]);
    assert_eq!(shape.assessments, Vec::<String>::new());
    assert_eq!(shape.unreached, 0);
    // expected: `a = 1` at 17..22 is the owner of the one association; the
    // undocumented `b = 2` at 30..35 is an owner of its own with none.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 variable_declarator 17..22: associations [0] assessments [] qualifications []\n",
            "2 variable_declarator 30..35: associations [] assessments [] qualifications []\n",
        )
    );
    assert_eq!(shape.owners, "0: owners [1]\n");
    // expected: each lexical declaration and its declarator project the
    // declarator's owner, as the TypeScript `exported_constant` does.
    assert_eq!(
        shape.nodes,
        concat!(
            "program 0..37: owners [0] scope [] query assessments [] qualifications []\n",
            "lexical_declaration 11..23: owners [1] scope [] query assessments [] qualifications []\n",
            "variable_declarator 17..22: owners [1] scope [] query assessments [] qualifications []\n",
            "lexical_declaration 24..36: owners [2] scope [] query assessments [] qualifications []\n",
            "variable_declarator 30..35: owners [2] scope [] query assessments [] qualifications []\n",
        )
    );
    let parser = AnyParser::parse(language, source.as_bytes().to_vec(), None, None).unwrap();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let tree = parser.ts_tree();
    let [documented, undocumented] = nodes_of(tree, "lexical_declaration")[..] else {
        panic!("two declarations");
    };
    let [first, second] = nodes_of(tree, "variable_declarator")[..] else {
        panic!("two declarators");
    };
    let association = index.associations().next().unwrap();
    let owner = index.associated_owner(association, 0).unwrap();
    assert!(matches!(owner.get(), Owner::Node(node) if node.node().as_tree_sitter() == first));
    for node in [documented, first] {
        assert_eq!(owners_of(&index, node), [owner], "{}", node.kind());
        assert_eq!(
            associations_of(&index, node),
            [association],
            "{}",
            node.kind()
        );
    }
    let other = owners_of(&index, undocumented);
    assert_eq!(other.len(), 1);
    assert_ne!(other[0], owner);
    assert_eq!(owners_of(&index, second), other);
    for node in [undocumented, second] {
        assert_eq!(associations_of(&index, node), [], "{}", node.kind());
    }
}

#[cfg(feature = "javascript")]
#[test]
fn javascript_documented_declarator_answers_for_itself() {
    documented_declarator_answers_for_itself(LANG::Javascript);
}

#[cfg(feature = "mozjs")]
#[test]
fn mozjs_documented_declarator_answers_for_itself() {
    documented_declarator_answers_for_itself(LANG::Mozjs);
}

/// `const a = 1, b = 2;` under one JSDoc comment: the first declarator is the
/// one owner, and only it and the declaration answer for it.
#[cfg(any(feature = "javascript", feature = "mozjs"))]
fn first_of_two_declarators_owns_the_comment(language: LANG) {
    let shape = shape(language, "/**audit*/\nconst a = 1, b = 2;\n");
    assert_eq!(shape.associations, [(Resolution::Resolved, 1)]);
    assert_eq!(shape.unreached, 0);
    // expected: the owner is `a = 1` at 17..22; `b = 2` at 24..29 is no owner.
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 variable_declarator 17..22: associations [0] assessments [] qualifications []\n",
        )
    );
    assert_eq!(shape.owners, "0: owners [1]\n");
    // expected: the declaration and its first declarator project the owner;
    // the second declarator projects nothing.
    assert_eq!(
        shape.nodes,
        concat!(
            "program 0..31: owners [0] scope [] query assessments [] qualifications []\n",
            "lexical_declaration 11..30: owners [1] scope [] query assessments [] qualifications []\n",
            "variable_declarator 17..22: owners [1] scope [] query assessments [] qualifications []\n",
        )
    );
}

#[cfg(feature = "javascript")]
#[test]
fn javascript_first_of_two_declarators_owns_the_comment() {
    first_of_two_declarators_owns_the_comment(LANG::Javascript);
}

#[cfg(feature = "mozjs")]
#[test]
fn mozjs_first_of_two_declarators_owns_the_comment() {
    first_of_two_declarators_owns_the_comment(LANG::Mozjs);
}

/// `export const` in JSDoc: the `export_statement` wrapper copies the
/// declaration's projection, which names the declarator.
#[cfg(any(feature = "javascript", feature = "mozjs"))]
fn exported_declarator_answers_for_itself(language: LANG) {
    let shape = shape(language, "/**audit*/\nexport const e = 3;\n");
    assert_eq!(shape.associations, [(Resolution::Resolved, 1)]);
    assert_eq!(shape.unreached, 0);
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 variable_declarator 24..29: associations [0] assessments [] qualifications []\n",
        )
    );
    assert_eq!(shape.owners, "0: owners [1]\n");
    // expected: the export statement, the lexical declaration and the declarator
    // all project the declarator's owner, as in TypeScript.
    assert_eq!(
        shape.nodes,
        concat!(
            "program 0..31: owners [0] scope [] query assessments [] qualifications []\n",
            "export_statement 11..30: owners [1] scope [] query assessments [] qualifications []\n",
            "lexical_declaration 18..30: owners [1] scope [] query assessments [] qualifications []\n",
            "variable_declarator 24..29: owners [1] scope [] query assessments [] qualifications []\n",
        )
    );
}

#[cfg(feature = "javascript")]
#[test]
fn javascript_exported_declarator_answers_for_itself() {
    exported_declarator_answers_for_itself(LANG::Javascript);
}

#[cfg(feature = "mozjs")]
#[test]
fn mozjs_exported_declarator_answers_for_itself() {
    exported_declarator_answers_for_itself(LANG::Mozjs);
}

/// [`exported_constant`] in a TSX file, which takes the TypeScript projection.
#[cfg(feature = "typescript")]
#[test]
fn tsx_exported_constant() {
    let shape = shape(LANG::Tsx, "/** d */ export const x = 1;\n");
    assert_eq!(shape.associations, [(Resolution::Resolved, 1)]);
    assert_eq!(shape.unreached, 0);
    assert_eq!(
        shape.dump,
        concat!(
            "0 file: associations [] assessments [] qualifications []\n",
            "1 variable_declarator 22..27: associations [0] assessments [] qualifications []\n",
        )
    );
    assert_eq!(shape.owners, "0: owners [1]\n");
    assert_eq!(
        shape.nodes,
        concat!(
            "program 0..29: owners [0] scope [] query assessments [] qualifications []\n",
            "export_statement 9..28: owners [1] scope [] query assessments [] qualifications []\n",
            "lexical_declaration 16..28: owners [1] scope [] query assessments [] qualifications []\n",
            "variable_declarator 22..27: owners [1] scope [] query assessments [] qualifications []\n",
        )
    );
}
