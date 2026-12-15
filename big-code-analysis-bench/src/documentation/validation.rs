//! Untimed semantic and grammar-shape checks for the documentation workloads.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::fixtures::{
    AdditionalFixture, FANOUT_TEXT_WORDS, Fixture, INNER_WIDTH, OriginalFixture as O, WIDTH_UNIT,
};
use super::{HarnessError, Parsed, SourceProbe, failure, require};
use big_code_analysis_ast::documentation::{
    AssessmentAxis, Content, DocumentationIndex, DocumentationOptions, OriginView, Owner,
    Resolution, UnresolvedReason,
};
use big_code_analysis_ast::tree_sitter::{Node, Point};

/// Canonical parse nodes by kind and byte range, so two kinds that share a
/// range never overwrite each other.
pub(super) type Nodes<'s> = HashMap<(&'static str, usize, usize), Node<'s>>;

pub(super) fn node_at<'s>(
    nodes: &Nodes<'s>,
    kind: &'static str,
    range: Range<usize>,
) -> Result<Node<'s>, HarnessError> {
    nodes
        .get(&(kind, range.start, range.end))
        .copied()
        .ok_or_else(|| HarnessError(format!("canonical {kind} at {range:?} absent")))
}

/// A single canonical traversal supplies identity without per-output parent walks.
pub(super) fn index_nodes<'s>(walk: &[(Node<'s>, usize)]) -> Nodes<'s> {
    walk.iter()
        .map(|&(node, _)| ((node.kind(), node.start_byte(), node.end_byte()), node))
        .collect()
}

/// The last `function_item` in walk order.
pub(super) fn last_function<'s>(walk: &[(Node<'s>, usize)]) -> Option<Node<'s>> {
    walk.iter()
        .map(|&(node, _)| node)
        .rfind(|node| node.kind() == "function_item")
}

pub(super) fn documents(
    index: &DocumentationIndex<'_>,
    count: usize,
    fragments: usize,
    owners: usize,
    expected: &str,
) -> Result<(), HarnessError> {
    require(index.documents().len() == count, "document count")?;
    require(index.associations().len() == count, "association count")?;
    for association in index.associations() {
        require(
            association.get().resolution() == Resolution::Resolved,
            "resolved association",
        )?;
        require(
            association.get().owner_count() == owners,
            "owner edge count",
        )?;
        let document = index.associated_document(association).map_err(failure)?;
        require(
            document.get().fragment_count() == fragments,
            "fragment count",
        )?;
        let text = index
            .complete_text(document)
            .map_err(failure)?
            .ok_or("complete text absent")?;
        require(text.text() == expected, "complete text mismatch")?;
        let mut end = 0;
        for portion in text.origins(0..expected.len()).map_err(failure)? {
            require(portion.output().range().start == end, "map coverage start")?;
            end = portion.output().range().end;
            if let OriginView::Copied(piece) = portion.origin() {
                require(
                    piece.bytes() == &expected.as_bytes()[portion.output().range()],
                    "copied origin bytes",
                )?;
            }
        }
        require(end == expected.len(), "map coverage end")?;
        for position in 0..owners {
            let owner = index
                .associated_owner(association, position)
                .map_err(failure)?;
            let query = index.owner_associations(owner).map_err(failure)?;
            require(
                query.associations().collect::<Vec<_>>() == [association],
                "owner association adjacency",
            )?;
        }
    }
    Ok(())
}

/// Records the pending query on the last function returns: two per
/// populated ancestor scope for the ancestry ladder, two otherwise.
pub(super) fn pending_output(fixture: Fixture, size: usize) -> usize {
    if fixture == Fixture::Additional(AdditionalFixture::PendingAncestry) {
        2 * size
    } else {
        2
    }
}

/// The records the last document's qualification query yields: its
/// reference's, of which only a reference inside the conditional has one.
pub(super) fn document_qualification_output(fixture: Fixture) -> usize {
    usize::from(fixture == Fixture::Additional(AdditionalFixture::QualifiedPairs))
}

pub(super) fn fixture(
    probe: &SourceProbe,
    size: usize,
    parsed: &Parsed,
    nodes: &[(Node<'_>, usize)],
    index: &DocumentationIndex<'_>,
) -> Result<(), HarnessError> {
    match probe.fixture {
        Fixture::Rust(_) => super::rust_validation::validate(probe, size, parsed, nodes, index),
        Fixture::Original(fixture) => original_fixture(fixture, size, parsed, nodes, index),
        Fixture::Additional(fixture) => {
            additional_fixture(probe, fixture, size, parsed, nodes, index)
        }
    }
}

#[allow(clippy::too_many_lines)] // Explicit independent expected outcomes for the finite fixture inventory.
fn additional_fixture(
    probe: &SourceProbe,
    fixture: AdditionalFixture,
    size: usize,
    parsed: &Parsed,
    nodes: &[(Node<'_>, usize)],
    index: &DocumentationIndex<'_>,
) -> Result<(), HarnessError> {
    use AdditionalFixture as A;

    let count = |kind| nodes.iter().filter(|(node, _)| node.kind() == kind).count();
    require(
        parsed.tree().root_node().has_error() == (fixture == A::RecoveryDepth),
        format!("{}: parse shape", probe.id),
    )?;
    match fixture {
        A::Ranges => {
            documents(index, size, 1, 1, "audit")?;
            width_unit_ranges(size, parsed, index)?;
        }
        A::Prepared => {
            documents(index, 1, size, 1, &vec!["a"; size].join("\n"))?;
            let doc = index.documents().next().ok_or("document absent")?;
            let text = index
                .complete_text(doc)
                .map_err(failure)?
                .ok_or("text absent")?;
            require(text.mappings().len() == size * 2 - 1, "prepared map count")?;
            let portions: Vec<_> = text
                .origins(size * 2 - 2..size * 2 - 1)
                .map_err(failure)?
                .collect();
            require(portions.len() == 1, "late map K")?;
            let OriginView::Copied(piece) = portions[0].origin() else {
                return Err("late map not copied".into());
            };
            require(
                piece.range() == ((size - 1) * 5 + 3..(size - 1) * 5 + 4),
                "late map source range",
            )?;
            require(
                nodes.iter().any(|(node, _)| {
                    node.kind() == "function_item" && node.start_byte() == 5 * size
                }),
                "prepared function anchor",
            )?;
        }
        A::InlineSpans => documents(index, 1, 1, 1, &vec!["`x`"; size].join(" "))?,
        A::GatheredDisposition => {
            require(index.documents().len() == 1, "gathered document count")?;
            require(
                index
                    .documents()
                    .next()
                    .is_some_and(|d| d.get().fragment_count() == size + 1),
                "gathered fragment count",
            )?;
        }
        A::ComplexSignatures => {
            require(
                index.documents().len() == 0 && count("declaration") == size / 16 + 1,
                "complex declaration shape",
            )?;
            require(
                index
                    .assessments()
                    .filter(|a| a.get().reason() == "Complex signature awaits exact named matching")
                    .count()
                    == size / 16,
                "complex signature pending count",
            )?;
        }
        A::GoFold => require(
            index.documents().len() == 0 && count("field_declaration") == size / 16 + 1,
            "go fold shape",
        )?,
        A::TextBudgetBoundary => documents(index, 1, 1, 1, &"abcd".repeat(size * 2))?,
        A::RubyFold => documents(index, 1, 1, 1, "audit")?,
        A::TrailingEnumerators => {
            documents(index, size, 1, 1, "audit")?;
            require(count("enumerator") == size, "trailing enumerator width")?;
            for association in index.associations() {
                let owner = index.associated_owner(association, 0).map_err(failure)?;
                require(
                    matches!(owner.get(), Owner::Node(node) if node.node().kind() == "enumerator"),
                    "a trailing comment documents the enumerator before its comma",
                )?;
            }
        }
        A::MultilineAdjacentRanges => {
            documents(index, 1, 1, 1, &vec!["audit"; size].join("\n"))?;
            bytewise_ranges(size, parsed, index)?;
        }
        A::QualifiedCandidates
        | A::QualifiedReferences
        | A::QualifiedUnrelated
        | A::QualifiedPairs => {
            qualifications(fixture, size, index)?;
        }
        A::PendingAncestry | A::PendingLate => {
            let leaf = last_function(nodes).ok_or("pending query leaf absent")?;
            let query = index
                .node_associations(big_code_analysis_ast::Node::from_tree_sitter(leaf))
                .map_err(failure)?;
            require(
                query.assessments().count() == pending_output(Fixture::Additional(fixture), size),
                "pending output K",
            )?;
            require(count("mod_item") == size, "pending lexical depth")?;
            require(
                index.assessments().len()
                    == if fixture == A::PendingAncestry {
                        3 * size
                    } else {
                        3
                    },
                "pending retained count",
            )?;
        }
        A::WideDepth => {
            documents(index, INNER_WIDTH, 1, 1, "audit")?;
            require(
                count("mod_item") == size && count("function_item") == INNER_WIDTH,
                "wide-depth shape",
            )?;
        }
        A::CommentRunDepth => {
            documents(index, 1, size, 1, &vec!["a"; size].join("\n"))?;
            require(count("mod_item") == size, "comment-run depth")?;
        }
        A::RecoveryDepth => {
            require(
                count("field_declaration") == size + INNER_WIDTH - 1,
                "nested struct fields plus recovery sibling width",
            )?;
            require(count("struct_specifier") == size, "recovery struct depth")?;
            require(
                nodes.iter().any(|(node, depth)| {
                    node.kind() == "field_declaration_list"
                        && node.has_error()
                        && node.child_count() >= 64
                        && *depth >= size
                }),
                "deep recovered sibling parent absent",
            )?;
            require(
                index.documents().len() == INNER_WIDTH,
                "recovery document count",
            )?;
            super::attachment_validation::validate(fixture, size, parsed, nodes, index)?;
        }
        A::ConditionalDepth => {
            require(
                count("struct_specifier") == size && count("preproc_if") == size,
                "conditional structure depth",
            )?;
            require(index.documents().len() == 1, "conditional document count")?;
            super::attachment_validation::validate(fixture, size, parsed, nodes, index)?;
        }
        A::NoMatchingTarget => {
            require(count("declaration") == size, "unrelated named declarations")?;
            require(
                index.associations().len() == 1,
                "unmatched-reference association count",
            )?;
            require(
                index.associations().next().is_some_and(|a| {
                    a.get().resolution()
                        == Resolution::Unresolved(UnresolvedReason::NoMatchingTarget)
                        && a.get().owner_count() == 0
                }),
                "valid NoMatchingTarget outcome",
            )?;
        }
        A::Rejected | A::Directives => evidence(fixture, size, parsed, index)?,
        A::ReferenceDiagonal => reference_diagonal(size, index)?,
        A::TemplateSlotsDiagonal => wrapper_diagonal(size, nodes, index, "template_declaration")?,
        A::ModifierSlotsDiagonal => wrapper_diagonal(size, nodes, index, "if_modifier")?,
        A::TrailingMembersAfterComma => trailing_members(size, nodes, index)?,
    }
    Ok(())
}

/// The restricted parse of `size` width units, one included range each.
/// A unit `///audit\nfn f() {}\n` holds two rows, and its `///audit` comment
/// is one piece inside the unit's range.
fn width_unit_ranges(
    size: usize,
    parsed: &Parsed,
    index: &DocumentationIndex<'_>,
) -> Result<(), HarnessError> {
    let unit = WIDTH_UNIT.len();
    let ranges = parsed.tree().included_ranges();
    require(ranges.len() == size, "ranges included range count")?;
    for (at, range) in ranges.iter().enumerate() {
        require(
            range.start_byte == at * unit
                && range.end_byte == (at + 1) * unit
                && range.start_point == Point::new(2 * at, 0)
                && range.end_point == Point::new(2 * at + 2, 0),
            "ranges included range coordinates",
        )?;
    }
    let fragments = index.facts().fragments();
    require(fragments.len() == size, "ranges fragment count")?;
    for (at, fragment) in fragments.enumerate() {
        let source = fragment.get().source();
        require(
            !source.has_excluded_gap()
                && matches!(
                    source.pieces(),
                    [piece] if piece.range() == (at * unit..at * unit + "///audit".len())
                ),
            "ranges fragment pieces",
        )?;
    }
    Ok(())
}

/// The restricted parse of the multi-line block comment, one included range
/// per byte: the comment is one fragment of one piece per byte.
fn bytewise_ranges(
    size: usize,
    parsed: &Parsed,
    index: &DocumentationIndex<'_>,
) -> Result<(), HarnessError> {
    let source = parsed.source();
    let ranges = parsed.tree().included_ranges();
    // expected: `/**\n` (4), `size` rows ` * audit\n` (9 each), `*/\n` (3)
    // and `class C {}` (10).
    require(
        source.len() == 9 * size + 17 && ranges.len() == source.len(),
        "multiline adjacent ranges included range count",
    )?;
    let mut point = Point::new(0, 0);
    for (at, range) in ranges.iter().enumerate() {
        let start = point;
        point = if source[at] == b'\n' {
            Point::new(point.row + 1, 0)
        } else {
            Point::new(point.row, point.column + 1)
        };
        require(
            range.start_byte == at
                && range.end_byte == at + 1
                && range.start_point == start
                && range.end_point == point,
            "multiline adjacent ranges included range coordinates",
        )?;
    }
    let mut fragments = index.facts().fragments();
    let fragment = fragments
        .next()
        .ok_or("multiline adjacent ranges fragment absent")?;
    // expected: the comment from `/**` to `*/` is 4 + 9 * size + 2 bytes.
    let pieces = fragment.get().source().pieces();
    require(
        fragments.next().is_none()
            && !fragment.get().source().has_excluded_gap()
            && pieces.len() == 9 * size + 6
            && pieces
                .iter()
                .enumerate()
                .all(|(at, piece)| piece.range() == (at..at + 1)),
        "multiline adjacent ranges fragment pieces",
    )
}

/// `size` references, each ambiguous between the same `size` conditional
/// candidates. The `size * size` logical owner edges are checked by count on
/// every association; only the first and the last association's owners are
/// read.
fn reference_diagonal(size: usize, index: &DocumentationIndex<'_>) -> Result<(), HarnessError> {
    use big_code_analysis_ast::documentation::QualificationSubject;
    require(
        index.documents().len() == size && index.associations().len() == size,
        "diagonal D/A counts",
    )?;
    for association in index.associations() {
        require(
            association.get().resolution() == Resolution::Unresolved(UnresolvedReason::Ambiguous)
                && association.get().owner_count() == size,
            "diagonal association resolution/owner count",
        )?;
    }
    for document in index.documents() {
        require(
            index
                .document_qualifications(document)
                .map_err(failure)?
                .len()
                == 0,
            "diagonal document qualifications",
        )?;
    }
    require(
        index.qualifications().len() == size,
        "diagonal qualification output Q",
    )?;
    for q in index.qualifications() {
        require(
            index.qualified_owner(q).map_err(failure)?.is_some()
                && index.qualified_document(q).map_err(failure)?.is_none()
                && q.get().subject() == QualificationSubject::Candidate
                && q.get().reason() == UnresolvedReason::Conditional,
            "diagonal candidate record",
        )?;
    }
    let first = index
        .associations()
        .next()
        .ok_or("diagonal association absent")?;
    let last = index
        .associations()
        .last()
        .ok_or("diagonal association absent")?;
    let owners = |association| {
        (0..size)
            .map(|position| index.associated_owner(association, position))
            .collect::<Result<Vec<_>, _>>()
            .map_err(failure)
    };
    let candidates = owners(first)?;
    require(
        owners(last)? == candidates,
        "diagonal references name one candidate list",
    )?;
    require(
        candidates.iter().collect::<HashSet<_>>().len() == size,
        "diagonal candidates are distinct",
    )
}

/// `size` trailing `///<x` rows after the comma of `A`, beside `size` `/**/`
/// comments, in one `enumerator_list`: each row is its own document of one
/// fragment and text `x`, and every association names `A`, the enumerator
/// before the comma.
fn trailing_members(
    size: usize,
    nodes: &[(Node<'_>, usize)],
    index: &DocumentationIndex<'_>,
) -> Result<(), HarnessError> {
    let count = |kind| nodes.iter().filter(|(node, _)| node.kind() == kind).count();
    require(count("enumerator_list") == 1, "trailing members enum count")?;
    // `P0`..`P31`, `X`, `A` and `B`; the `/**/` and `///<x` comments.
    require(count("enumerator") == 35, "trailing members enumerators")?;
    require(count("comment") == 2 * size, "trailing members comments")?;
    // The search for the comma's enumerator walks back from `A` over the
    // siblings before it, so the `size` ordinary comments must stand there.
    let list = nodes
        .iter()
        .find(|(node, _)| node.kind() == "enumerator_list")
        .map(|(node, _)| *node)
        .ok_or("trailing members enum list absent")?;
    let source = index.source();
    let mut cursor = list.walk();
    let children: Vec<_> = list.children(&mut cursor).collect();
    let a = children
        .iter()
        .position(|child| child.kind() == "enumerator" && &source[child.byte_range()] == b"A")
        .ok_or("trailing members enumerator `A` absent")?;
    // `X`, its comma, then the comments: the `size + 2` siblings before `A`.
    let before = a
        .checked_sub(size + 2)
        .map_or(&[][..], |start| &children[start..a]);
    require(
        matches!(
            before,
            [x, comma, comments @ ..]
                if &source[x.byte_range()] == b"X"
                    && comma.kind() == ","
                    && comments.iter().all(|comment| {
                        comment.kind() == "comment" && &source[comment.byte_range()] == b"/**/"
                    })
        ),
        "trailing members comments stand between `X,` and `A`",
    )?;
    require(
        index.assessments().len() == 0,
        "trailing members assessments",
    )?;
    require(
        index.documents().len() == size && index.associations().len() == size,
        "trailing members D/A counts",
    )?;
    let mut owners = HashSet::new();
    for association in index.associations() {
        require(
            association.get().resolution() == Resolution::Resolved
                && association.get().owner_count() == 1,
            "trailing members association resolution/owner count",
        )?;
        let document = index.associated_document(association).map_err(failure)?;
        let text = index
            .complete_text(document)
            .map_err(failure)?
            .ok_or("complete text absent")?;
        require(
            document.get().fragment_count() == 1 && text.text() == "x",
            "trailing members document text",
        )?;
        let owner = index.associated_owner(association, 0).map_err(failure)?;
        require(
            matches!(
                owner.get(),
                Owner::Node(node)
                    if node.node().kind() == "enumerator"
                        && &index.source()[node.node().byte_range()] == b"A"
            ),
            "a trailing member documents the enumerator before its comma",
        )?;
        owners.insert(owner);
    }
    require(owners.len() == 1, "trailing members share one owner")
}

/// `size` nested `wrapper` nodes over one declaration of `size` slots, and
/// no document: the outermost and the innermost wrapper each stand for all
/// `size` slot owners.
fn wrapper_diagonal(
    size: usize,
    nodes: &[(Node<'_>, usize)],
    index: &DocumentationIndex<'_>,
    wrapper: &str,
) -> Result<(), HarnessError> {
    let wrappers: Vec<_> = nodes
        .iter()
        .map(|&(node, _)| node)
        .filter(|node| node.kind() == wrapper)
        .collect();
    require(wrappers.len() == size, "diagonal wrapper depth")?;
    require(index.documents().len() == 0, "diagonal document count")?;
    // Pre-order: the first wrapper encloses every other, the last none.
    for node in [wrappers.first(), wrappers.last()] {
        let node = node.ok_or("diagonal wrapper absent")?;
        require(
            index
                .node_owners(big_code_analysis_ast::Node::from_tree_sitter(*node))
                .map_err(failure)?
                .len()
                == size,
            "diagonal wrapper owner width",
        )?;
    }
    Ok(())
}

fn qualifications(
    fixture: AdditionalFixture,
    size: usize,
    index: &DocumentationIndex<'_>,
) -> Result<(), HarnessError> {
    use big_code_analysis_ast::documentation::QualificationSubject;
    // Documents, owners per association, candidate records, reference
    // records. A candidate has one record however many references reach
    // it, and only a reference inside the conditional has one of its own.
    let (documents, owners, candidates, references) = match fixture {
        AdditionalFixture::QualifiedCandidates => (1, size, size, 0),
        AdditionalFixture::QualifiedReferences => (size, 2, 2, 0),
        AdditionalFixture::QualifiedUnrelated => (size, 1, size, 0),
        AdditionalFixture::QualifiedPairs => (size, 1, size, size),
        _ => {
            return Err(HarnessError(format!(
                "{fixture:?} is not a qualification fixture"
            )));
        }
    };
    require(
        index.documents().len() == documents && index.associations().len() == documents,
        "qualification D/A counts",
    )?;
    require(
        index.qualifications().len() == candidates + references,
        "qualification output Q",
    )?;
    let reference_records = usize::from(references > 0);
    for association in index.associations() {
        require(
            association.get().owner_count() == owners,
            "qualification edge count",
        )?;
        let doc = index.associated_document(association).map_err(failure)?;
        require(
            index.document_qualifications(doc).map_err(failure)?.len() == reference_records,
            "document qualification adjacency",
        )?;
        for q in index.document_qualifications(doc).map_err(failure)? {
            require(
                index.qualified_document(q).map_err(failure)? == Some(doc),
                "qualification document identity",
            )?;
        }
        let expected_resolution = if owners > 1 {
            UnresolvedReason::Ambiguous
        } else {
            UnresolvedReason::Conditional
        };
        require(
            association.get().resolution() == Resolution::Unresolved(expected_resolution),
            "qualified association resolution",
        )?;
        for position in 0..owners {
            let owner = index
                .associated_owner(association, position)
                .map_err(failure)?;
            require(
                index
                    .owner_associations(owner)
                    .map_err(failure)?
                    .qualifications()
                    .len()
                    == 1,
                "candidate owner qualification adjacency",
            )?;
        }
    }
    let (mut candidate_records, mut reference_records) = (0, 0);
    for q in index.qualifications() {
        let owner = index.qualified_owner(q).map_err(failure)?;
        let document = index.qualified_document(q).map_err(failure)?;
        let subject = match (owner, document) {
            (Some(_), None) => {
                candidate_records += 1;
                QualificationSubject::Candidate
            }
            (None, Some(_)) => {
                reference_records += 1;
                QualificationSubject::Reference
            }
            _ => return Err("qualification has not exactly one subject".into()),
        };
        require(
            q.get().subject() == subject && q.get().reason() == UnresolvedReason::Conditional,
            "qualification kind",
        )?;
    }
    require(
        (candidate_records, reference_records) == (candidates, references),
        "qualification subjects",
    )
}

fn evidence(
    fixture: AdditionalFixture,
    size: usize,
    parsed: &Parsed,
    index: &DocumentationIndex<'_>,
) -> Result<(), HarnessError> {
    use big_code_analysis_ast::documentation::{CandidateDisposition, DocumentationContext};
    let rejected = fixture == AdditionalFixture::Rejected;
    let control = parsed.collect_with(
        &DocumentationContext::default(),
        &DocumentationOptions::default(),
    )?;
    require(
        control.evidence().len() == 0,
        "off control materialized evidence",
    )?;
    let expected = if rejected { size - 1 } else { size };
    require(
        index.evidence().len() == expected,
        "retained evidence count",
    )?;
    require(
        index.documents().len() == usize::from(rejected),
        "evidence document count",
    )?;
    if fixture == AdditionalFixture::Directives {
        require(
            index
                .evidence()
                .all(|e| e.get().disposition() == CandidateDisposition::Directive),
            "directive disposition",
        )?;
    } else {
        require(
            index
                .evidence()
                .all(|e| e.get().disposition() == CandidateDisposition::Superseded),
            "rejected disposition",
        )?;
        documents(&control, 1, 1, 1, "audit")?;
    }
    require(
        control.documents().len() == index.documents().len(),
        "retention changed selected documents",
    )?;
    Ok(())
}

fn shape(
    fixture: O,
    size: usize,
    parser: &Parsed,
    walk: &[(Node<'_>, usize)],
) -> Result<(), HarnessError> {
    let root = parser.tree().root_node();
    require(
        root.has_error() == matches!(fixture, O::WideError | O::Missing),
        format!("{}: parse error shape", fixture.as_str()),
    )?;
    let maximum = walk.iter().map(|(_, depth)| *depth).max().unwrap_or(0);
    let nodes = || walk.iter().map(|&(node, _)| node);
    let count = |kind| nodes().filter(|node| node.kind() == kind).count();
    match fixture {
        O::Depth => {
            require(
                count("mod_item") == size && maximum >= 2 * size,
                "module depth",
            )?;
        }
        O::Width => require(root.child_count() == size * 2, "sibling width")?,
        O::Fragments => require(count("comment") == size, "comment fragments")?,
        O::CSlots | O::FanoutFixedText => {
            require(count("identifier") == size, "declaration slots")?;
        }
        O::VisibleDeclaratorDepth => {
            require(
                count("array_declarator") == size && maximum >= size,
                "array depth",
            )?;
        }
        O::RubyModifiers => {
            require(
                count("if_modifier") == size && maximum >= size,
                "modifier depth",
            )?;
        }
        O::JavaUndocumented => {
            require(
                count("class_declaration") == size && maximum >= 2 * size,
                "class depth",
            )?;
        }
        O::PendingScope => require(count("function_item") == size, "pending scope functions")?,
        O::Names => require(count("function_definition") == size, "named functions")?,
        O::Missing => {
            require(
                nodes().filter(Node::is_missing).count() == 1 && maximum >= size,
                "missing token depth",
            )?;
        }
        O::WideError => {
            let error = nodes().find(Node::is_error).ok_or("wide ERROR absent")?;
            require(
                error.child_count() >= size && count("field_declaration") == size,
                "wide recovery fields",
            )?;
        }
        O::SingleLineLua
        | O::SingleLineJsdoc
        | O::SingleLinePhp
        | O::SingleLineRuby
        | O::SingleLineDoxygen
        | O::TextFixedFanout => {}
    }
    Ok(())
}

#[allow(clippy::too_many_lines)] // One explicit expected outcome per benchmark workload.
fn original_fixture(
    fixture: O,
    size: usize,
    parser: &Parsed,
    nodes: &[(Node<'_>, usize)],
    index: &DocumentationIndex<'_>,
) -> Result<(), HarnessError> {
    shape(fixture, size, parser, nodes)?;
    match fixture {
        O::Depth | O::RubyModifiers | O::VisibleDeclaratorDepth => {
            documents(index, 1, 1, 1, "audit")?;
        }
        O::Width => documents(index, size, 1, 1, "audit")?,
        O::Fragments => documents(index, 1, size, 1, &vec!["audit"; size].join("\n"))?,
        O::CSlots => documents(index, 1, 1, size, "audit")?,
        O::SingleLineLua | O::SingleLineRuby => {
            documents(index, 1, 1, 1, &"audit ".repeat(size))?;
        }
        O::SingleLineJsdoc | O::SingleLinePhp | O::SingleLineDoxygen => {
            documents(index, 1, 1, 1, &vec!["audit"; size].join(" "))?;
        }
        O::TextFixedFanout => documents(index, 1, 1, 2, &vec!["audit"; size].join(" "))?,
        O::FanoutFixedText => documents(
            index,
            1,
            1,
            size,
            &vec!["audit"; FANOUT_TEXT_WORDS].join(" "),
        )?,
        O::JavaUndocumented => {
            require(
                index.documents().len() == 0 && index.facts().owners().len() == size + 2,
                "undocumented owner count",
            )?;
        }
        O::Missing => {
            require(
                index.documents().len() == 0 && index.associations().len() == 0,
                "missing token output",
            )?;
        }
        O::WideError => {
            require(index.documents().len() == 1, "recovery document count")?;
            let association = index
                .associations()
                .next()
                .ok_or("recovery association absent")?;
            require(
                association.get().resolution()
                    == Resolution::Unresolved(UnresolvedReason::GrammarBoundary)
                    && association.get().owner_count() == 0,
                "recovery association state",
            )?;
        }
        O::PendingScope => {
            require(index.documents().len() == 1, "pending document count")?;
            let document = index.documents().next().ok_or("pending attribute absent")?;
            require(
                matches!(document.get().content(), Content::PendingAdapter)
                    && index.assessments().len() == 3,
                "pending state",
            )?;
            let last = last_function(nodes).ok_or("last function absent")?;
            let query = index
                .node_associations(big_code_analysis_ast::Node::from_tree_sitter(last))
                .map_err(failure)?;
            require(
                query.associations().len() == 0,
                "pending owner associations",
            )?;
            require(
                query
                    .assessments()
                    .map(|assessment| assessment.get().axis())
                    .collect::<Vec<_>>()
                    == [AssessmentAxis::Occurrence, AssessmentAxis::Publication],
                "pending assessment axes",
            )?;
        }
        O::Names => {
            require(
                index.documents().len() == size && index.associations().len() == size,
                "named D/A counts",
            )?;
            for (ordinal, association) in index.associations().enumerate() {
                require(
                    association.get().resolution() == Resolution::Resolved
                        && association.get().owner_count() == 1,
                    "named resolution",
                )?;
                let owner = index.associated_owner(association, 0).map_err(failure)?;
                let Owner::Node(node) = owner.get() else {
                    return Err("named owner is not a node".into());
                };
                require(
                    &parser.source()[node.node().byte_range()]
                        == format!("void f{ordinal}() {{}}").as_bytes(),
                    "named owner spelling",
                )?;
                let document = index.associated_document(association).map_err(failure)?;
                require(
                    index
                        .complete_text(document)
                        .map_err(failure)?
                        .ok_or("named text absent")?
                        .text()
                        == format!("@fn void f{ordinal}()"),
                    "named reference spelling",
                )?;
            }
        }
    }
    Ok(())
}
