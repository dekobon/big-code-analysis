use big_code_analysis_ast::Node;
use big_code_analysis_ast::documentation::{
    Assessment, Content, DocumentationIndex, FactError, FactRef, Owner, OwnerError, Profile,
    QualificationSubject, SourceError, SourcePiece, UnresolvedReason,
};
use std::collections::{HashMap, HashSet};

use super::observation::{self, Event, observed};
use super::{
    Check, MAX_QUERIES,
    identity::{self, References, address},
    maps, repeat as comparison, require,
};

fn selected(length: usize, count: usize, selector: u8) -> Vec<usize> {
    if length == 0 {
        return Vec::new();
    }
    let mut selected = vec![length - 1];
    for n in 0..count - 1 {
        let at = (usize::from(selector) + n * length / count) % length;
        if !selected.contains(&at) {
            selected.push(at);
        }
    }
    selected
}

#[allow(clippy::too_many_lines)] // One bounded pass validates each retained fact family.
pub(super) fn check(
    index: &DocumentationIndex<'_>,
    tree: &tree_sitter::Tree,
    source: &[u8],
) -> Check {
    let coverage = maps::Coverage::new(tree, source);
    for fragment in index.facts().fragments() {
        coverage.pieces(fragment.get().source().pieces())?;
        if let Some(node) = fragment.get().node() {
            require(
                node.node().as_tree_sitter().into_raw().tree == tree.root_node().into_raw().tree,
                "fragment evidence is foreign",
            )?;
            require(
                node.node().end_byte() <= source.len(),
                "fragment evidence bounds",
            )?;
        }
    }
    let mut last = None;
    let mut mapped = None;
    let mut references = References::default();
    // Every map origin must lie in its own document's fragments, or a mapping
    // onto another document's identical bytes would pass.
    let mut fragment_pieces = Vec::new();
    for document in index.documents() {
        let key = index
            .document_order(document)
            .map_err(|_| "document order key")?;
        require(
            last.is_none_or(|last| last <= key),
            "documents out of source order",
        )?;
        last = Some(key);
        require(
            document.get().fragment_count() > 0,
            "document has no fragments",
        )?;
        let mut fragment_end = 0;
        fragment_pieces.clear();
        for at in 0..document.get().fragment_count() {
            let fragment = index
                .document_fragment(document, at)
                .map_err(|_| "document fragment navigation")?;
            let pieces = fragment.get().source().pieces();
            if let Some(node) = fragment.get().node() {
                references.insert(document, node);
            }
            require(
                pieces
                    .first()
                    .is_some_and(|piece| piece.range().start >= fragment_end),
                "document fragment order",
            )?;
            fragment_end = pieces.last().ok_or("empty fragment")?.range().end;
            fragment_pieces.extend(pieces.iter().map(SourcePiece::range));
        }
        require(
            index
                .document_fragment(document, document.get().fragment_count())
                .err()
                == Some(FactError::MissingRecord),
            "missing fragment accepted",
        )?;
        let complete = index
            .complete_text(document)
            .map_err(|_| "same-index text handle rejected")?;
        match (document.get().content(), complete) {
            (Content::Complete(content), Some(complete)) => {
                require(
                    complete.text() == content.text() && complete.mappings() == content.mappings(),
                    "retained text differs",
                )?;
                maps::validate(complete, &coverage, &fragment_pieces)?;
                mapped = Some(complete);
            }
            (Content::Complete(_), None) => return Err("complete text unavailable"),
            (_, Some(_)) => return Err("noncomplete state flattened to text"),
            (_, None) => {}
        }
        if let Some(cleaned) = index
            .source_cleaned_text(document)
            .map_err(|_| "cleaned text handle")?
        {
            maps::validate(cleaned, &coverage, &fragment_pieces)?;
        }
    }
    if let Some(complete) = mapped {
        maps::queries(complete, source.last().copied().unwrap_or(0))?;
    }
    for owner in index.facts().owners() {
        match owner.get() {
            Owner::Slot(slot) => {
                coverage.pieces(slot.source().pieces())?;
                index.slot_enclosing(owner).map_err(|_| "slot enclosure")?;
            }
            Owner::Group(group) => {
                for piece in group.pieces() {
                    coverage.pieces(piece.source().pieces())?;
                }
            }
            Owner::Node(_) | Owner::File(_) => {}
            _ => return Err("unhandled owner variant"),
        }
    }
    associations(index)?;
    qualifications(index, &references)?;
    for assessment in index.assessments() {
        require(
            !assessment.get().reason().is_empty(),
            "assessment reason absent",
        )?;
        index
            .assessed_document(assessment)
            .map_err(|_| "assessment document navigation")?;
    }
    for evidence in index.evidence() {
        index
            .evidence_fragment(evidence)
            .map_err(|_| "candidate evidence navigation")?;
    }
    owner_queries(index, source.first().copied().unwrap_or(0))?;
    node_queries(index, &preorder(tree), source.last().copied().unwrap_or(0))
}

fn owner_anchor(owner: &Owner<'_>) -> (usize, usize) {
    match owner {
        Owner::Node(node) | Owner::File(node) => (node.node().start_byte(), 0),
        Owner::Slot(slot) => (slot.source().pieces()[0].range().start, slot.ordinal()),
        Owner::Group(group) => (group.scope().node().start_byte(), 0),
        _ => (0, 0),
    }
}

fn associations(index: &DocumentationIndex<'_>) -> Check {
    let mut last = None;
    for association in index.associations() {
        let document = index
            .associated_document(association)
            .map_err(|_| "association document navigation")?;
        let key = index
            .document_order(document)
            .map_err(|_| "association document order")?;
        let anchor = if association.get().owner_count() == 0 {
            (0, 0)
        } else {
            owner_anchor(
                index
                    .associated_owner(association, 0)
                    .map_err(|_| "association owner navigation")?
                    .get(),
            )
        };
        require(
            last.is_none_or(|last| last <= (key, anchor)),
            "associations out of source order",
        )?;
        last = Some((key, anchor));
        for at in 0..association.get().owner_count() {
            index
                .associated_owner(association, at)
                .map_err(|_| "association owner navigation")?;
        }
        require(
            index
                .associated_owner(association, association.get().owner_count())
                .err()
                == Some(FactError::MissingRecord),
            "missing owner accepted",
        )?;
        require(
            Some(association.get().convention().profile()) == index.profile(),
            "association convention",
        )?;
    }
    Ok(())
}

fn qualifications<'s>(index: &DocumentationIndex<'s>, references: &References<'s>) -> Check {
    let owners = comparison::ordinals(index.facts().owners());
    let documents = comparison::ordinals(index.documents());
    let mut by_document: HashMap<_, Vec<_>> = HashMap::new();
    let mut identities = HashSet::new();
    let mut last = None;
    for qualification in index.qualifications() {
        let fact = qualification.get();
        let document = index
            .qualified_document(qualification)
            .map_err(|_| "qualified document")?;
        let owner = index
            .qualified_owner(qualification)
            .map_err(|_| "qualified owner")?;
        // A candidate record describes its owner and a reference record its
        // document: exactly one subject each.
        let subject = match (owner, document) {
            (Some(owner), None) => {
                require(
                    fact.subject() == QualificationSubject::Candidate,
                    "qualification subject identity",
                )?;
                identity::candidate(owner.get(), fact.node())?;
                (
                    0,
                    *owners
                        .get(&address(owner))
                        .ok_or("qualified owner unenumerated")?,
                )
            }
            (None, Some(document)) => {
                require(
                    fact.subject() == QualificationSubject::Reference,
                    "qualification subject identity",
                )?;
                references.validate(document, fact.node())?;
                by_document
                    .entry(address(document))
                    .or_default()
                    .push(qualification);
                (
                    1,
                    *documents
                        .get(&address(document))
                        .ok_or("qualification refers to unenumerated document")?,
                )
            }
            _ => return Err("qualification has not exactly one subject"),
        };
        let rank = match fact.reason() {
            UnresolvedReason::Conditional => 0,
            UnresolvedReason::GrammarBoundary => 1,
            _ => return Err("unknown qualification reason"),
        };
        require(
            identities.insert((subject, rank)),
            "qualification identity repeated",
        )?;
        let key = (
            fact.node().node().start_byte(),
            fact.node().node().end_byte(),
            subject,
            rank,
        );
        require(
            last.is_none_or(|last| last <= key),
            "qualifications out of order",
        )?;
        last = Some(key);
    }
    for document in index.documents() {
        let expected = by_document.remove(&address(document)).unwrap_or_default();
        require(
            index
                .document_qualifications(document)
                .map_err(|_| "document qualification lookup")?
                .eq(expected),
            "document qualification adjacency",
        )?;
    }
    require(
        by_document.is_empty(),
        "qualification refers to unenumerated document",
    )
}

/// Each assessment of a prepared query is a record of the index, listed once.
fn distinct_assessments<'i, 's>(
    assessments: impl Iterator<Item = FactRef<'i, Assessment<'s>>>,
    all: &HashSet<FactRef<'i, Assessment<'s>>>,
) -> Check {
    let mut seen = HashSet::new();
    for assessment in assessments {
        require(
            all.contains(&assessment),
            "query assessment outside the index",
        )?;
        require(seen.insert(assessment), "query assessment repeated")?;
    }
    Ok(())
}

fn owner_queries(index: &DocumentationIndex<'_>, selector: u8) -> Check {
    let owners: Vec<_> = index.facts().owners().collect();
    let assessments: HashSet<_> = index.assessments().collect();
    for at in selected(owners.len(), MAX_QUERIES / 2, selector) {
        let owner = owners[at];
        let query = observed(Event::OwnerQuery, index.owner_associations(owner))
            .map_err(|_| "same-index owner rejected")?;
        let mut expected = Vec::new();
        for association in index.associations() {
            for position in 0..association.get().owner_count() {
                if index
                    .associated_owner(association, position)
                    .map_err(|_| "owner membership")?
                    == owner
                {
                    expected.push(association);
                }
            }
        }
        let associated = !expected.is_empty();
        require(
            query.associations().len() == expected.len(),
            "owner association count",
        )?;
        require(
            query.associations().eq(expected),
            "owner association adjacency",
        )?;
        let mut expected = Vec::new();
        for qualification in index.qualifications() {
            if index
                .qualified_owner(qualification)
                .map_err(|_| "qualification owner")?
                == Some(owner)
            {
                expected.push(qualification);
            }
        }
        require(
            query.qualifications().len() == expected.len(),
            "owner qualification count",
        )?;
        require(
            query.qualifications().eq(expected),
            "owner qualification adjacency",
        )?;
        require(
            !query.projection_pending(),
            "concrete owner projection pending",
        )?;
        for assessment in query.assessments() {
            index
                .assessed_document(assessment)
                .map_err(|_| "owner assessment foreign")?;
        }
        distinct_assessments(query.assessments(), &assessments)?;
        if associated {
            node_owner_answers_for_itself(index, owner)?;
        }
    }
    Ok(())
}

/// The node an association's `Owner::Node` names projects that owner: a
/// consumer holding the owner's node can ask the index about it. A recovered
/// Doxygen declaration stays a name candidate while its own node is pending.
fn node_owner_answers_for_itself<'i, 's>(
    index: &'i DocumentationIndex<'s>,
    owner: FactRef<'i, Owner<'s>>,
) -> Check {
    let Owner::Node(node) = owner.get() else {
        return Ok(());
    };
    let answer = observed(Event::NodeOwners, index.node_owners(node.node()));
    node_owner_answer(
        index,
        owner,
        answer.map(|mut owners| owners.any(|projected| projected == owner)),
    )
}

/// Judges what `node_owners` answered for the node of `owner`: `Ok(found)`
/// when it gave owners, `found` being whether `owner` is among them. A
/// pending answer needs independent evidence of a recovered Doxygen
/// candidate: the profile, recovered syntax at the node, and the owner's
/// `GrammarBoundary` candidate qualification.
pub(super) fn node_owner_answer<'i, 's>(
    index: &'i DocumentationIndex<'s>,
    owner: FactRef<'i, Owner<'s>>,
    answer: Result<bool, OwnerError>,
) -> Check {
    match answer {
        Ok(found) => require(found, "owner node does not project its owner"),
        Err(OwnerError::PendingOwner) => require(
            recovered_doxygen_candidate(index, owner)?,
            "pending node owner is not a recovered Doxygen candidate",
        ),
        Err(_) => Err("owner node has no projection"),
    }
}

fn recovered_doxygen_candidate<'i, 's>(
    index: &'i DocumentationIndex<'s>,
    owner: FactRef<'i, Owner<'s>>,
) -> Result<bool, &'static str> {
    let Owner::Node(node) = owner.get() else {
        return Ok(false);
    };
    if index.profile() != Some(Profile::Doxygen) || !node.node().has_error() {
        return Ok(false);
    }
    for qualification in index.qualifications() {
        if qualification.get().subject() == QualificationSubject::Candidate
            && qualification.get().reason() == UnresolvedReason::GrammarBoundary
            && index
                .qualified_owner(qualification)
                .map_err(|_| "qualification owner")?
                == Some(owner)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn preorder(tree: &tree_sitter::Tree) -> Vec<tree_sitter::Node<'_>> {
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

#[allow(clippy::too_many_lines)] // One arm per projection state, each checking all three node queries.
fn node_queries(
    index: &DocumentationIndex<'_>,
    nodes: &[tree_sitter::Node<'_>],
    selector: u8,
) -> Check {
    let assessments: HashSet<_> = index.assessments().collect();
    for at in selected(nodes.len(), MAX_QUERIES / 2, selector) {
        let node = Node::from_tree_sitter(nodes[at]);
        let projection = observed(Event::NodeProjection, index.node_projection(node));
        if let Ok(projection) = &projection {
            distinct_assessments(projection.assessments(), &assessments)?;
        }
        match projection {
            Err(OwnerError::UnsupportedOwner) => {
                require(
                    matches!(
                        observed(Event::NodeAssociations, index.node_associations(node)),
                        Err(OwnerError::UnsupportedOwner)
                    ),
                    "unsupported projection query",
                )?;
                require(
                    matches!(
                        observed(Event::NodeOwners, index.node_owners(node)),
                        Err(OwnerError::UnsupportedOwner)
                    ),
                    "unsupported owners query",
                )?;
            }
            Ok(projection) if projection.pending() => {
                require(
                    projection.owners().len() == 0 && projection.assessments().next().is_some(),
                    "pending projection lost assessment",
                )?;
                require(
                    matches!(
                        observed(Event::NodeOwners, index.node_owners(node)),
                        Err(OwnerError::PendingOwner)
                    ),
                    "pending owners query",
                )?;
                let query = observed(Event::NodeAssociations, index.node_associations(node))
                    .map_err(|_| "pending query must remain inspectable")?;
                require(
                    query.projection_pending() && query.assessments().next().is_some(),
                    "pending query flattened to empty",
                )?;
                require(
                    query.associations().len() == 0 && query.associations().next().is_none(),
                    "pending query lists associations",
                )?;
                require(
                    query.assessments().eq(projection.assessments()),
                    "pending query assessments differ from the scope",
                )?;
                let mut qualified = HashSet::new();
                require(
                    query.qualifications().len() == query.qualifications().count()
                        && query
                            .qualifications()
                            .all(|qualification| qualified.insert(qualification)),
                    "pending query qualifications",
                )?;
            }
            Ok(projection) => {
                let owners: Vec<_> = projection.owners().collect();
                let enumerated = observed(Event::NodeOwners, index.node_owners(node))
                    .map_err(|_| "known projection owners")?;
                require(
                    projection.owners().len() == owners.len() && enumerated.len() == owners.len(),
                    "projection owner count",
                )?;
                require(
                    enumerated.eq(owners.iter().copied()),
                    "projection owner enumeration",
                )?;
                match owners.len() {
                    0 => require(
                        matches!(
                            observed(Event::NodeAssociations, index.node_associations(node)),
                            Err(OwnerError::UnsupportedOwner)
                        ),
                        "empty projection query",
                    )?,
                    1 => {
                        let query =
                            observed(Event::NodeAssociations, index.node_associations(node))
                                .map_err(|_| "known node query")?;
                        let expected =
                            observed(Event::OwnerQuery, index.owner_associations(owners[0]))
                                .map_err(|_| "known owner query")?;
                        require(
                            query.associations().len() == expected.associations().len()
                                && query.qualifications().len() == expected.qualifications().len(),
                            "node-owner count agreement",
                        )?;
                        require(!query.projection_pending(), "known node query pending")?;
                        require(
                            query.associations().eq(expected.associations()),
                            "node-owner association agreement",
                        )?;
                        require(
                            query.assessments().eq(expected.assessments()),
                            "node-owner pending agreement",
                        )?;
                        require(
                            query.qualifications().eq(expected.qualifications()),
                            "node-owner qualification agreement",
                        )?;
                    }
                    _ => require(
                        matches!(
                            observed(Event::NodeAssociations, index.node_associations(node)),
                            Err(OwnerError::MultipleOwners)
                        ),
                        "multi-owner projection query",
                    )?,
                }
            }
            _ => return Err("canonical cursor node rejected"),
        }
    }
    Ok(())
}

/// Reject cloned-tree nodes and shifted or edited node views.
pub(super) fn reject_foreign_and_noncanonical_nodes(
    index: &DocumentationIndex<'_>,
    tree: &tree_sitter::Tree,
) -> Check {
    let cloned = tree.clone();
    require(
        matches!(
            index.node_projection(Node::from_tree_sitter(cloned.root_node())),
            Err(OwnerError::Source(SourceError::ForeignTree))
        ),
        "cloned tree accepted",
    )?;
    observation::record(Event::CloneRejected);
    let shifted = tree.root_node_with_offset(1, tree_sitter::Point::new(0, 1));
    require(
        matches!(
            index.node_projection(Node::from_tree_sitter(shifted)),
            Err(OwnerError::Source(SourceError::NoncanonicalNode))
        ),
        "shifted node accepted",
    )?;
    observation::record(Event::ShiftRejected);
    let mut edited = tree.root_node();
    edited.edit(&tree_sitter::InputEdit {
        start_byte: 0,
        old_end_byte: 0,
        new_end_byte: 1,
        start_position: tree_sitter::Point::new(0, 0),
        old_end_position: tree_sitter::Point::new(0, 0),
        new_end_position: tree_sitter::Point::new(0, 1),
    });
    require(
        matches!(
            index.node_projection(Node::from_tree_sitter(edited)),
            Err(OwnerError::Source(SourceError::NoncanonicalNode))
        ),
        "edited node accepted",
    )?;
    observation::record(Event::EditRejected);
    Ok(())
}

#[allow(clippy::too_many_lines)] // Compare each public record family in observed order.
pub(super) fn repeat<'s>(first: &DocumentationIndex<'s>, second: &DocumentationIndex<'s>) -> Check {
    let a = first.options();
    let b = second.options();
    require(
        first.source() == second.source()
            && first.profile() == second.profile()
            && first.capability() == second.capability()
            && first.context().logical_filename() == second.context().logical_filename()
            && a.profile() == b.profile()
            && a.unbound_evidence() == b.unbound_evidence()
            && a.directive_evidence() == b.directive_evidence(),
        "nondeterministic index context/options",
    )?;
    require(
        first.documents().len() == second.documents().len()
            && first.associations().len() == second.associations().len()
            && first.facts().fragments().len() == second.facts().fragments().len()
            && first.facts().owners().len() == second.facts().owners().len()
            && first.assessments().len() == second.assessments().len()
            && first.evidence().len() == second.evidence().len()
            && first.qualifications().len() == second.qualifications().len(),
        "nondeterministic record count",
    )?;
    for (left, right) in first.facts().fragments().zip(second.facts().fragments()) {
        identity::evidence(left.get().node(), right.get().node())?;
        require(
            left.get().source() == right.get().source() && left.get().form() == right.get().form(),
            "nondeterministic retained fragments",
        )?;
    }
    let first_owners = comparison::ordinals(first.facts().owners());
    let second_owners = comparison::ordinals(second.facts().owners());
    comparison::owners(first, second, &first_owners, &second_owners)?;
    let first_documents = comparison::ordinals(first.documents());
    let second_documents = comparison::ordinals(second.documents());
    let first_fragments = comparison::ordinals(first.facts().fragments());
    let second_fragments = comparison::ordinals(second.facts().fragments());
    for (left, right) in first.documents().zip(second.documents()) {
        require(
            first
                .document_order(left)
                .map_err(|_| "first document order")?
                == second
                    .document_order(right)
                    .map_err(|_| "second document order")?,
            "nondeterministic document order",
        )?;
        require(
            left.get().composition() == right.get().composition()
                && left.get().role() == right.get().role()
                && left.get().fragment_count() == right.get().fragment_count(),
            "nondeterministic composition",
        )?;
        for at in 0..left.get().fragment_count() {
            let a = first
                .document_fragment(left, at)
                .map_err(|_| "first fragment")?;
            let b = second
                .document_fragment(right, at)
                .map_err(|_| "second fragment")?;
            comparison::corresponding(a, b, &first_fragments, &second_fragments)?;
            require(
                a.get().source() == b.get().source() && a.get().form() == b.get().form(),
                "nondeterministic fragments",
            )?;
        }
        match (left.get().content(), right.get().content()) {
            (Content::Complete(a), Content::Complete(b)) => require(
                a.text() == b.text() && a.mappings() == b.mappings(),
                "nondeterministic complete content",
            )?,
            (Content::Unavailable(a), Content::Unavailable(b)) => {
                require(a == b, "nondeterministic unavailable reason")?;
            }
            (a, b) => require(
                std::mem::discriminant(a) == std::mem::discriminant(b),
                "nondeterministic content state",
            )?,
        }
        comparison::complete(
            first
                .source_cleaned_text(left)
                .map_err(|_| "first cleaned text")?,
            second
                .source_cleaned_text(right)
                .map_err(|_| "second cleaned text")?,
        )?;
        require(
            second.complete_text(left).err() == Some(FactError::ForeignIndex),
            "foreign document accepted",
        )?;
    }
    for (left, right) in first.associations().zip(second.associations()) {
        identity::evidence(left.get().binding(), right.get().binding())?;
        identity::evidence(
            Some(left.get().lexical_scope()),
            Some(right.get().lexical_scope()),
        )?;
        require(
            left.get().resolution() == right.get().resolution()
                && left.get().convention() == right.get().convention()
                && left.get().publication() == right.get().publication()
                && left.get().owner_count() == right.get().owner_count(),
            "nondeterministic association",
        )?;
        let a = first
            .associated_document(left)
            .map_err(|_| "first associated document")?;
        let b = second
            .associated_document(right)
            .map_err(|_| "second associated document")?;
        comparison::corresponding(a, b, &first_documents, &second_documents)?;
        require(
            first
                .document_order(a)
                .map_err(|_| "first associated order")?
                == second
                    .document_order(b)
                    .map_err(|_| "second associated order")?,
            "nondeterministic association document",
        )?;
        for position in 0..left.get().owner_count() {
            let a = first
                .associated_owner(left, position)
                .map_err(|_| "first associated owner")?;
            let b = second
                .associated_owner(right, position)
                .map_err(|_| "second associated owner")?;
            require(
                first_owners.get(&address(a)) == second_owners.get(&address(b)),
                "nondeterministic association owner identity",
            )?;
        }
        require(
            second.associated_document(left).err() == Some(FactError::ForeignIndex),
            "foreign association accepted",
        )?;
    }
    for (left, right) in first.qualifications().zip(second.qualifications()) {
        let a = left.get();
        let b = right.get();
        require(
            a.subject() == b.subject() && a.reason() == b.reason(),
            "nondeterministic qualifications",
        )?;
        identity::evidence(Some(a.node()), Some(b.node()))?;
        let a = first
            .qualified_owner(left)
            .map_err(|_| "first qualified owner")?
            .map(|owner| first_owners[&address(owner)]);
        let b = second
            .qualified_owner(right)
            .map_err(|_| "second qualified owner")?
            .map(|owner| second_owners[&address(owner)]);
        require(a == b, "nondeterministic qualification owner identity")?;
        let a = first
            .qualified_document(left)
            .map_err(|_| "first qualified document")?;
        let b = second
            .qualified_document(right)
            .map_err(|_| "second qualified document")?;
        match (a, b) {
            (Some(a), Some(b)) => {
                comparison::corresponding(a, b, &first_documents, &second_documents)?;
                require(
                    first
                        .document_order(a)
                        .map_err(|_| "first qualified order")?
                        == second
                            .document_order(b)
                            .map_err(|_| "second qualified order")?,
                    "nondeterministic qualification document identity",
                )?;
            }
            (None, None) => {}
            _ => return Err("nondeterministic qualification document identity"),
        }
    }
    for (left, right) in first.assessments().zip(second.assessments()) {
        let a = left.get();
        let b = right.get();
        require(
            a.axis() == b.axis() && a.reason() == b.reason(),
            "nondeterministic assessments",
        )?;
        identity::evidence(a.node(), b.node())?;
        let a = first
            .assessed_document(left)
            .map_err(|_| "first assessed document")?
            .map(|document| first.document_order(document))
            .transpose()
            .map_err(|_| "first assessed order")?;
        let b = second
            .assessed_document(right)
            .map_err(|_| "second assessed document")?
            .map(|document| second.document_order(document))
            .transpose()
            .map_err(|_| "second assessed order")?;
        require(a == b, "nondeterministic assessment document identity")?;
    }
    for (left, right) in first.evidence().zip(second.evidence()) {
        require(
            left.get().disposition() == right.get().disposition(),
            "nondeterministic evidence disposition",
        )?;
        let a = first
            .evidence_fragment(left)
            .map_err(|_| "first evidence fragment")?;
        let b = second
            .evidence_fragment(right)
            .map_err(|_| "second evidence fragment")?;
        comparison::corresponding(a, b, &first_fragments, &second_fragments)?;
        require(
            a.get().source() == b.get().source(),
            "nondeterministic evidence source",
        )?;
    }
    if let Some(owner) = first.facts().owners().next() {
        require(
            matches!(
                second.owner_associations(owner),
                Err(OwnerError::Fact(FactError::ForeignIndex))
            ),
            "foreign owner accepted",
        )?;
    }
    if let Some(assessment) = first.assessments().next() {
        require(
            second.assessed_document(assessment).err() == Some(FactError::ForeignIndex),
            "foreign assessment accepted",
        )?;
    }
    if let Some(qualification) = first.qualifications().next() {
        require(
            second.qualified_document(qualification).err() == Some(FactError::ForeignIndex),
            "foreign qualification accepted",
        )?;
    }
    if let Some(evidence) = first.evidence().next() {
        require(
            second.evidence_fragment(evidence).err() == Some(FactError::ForeignIndex),
            "foreign candidate evidence accepted",
        )?;
    }
    observation::record(Event::Repeat);
    Ok(())
}
