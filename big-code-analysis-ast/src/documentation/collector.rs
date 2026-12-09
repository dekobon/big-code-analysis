//! Coordinated source-order traversal and immutable-index construction.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::budget::{CollectionBudget, WorkBudget};
use super::canonical::{CanonicalNodes, NodeId, Projection};
use super::recognition::{NativeRules, SourceRules};
use super::streaming::{markers, positional};
use super::text::TextError;
use super::*;
use crate::lang_helpers::tcl_scan::CommandScan;
use crate::{Ancestors, Checker, FoldCache, Node, SiblingCache};

mod assembly;
mod elixir;
mod irules;
#[cfg(test)]
mod irules_documentation_grammar;
mod pod;
mod pod_doubt;
mod pod_format;
mod pod_literal;
mod projections;
mod python;
pub(super) mod qualifications;
mod rust;
mod tcl;
mod tcl_rows;
#[cfg(any(test, feature = "test-support"))]
pub(super) use rust::{attribute_children, carrier_children};

enum Visit {
    Enter(NodeId, usize),
    Exit(NodeId, usize),
}

pub(crate) fn collect_typed<'s, T: Checker + crate::traits::LanguageInfo>(
    language: crate::LANG,
    tree: &'s tree_sitter::Tree,
    source: &'s [u8],
    context: &DocumentationContext,
    options: &DocumentationOptions,
) -> Result<DocumentationIndex<'s>, CollectionError> {
    let budget = CollectionBudget::default();
    budget.checkpoint()?;
    let grammar = language
        .tree_sitter_language()
        .map_err(|_| CollectionError::LanguageDisabled(language))?;
    let profile = options.profile.resolve(language)?;
    if *tree.language() != grammar {
        return Err(CollectionError::GrammarMismatch);
    }
    let root = tree.root_node();
    bounds(root, source.len())?;
    let source = SourceContext::with_budget(tree, source, &budget)?;
    let canonical = CanonicalNodes::new(source.node(root)?);
    // `bytes` polls at every `BYTE_INTERVAL` within one call, so one charge
    // for the whole name polls as often as one charge per character.
    let logical_filename = if let Some(filename) = &context.logical_filename {
        budget.bytes(filename.len())?;
        Some(filename.clone())
    } else {
        None
    };
    let mut builder = Builder::new(DocumentationIndex {
        source,
        facts: Facts::empty(),
        canonical,
        context: DocumentationContext { logical_filename },
        options: options.clone(),
        profile,
        capability: if profile == Profile::Helper {
            Capability::NoDeclarationModel
        } else {
            Capability::Partial
        },
        assessments: Vec::new(),
        evidence: Vec::new(),
        associations_by_owner: Vec::new(),
        assessments_by_owner: Vec::new(),
        owner_nodes: Vec::new(),
        documents_ordered: Vec::new(),
        associations_ordered: Vec::new(),
        source_cleaned: Vec::new(),
        qualifications: Vec::new(),
        qualifications_ordered: Vec::new(),
        qualifications_by_document: Vec::new(),
        qualifications_by_owner: Vec::new(),
    });
    let root_id = builder
        .index
        .canonical
        .insert(builder.index.source.node(root)?, None, 0);
    if profile != Profile::Helper {
        builder.add_owner(root_id, Owner::File(builder.index.source.node(root)?));
    }
    builder.walk::<T>(&budget)?;
    if profile == Profile::Elixir {
        builder.elixir_attributes(&budget)?;
    }
    if profile != Profile::Helper {
        builder.finish(&budget)?;
    }
    budget.checkpoint()?;
    Ok(builder.index)
}

fn bounds(node: tree_sitter::Node<'_>, length: usize) -> Result<(), CollectionError> {
    if node.start_byte() > node.end_byte() || node.end_byte() > length {
        Err(CollectionError::SourceBounds)
    } else {
        Ok(())
    }
}

struct Draft<'s> {
    fragments: Vec<FragmentId>,
    target: Option<NodeId>,
    scope: NodeId,
    binding: Option<NodeEvidence<'s>>,
    role: DocumentRole,
    unresolved: Option<UnresolvedReason>,
    pending: bool,
    gap: bool,
}

impl Draft<'_> {
    fn new(
        fragments: Vec<FragmentId>,
        target: Option<NodeId>,
        scope: NodeId,
        role: DocumentRole,
    ) -> Self {
        Self {
            fragments,
            target,
            scope,
            binding: None,
            role,
            unresolved: None,
            pending: false,
            gap: false,
        }
    }
}

struct Builder<'s> {
    index: DocumentationIndex<'s>,
    drafts: Vec<Draft<'s>>,
    pending_attributes: Vec<(NodeId, FragmentId, Option<NodeId>)>,
    rust_values: HashMap<FragmentId, rust::Value>,
    names: super::names::Names,
    /// The Tcl or iRules scan of the commands of the file's own level.
    commands: CommandScan,
    irules_selected: HashSet<NodeId>,
    irules_body_initial: HashSet<NodeId>,
    pod_doubt: pod_doubt::Doubt,
    /// The search for POD (Perl) or for declaring commands (Tcl, iRules)
    /// that the grammar may hide.
    hidden: UnreadSearch,
    /// The Tcl or iRules declaration bodies the walk is inside.
    open_bodies: usize,
    ruff_open: Vec<tcl::OpenProcedure<'s>>,
    shdoc: crate::lang_helpers::shdoc::Reading<'s>,
}

impl<'s> Builder<'s> {
    fn new(index: DocumentationIndex<'s>) -> Self {
        Self {
            index,
            drafts: Vec::new(),
            pending_attributes: Vec::new(),
            rust_values: HashMap::new(),
            names: super::names::Names::default(),
            commands: CommandScan::default(),
            irules_selected: HashSet::new(),
            irules_body_initial: HashSet::new(),
            pod_doubt: pod_doubt::Doubt::default(),
            hidden: UnreadSearch::default(),
            open_bodies: 0,
            ruff_open: Vec::new(),
            shdoc: crate::lang_helpers::shdoc::Reading::default(),
        }
    }
}

/// A search of the bytes behind the first recovery node, or other node the
/// grammar may misread, for what that node may hide from the walk. The bytes
/// are read once, in order, between the nodes the walk reads. The first find
/// gives the file one assessment on the node that started the search, and
/// the search ends.
#[derive(Debug, Default)]
struct UnreadSearch {
    node: Option<NodeId>,
    reason: &'static str,
    unread: Option<usize>,
}

impl UnreadSearch {
    /// Starts the search at `at` for `node`, unless a search has started.
    fn start(&mut self, node: NodeId, at: usize, reason: &'static str) {
        if self.node.is_none() {
            *self = Self {
                node: Some(node),
                reason,
                unread: Some(at),
            };
        }
    }

    /// The bytes still to search before `span`, while the search runs; the
    /// next call goes on behind `span`.
    fn advance(&mut self, span: &Range<usize>) -> Option<Range<usize>> {
        let from = self.unread?;
        self.unread = Some(from.max(span.end));
        Some(from..span.start)
    }

    /// Ends the search at a find: the node and the reason of the assessment.
    fn found(&mut self) -> (Option<NodeId>, &'static str) {
        self.unread = None;
        (self.node, self.reason)
    }
}

// `NativeRules::target` without the TS export/ambient exclusion: the owner
// test for a child of a wrapper.
fn wrapped_target<'s, T: Checker + crate::traits::LanguageInfo>(
    node: &Node<'s>,
    code: &[u8],
    ancestors: Ancestors<'s, '_>,
    budget: &CollectionBudget,
) -> Result<bool, SourceError> {
    match T::lang() {
        crate::LANG::Typescript => {
            crate::roles::typescript::doc_target_with_budget(node, code, ancestors, budget)
        }
        crate::LANG::Tsx => {
            crate::roles::tsx::doc_target_with_budget(node, code, ancestors, budget)
        }
        _ => NativeRules::<T>::target(node, code, ancestors, budget),
    }
}

// Counts the actual primary visits and owner classification requests.
crate::observation::counter!(visits, cfg(any(test, feature = "test-support")));
crate::observation::counter!(
    target_classifications,
    cfg(any(test, feature = "test-support"))
);
crate::observation::counter!(owner_projections, cfg(any(test, feature = "test-support")));
crate::observation::counter!(child_batches, cfg(any(test, feature = "test-support")));

impl<'s> Builder<'s> {
    fn add_owner(&mut self, id: NodeId, owner: Owner<'s>) -> OwnerId {
        owner_projections::record();
        let owner_id = self.push_owner(id, owner);
        self.index.canonical.nodes[id.0].projection = Projection::Ready(vec![owner_id]);
        owner_id
    }

    /// Appends an owner with its per-owner index rows, leaving `id`'s
    /// projection to the caller.
    fn push_owner(&mut self, id: NodeId, owner: Owner<'s>) -> OwnerId {
        let owner_id = OwnerId(self.index.facts.owners.len());
        self.index.facts.owners.push(owner);
        self.index.associations_by_owner.push(Vec::new());
        self.index.assessments_by_owner.push(Vec::new());
        self.index.qualifications_by_owner.push(Vec::new());
        self.index.owner_nodes.push(id);
        owner_id
    }

    /// Appends a document with its per-document index rows.
    fn push_document(
        &mut self,
        document: Document<'s>,
        source_cleaned: Option<Content<'s>>,
    ) -> DocumentId {
        let id = DocumentId(self.index.facts.documents.len());
        self.index.facts.documents.push(document);
        self.index.source_cleaned.push(source_cleaned);
        self.index.qualifications_by_document.push(Vec::new());
        id
    }

    fn assess(&mut self, assessment: Assessment<'s>) -> AssessmentId {
        let id = AssessmentId(self.index.assessments.len());
        self.index.assessments.push(assessment);
        id
    }

    /// Records a node's document-free assessment as pending work on `scope`.
    fn pend(
        &mut self,
        scope: NodeId,
        axis: AssessmentAxis,
        reason: &'static str,
        node: NodeEvidence<'s>,
    ) {
        let assessment = self.assess(Assessment {
            axis,
            reason,
            node: Some(node),
            document: None,
        });
        self.index.canonical.nodes[scope.0].pending.push(assessment);
    }

    /// Attaches an assessment to each owner, or to `fallback`'s pending work
    /// when there is none.
    fn attach(
        &mut self,
        assessment: AssessmentId,
        owners: &[OwnerId],
        fallback: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        for owner in owners {
            budget.step()?;
            self.index.assessments_by_owner[owner.0].push(assessment);
        }
        if owners.is_empty() {
            self.index.canonical.nodes[fallback.0]
                .pending
                .push(assessment);
        }
        Ok(())
    }

    /// Records pending work that belongs to the file: owner 0.
    fn file_pending(
        &mut self,
        node: Option<NodeEvidence<'s>>,
        axis: AssessmentAxis,
        reason: &'static str,
        document: Option<DocumentId>,
    ) {
        let assessment = self.assess(Assessment {
            axis,
            reason,
            node,
            document,
        });
        self.index.assessments_by_owner[0].push(assessment);
    }

    /// Ends the search for what the grammar may hide at a find, with one
    /// assessment for the file.
    fn hidden_found(&mut self) {
        let (node, reason) = self.hidden.found();
        let node = node.map(|id| self.index.canonical.nodes[id.0].evidence);
        self.file_pending(node, AssessmentAxis::Occurrence, reason, None);
    }

    #[allow(clippy::too_many_lines)] // Enter/exit visitor: one arm per profile hook.
    fn walk<T: Checker + crate::traits::LanguageInfo>(
        &mut self,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let mut stack = vec![Visit::Enter(NodeId(0), 0)];
        let mut chain = Vec::new();
        let folds = FoldCache::default();
        let mut siblings = SiblingCache::default();
        let root = Node::from_tree_sitter(self.index.canonical.nodes[0].evidence.node());
        let mut cursor = root.as_tree_sitter().walk();
        let mut children = Vec::new();
        let mut fields = Vec::new();
        let mut substitutions = 0usize;
        while let Some(visit) = stack.pop() {
            budget.step()?;
            match visit {
                Visit::Exit(id, depth) => {
                    chain.truncate(depth);
                    if self.index.profile == Profile::Shdoc {
                        let node = Node::from_tree_sitter(self.index.canonical.node(id));
                        if matches!(node.kind(), "command_substitution" | "process_substitution") {
                            substitutions -= 1;
                        }
                        // A function that Bash does not end here, or
                        // that holds the place where the shdoc scan
                        // stopped: its end is not confirmed.
                        if let Some(reason) = self.shdoc.leave(&node, budget)? {
                            self.index.canonical.nodes[id.0]
                                .qualification
                                .insert(reason);
                        }
                    }
                    if self.index.profile != Profile::Helper {
                        if self.index.profile == Profile::Irules {
                            self.irules_register(id, budget)?;
                            self.irules_body_assessment(id, budget)?;
                        }
                        self.finalize_projection(id, budget)?;
                    }
                    if self.index.profile == Profile::Ruff {
                        self.ruff_procedure(id, budget)?;
                        self.ruff_pending_forms(id, budget)?;
                    }
                    self.hidden_leave(id);
                    if self.index.profile == Profile::Rust
                        && matches!(
                            self.index.canonical.node(id).kind(),
                            "attribute_item" | "inner_attribute_item"
                        )
                    {
                        let node = Node::from_tree_sitter(self.index.canonical.node(id));
                        self.rust_attribute(id, &node, budget)?;
                    }
                    if self.index.profile == Profile::Doxygen {
                        self.propagate_complex_signature(id);
                    }
                }
                Visit::Enter(id, depth) => {
                    visits::record();
                    chain.truncate(depth);
                    let node = Node::from_tree_sitter(self.index.canonical.node(id));
                    bounds(node.as_tree_sitter(), self.index.source.bytes().len())?;
                    self.inherit_context(id, &node);
                    if self.index.profile == Profile::Ruff {
                        self.ruff_enter(id, budget)?;
                    }
                    self.hidden_enter(id, budget)?;
                    if self.index.profile == Profile::Shdoc {
                        if matches!(node.kind(), "command_substitution" | "process_substitution") {
                            substitutions += 1;
                        }
                        let comment = T::is_comment(&node);
                        self.shdoc
                            .enter(&self.index.source, &node, comment, budget)?;
                    }
                    if transparent_doc_context(self.index.profile, node.kind())
                        && let Some(parent) = self.index.canonical.nodes[id.0].parent
                    {
                        self.index.canonical.nodes[id.0].owner_context =
                            self.index.canonical.nodes[parent.0].owner_context;
                    }
                    let ancestors = Ancestors::for_walk(&chain, &node, &folds, &siblings);
                    super::budget::in_phase(
                        budget,
                        super::budget::WorkPhase::Classification,
                        || {
                            if self.index.profile == Profile::Helper {
                                return Ok(());
                            }
                            self.register::<T>(id, &node, ancestors, substitutions > 0, budget)?;
                            self.recognize::<T>(id, &node, ancestors, budget)
                        },
                    )?;
                    self.record_children::<T>(id, &mut cursor, &mut children, &mut fields, budget)?;
                    siblings.record_with_budget(&node, depth, children.iter().copied(), budget)?;
                    stack.push(Visit::Exit(id, depth));
                    for &child in self.index.canonical.children
                        [self.index.canonical.nodes[id.0].children.clone()]
                    .iter()
                    .rev()
                    {
                        budget.step()?;
                        stack.push(Visit::Enter(child, depth + 1));
                    }
                    chain.push(node);
                }
            }
        }
        debug_assert!(chain.is_empty());
        Ok(())
    }

    fn record_children<T: Checker>(
        &mut self,
        id: NodeId,
        cursor: &mut tree_sitter::TreeCursor<'s>,
        children: &mut Vec<Node<'s>>,
        fields: &mut Vec<Option<&'static str>>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        // bca: suppress(abc, cognitive, nexits) -- the canonical batch records fields, following targets and coverage barriers in one reverse pass.
        let node = self.index.canonical.node(id);
        children.clear();
        fields.clear();
        cursor.reset(node);
        let record_fields = fields_needed(self.index.profile, node.kind());
        if cursor.goto_first_child() {
            loop {
                budget.step()?;
                let child = cursor.node();
                bounds(child, self.index.source.bytes().len())?;
                children.push(Node::from_tree_sitter(child));
                fields.push(if record_fields {
                    field_requests::record();
                    cursor.field_name()
                } else {
                    None
                });
                if !cursor.goto_next_sibling() {
                    break;
                }
            }
        }
        child_batches::record();
        self.index
            .canonical
            .batch(id, children, &self.index.source, budget)?;
        let mut following = None;
        let mut next_start = None;
        let mut following_gap = false;
        for (&child, field) in self.index.canonical.children
            [self.index.canonical.nodes[id.0].children.clone()]
        .iter()
        .zip(fields)
        .rev()
        {
            budget.step()?;
            let record = &mut self.index.canonical.nodes[child.0];
            let child_node = Node::from_tree_sitter(record.evidence.node());
            let attribute = child_node.kind() == "attribute_item";
            let trivia = T::is_comment(&child_node) || attribute;
            if self.index.profile == Profile::Rust
                && trivia
                && let Some(start) = next_start
            {
                following_gap |= !self
                    .index
                    .source
                    .covers_with_budget(record.evidence.node().end_byte()..start, budget)?;
            }
            record.field = *field;
            record.following = following;
            record.following_gap = trivia && following_gap;
            next_start = Some(child_node.start_byte());
            if !trivia {
                following = Some(child);
                following_gap = false;
            } else if self.index.profile == Profile::Rust && !attribute {
                following_gap |= !self
                    .index
                    .source
                    .covers_with_budget(child_node.start_byte()..child_node.end_byte(), budget)?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // Distinct language-specific owner and wrapper projections share the canonical registration path.
    fn register<T: Checker + crate::traits::LanguageInfo>(
        &mut self,
        id: NodeId,
        node: &Node<'s>,
        ancestors: Ancestors<'s, '_>,
        in_substitution: bool,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        if id.0 == 0 || self.shdoc.text() {
            return Ok(());
        }
        budget.step()?;
        target_classifications::record();
        if !self
            .index
            .source
            .covers_with_budget(node.start_byte()..node.end_byte(), budget)?
        {
            if node.is_named() && !T::is_comment(node) {
                self.index.canonical.nodes[id.0].projection = Projection::Pending;
            }
            return Ok(());
        }
        let wrapper_child = matches!(
            self.index.profile,
            Profile::Jsdoc | Profile::BcaTypescriptSource
        ) && ancestors.parent(node).is_some_and(|parent| {
            matches!(parent.kind(), "export_statement" | "ambient_declaration")
        });
        let typescript_child = self.index.profile == Profile::BcaTypescriptSource
            && match node.kind() {
                "function_expression" | "generator_function" | "class" => {
                    ancestors
                        .parent(node)
                        .is_some_and(|parent| parent.kind() == "export_statement")
                        && self.index.canonical.nodes[id.0].field == Some("value")
                        && ts_async_export_value(node, self.index.source.bytes(), budget)?
                }
                "internal_module" => {
                    ancestors.parent(node).is_some_and(|parent| {
                        matches!(
                            parent.kind(),
                            "export_statement" | "ambient_declaration" | "expression_statement"
                        )
                    }) && match (node.child(0), node.child_by_field_name("name")) {
                        (Some(keyword), Some(name)) => ts_line_continues(
                            self.index.source.bytes(),
                            keyword.end_byte(),
                            name.start_byte(),
                            budget,
                        )?,
                        _ => false,
                    }
                }
                "assignment_expression" => {
                    let parent = ancestors.parent(node);
                    let statement = parent
                        .is_some_and(|parent| parent.kind() == "expression_statement")
                        || (parent.is_some_and(|parent| parent.kind() == "await_expression")
                            && ancestors
                                .iter(node)
                                .nth(1)
                                .is_some_and(|outer| outer.0.kind() == "expression_statement"));
                    statement && ts_using_assignment(node, self.index.source.bytes(), budget)?
                }
                "await_expression" => {
                    super::budget::in_phase(budget, super::budget::WorkPhase::TsAwait, || {
                        ts_await_using(node, self.index.source.bytes(), ancestors, budget)
                    })?
                }
                _ => false,
            };
        if self.index.profile == Profile::Irules {
            return Ok(());
        }
        let qualifies = if typescript_child {
            true
        } else if wrapper_child {
            wrapped_target::<T>(node, self.index.source.bytes(), ancestors, budget)?
        } else {
            NativeRules::<T>::target(node, self.index.source.bytes(), ancestors, budget)?
        };
        if qualifies || super::forms::slot_candidate(self.index.profile, node.kind()) {
            if is_wrapper(self.index.profile, node.kind())
                || needs_slot(self.index.profile, node.kind())
                || super::forms::owner_pending(self.index.profile, node, ancestors)
                || (self.index.profile == Profile::Doxygen && node.kind() == "expression_statement")
                || node.has_error()
                || conditional_kind(node.kind())
                || node.is_missing()
                || (self.index.profile == Profile::Shdoc && (self.shdoc.waits() || in_substitution))
            {
                self.index.canonical.nodes[id.0].projection = Projection::Pending;
            } else {
                self.add_owner(id, Owner::Node(self.index.canonical.nodes[id.0].evidence));
            }
        }
        Ok(())
    }

    // Only Doxygen's name index reads `signature_complex`.
    fn propagate_complex_signature(&mut self, id: NodeId) {
        let record = &self.index.canonical.nodes[id.0];
        let complex = record.signature_complex
            || matches!(
                record.evidence.node().kind(),
                "lambda_expression"
                    | "optional_parameter_declaration"
                    | "function_definition"
                    | "declaration"
            );
        if let Some(parent) = record.parent {
            self.index.canonical.nodes[parent.0].signature_complex |= complex;
        }
    }

    fn inherit_context(&mut self, id: NodeId, node: &Node<'s>) {
        if let Some(parent) = self.index.canonical.nodes[id.0].parent {
            let outer = &self.index.canonical.nodes[parent.0];
            // Only Doxygen's name index reads `name_scope`. A `\fn` reference
            // picks its scope from a shorter list (`named_document`).
            if self.index.profile == Profile::Doxygen {
                let scope = if matches!(
                    outer.evidence.node().kind(),
                    "namespace_definition"
                        | "class_specifier"
                        | "struct_specifier"
                        | "union_specifier"
                        | "function_definition"
                        | "lambda_expression"
                        | "compound_statement"
                ) {
                    parent
                } else {
                    outer.name_scope
                };
                self.index.canonical.nodes[id.0].name_scope = scope;
            }
            let qualification = self.index.canonical.nodes[parent.0].qualification;
            self.index.canonical.nodes[id.0].qualification = qualification;
        }
        let record = &mut self.index.canonical.nodes[id.0];
        if node.is_error() || node.is_missing() {
            record
                .qualification
                .insert(UnresolvedReason::GrammarBoundary);
        }
        if conditional_kind(node.kind()) {
            record.qualification.insert(UnresolvedReason::Conditional);
        }
    }

    // A comment row behind the place where the shdoc scan stopped is not
    // read: it is no document and no candidate. If the rules would select its
    // run, the run is withheld: one assessment on its first row says so.
    fn shdoc_withhold<T: Checker + crate::traits::LanguageInfo>(
        &mut self,
        id: NodeId,
        node: &Node<'s>,
        ancestors: Ancestors<'s, '_>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let mut first = None;
        positional::source_comment_with_budget::<NativeRules<T>, CollectionBudget>(
            node,
            ancestors,
            &mut positional::SourceRequest {
                context: &self.index.source,
                retain_unbound: false,
                retain_directives: true,
                sink: &mut |run| first = run.members.first().map(|member| member.node),
            },
            budget,
        )?;
        if let Some(first) = first {
            let parent = self.index.canonical.nodes[id.0].parent.unwrap_or(NodeId(0));
            let scope = self.index.canonical.nodes[parent.0].owner_context;
            self.pend(
                scope,
                AssessmentAxis::Selection,
                "Rows without a confirmed reading may be literal text",
                first,
            );
        }
        Ok(())
    }

    fn recognize<T: Checker + crate::traits::LanguageInfo>(
        &mut self,
        id: NodeId,
        node: &Node<'s>,
        ancestors: Ancestors<'s, '_>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        budget.step()?;
        if self.index.profile == Profile::Pod {
            return self.pod_node(id, node, budget);
        }
        if !T::is_comment(node) {
            if self.index.profile == Profile::Python {
                self.python_string(node, ancestors, budget)?;
            }
            return Ok(());
        }
        if self.shdoc.unread() {
            return Ok(());
        }
        if self.shdoc.withheld() {
            return self.shdoc_withhold::<T>(id, node, ancestors, budget);
        }
        let pending = match super::forms::assess(
            self.index.profile,
            node,
            ancestors,
            &self.index.source,
            budget,
        )? {
            super::forms::CommentAssessment::Pending(reason) => {
                Some((AssessmentAxis::Selection, reason))
            }
            super::forms::CommentAssessment::PendingOwner(reason) => {
                Some((AssessmentAxis::Owner, reason))
            }
            _ => None,
        };
        if let Some((axis, reason)) = pending {
            let parent = self.index.canonical.nodes[id.0].parent.unwrap_or(NodeId(0));
            let scope = self.index.canonical.nodes[parent.0].owner_context;
            let evidence = self.index.canonical.nodes[id.0].evidence;
            self.pend(scope, axis, reason, evidence);
        }
        if self.index.profile == Profile::Irules {
            return Ok(());
        }
        let mut marker_runs = Vec::new();
        markers::source_comment_with_budget::<NativeRules<T>, _>(
            node,
            ancestors,
            &mut markers::SourceRequest {
                context: &self.index.source,
                retain_unbound: self.index.options.retain_unbound,
                sink: &mut |run| marker_runs.push(run),
            },
            budget,
        )?;
        for run in marker_runs {
            self.marker_run(run, budget)?;
        }
        let mut positional_runs = Vec::new();
        positional::source_comment_with_budget::<NativeRules<T>, _>(
            node,
            ancestors,
            &mut positional::SourceRequest {
                context: &self.index.source,
                retain_unbound: self.index.options.retain_unbound,
                retain_directives: self.index.options.retain_directives,
                sink: &mut |run| positional_runs.push(run),
            },
            budget,
        )?;
        let retain = self.index.options.retain_unbound;
        for run in positional_runs {
            if let Some(run) = self.shdoc.confirm(run, retain, budget)? {
                self.positional_run(run, budget)?;
            }
        }
        Ok(())
    }

    fn evidence_id(
        &self,
        node: Option<NodeEvidence<'s>>,
    ) -> Result<Option<NodeId>, CollectionError> {
        node.map(|node| self.index.canonical.lookup(node.node()).map_err(Into::into))
            .transpose()
    }

    fn fragment(
        &mut self,
        source: SourcePieces<'s>,
        node: NodeEvidence<'s>,
        form: FragmentForm,
    ) -> FragmentId {
        let id = FragmentId(self.index.facts.fragments.len());
        self.index.facts.fragments.push(Fragment {
            source,
            node: Some(node),
            form,
        });
        id
    }

    #[allow(clippy::too_many_lines)] // A marker run's target and binding rules.
    fn marker_run(
        &mut self,
        run: markers::MarkerRun<'s>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let target = self.evidence_id(run.target)?;
        let scope = self.evidence_id(run.containing)?.unwrap_or(NodeId(0));
        let code_before = self.evidence_id(run.code_before)?;
        let mut structural_drafts: HashMap<NodeId, usize> = HashMap::new();
        let run_gap = run.prefix_gap || run.suffix_gap;
        let mut forward = Draft {
            binding: run.target,
            unresolved: run.target_uncertainty,
            gap: run_gap,
            ..Draft::new(Vec::new(), target, scope, DocumentRole::Primary)
        };
        for member in run.members {
            budget.step()?;
            if member.selection != markers::MarkerSelection::Selected {
                let fragment = self.fragment(member.source, member.node, FragmentForm::Comment);
                self.index.evidence.push(CandidateEvidence {
                    fragment,
                    disposition: if member.selection == markers::MarkerSelection::Superseded {
                        CandidateDisposition::Superseded
                    } else {
                        CandidateDisposition::Unattached
                    },
                });
                continue;
            }
            let id = self.fragment(member.source, member.node, FragmentForm::Comment);
            if matches!(member.placement, markers::MarkerPlacement::Forward) {
                forward.fragments.push(id);
                forward.unresolved = forward.unresolved.or(member.uncertainty);
            } else {
                let local_node =
                    if let markers::MarkerPlacement::Gathered(gatherer) = member.placement {
                        gatherer
                    } else {
                        member.node
                    };
                let gatherer = if matches!(
                    member.placement,
                    markers::MarkerPlacement::Gatherer | markers::MarkerPlacement::Gathered(_)
                ) {
                    Some(self.index.canonical.lookup(local_node.node())?)
                } else {
                    None
                };
                if let Some(&index) = gatherer.as_ref().and_then(|id| structural_drafts.get(id)) {
                    let draft = &mut self.drafts[index];
                    draft.fragments.push(id);
                    draft.unresolved = draft.unresolved.or(member.uncertainty);
                    draft.gap |= run_gap;
                    continue;
                }
                let mut draft = Draft {
                    unresolved: member.uncertainty,
                    gap: run_gap,
                    ..Draft::new(vec![id], None, scope, DocumentRole::Primary)
                };
                self.local_target(&mut draft, local_node, budget)?;
                if self.index.profile == Profile::BcaPhpSource
                    && draft.role == DocumentRole::FilePackage
                    && let Some(target) = target
                {
                    let kind = self.index.canonical.node(target).kind();
                    if matches!(kind, "enum_declaration" | "expression_statement") {
                        draft.target = Some(target);
                        draft.binding = run.target;
                        draft.role = DocumentRole::Primary;
                        draft.pending = kind == "expression_statement";
                    }
                }
                if self.index.profile == Profile::Doxygen {
                    let raw = &self.index.source.bytes()[member.node.node().byte_range()];
                    if crate::lang_helpers::doxygen::doxygen_member_after(raw) {
                        let mut trailing = code_before;
                        if let Some(comma) = code_before
                            && self.index.canonical.node(comma).kind() == ","
                            && self.index.canonical.nodes[comma.0]
                                .parent
                                .is_some_and(|parent| {
                                    self.index.canonical.node(parent).kind() == "enumerator_list"
                                })
                        {
                            match enum_comma_predecessor(
                                &self.index.canonical,
                                &self.index.source,
                                comma,
                                budget,
                            )? {
                                CommaPredecessor::Gap => {
                                    draft.gap = true;
                                    draft.unresolved = Some(UnresolvedReason::ExcludedGap);
                                    trailing = None;
                                }
                                CommaPredecessor::Enumerator(sibling) => trailing = Some(sibling),
                                CommaPredecessor::Unreadable => {}
                            }
                        }
                        draft.target = trailing;
                        draft.binding =
                            trailing.map(|id| self.index.canonical.nodes[id.0].evidence);
                        draft.pending = trailing.is_none();
                    }
                }
                if let Some(gatherer) = gatherer {
                    structural_drafts.insert(gatherer, self.drafts.len());
                }
                self.drafts.push(draft);
            }
        }
        if !forward.fragments.is_empty() {
            self.drafts.push(forward);
        }
        Ok(())
    }

    fn positional_run(
        &mut self,
        run: positional::SourceRun<'s>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let target = self.evidence_id(run.target)?;
        let scope = self.evidence_id(run.containing)?.unwrap_or(NodeId(0));
        let mut draft = Draft {
            binding: run.target,
            unresolved: run.uncertainty,
            gap: run.prefix_gap || run.suffix_gap,
            ..Draft::new(Vec::new(), target, scope, DocumentRole::Primary)
        };
        let mut structural_tag = false;
        for member in run.members {
            budget.step()?;
            structural_tag |= ldoc_standalone_member(
                self.index.profile,
                self.index.source.bytes(),
                &member,
                budget,
            )?;
            let fragment = self.fragment(member.source, member.node, FragmentForm::Comment);
            if member.selected {
                draft.fragments.push(fragment);
            } else {
                self.index.evidence.push(CandidateEvidence {
                    fragment,
                    disposition: if member.directive {
                        CandidateDisposition::Directive
                    } else {
                        CandidateDisposition::Unattached
                    },
                });
            }
        }
        if !draft.fragments.is_empty() {
            set_positional_target(
                &mut draft,
                self.index.profile,
                run.selection,
                structural_tag,
            );
            self.drafts.push(draft);
        }
        Ok(())
    }

    fn local_target(
        &self,
        draft: &mut Draft<'s>,
        node: NodeEvidence<'s>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        budget.step()?;
        if draft.unresolved == Some(UnresolvedReason::Expansion) {
            return Ok(());
        }
        if self.index.profile == Profile::Doxygen {
            let raw = &self.index.source.bytes()[node.node().byte_range()];
            if let Some((command, _)) =
                crate::lang_helpers::doxygen::structural_command_with_budget(raw, budget)?
            {
                if command == b"file" {
                    draft.target = Some(NodeId(0));
                    draft.role = DocumentRole::FilePackage;
                } else {
                    draft.target = None;
                    draft.pending = true;
                }
                return Ok(());
            }
        }
        match self.index.profile {
            Profile::Rust => {
                if draft.scope.0 == 0 {
                    draft.target = Some(NodeId(0));
                    draft.role = DocumentRole::FilePackage;
                } else if let Some(parent) = self.index.canonical.nodes[draft.scope.0].parent {
                    let evidence = self.index.canonical.nodes[parent.0].evidence;
                    if matches!(evidence.node().kind(), "mod_item" | "function_item") {
                        draft.target = Some(parent);
                        if evidence.node().kind() == "mod_item" {
                            draft.role = DocumentRole::FilePackage;
                        }
                    } else {
                        draft.pending = true;
                    }
                } else {
                    draft.pending = true;
                }
            }
            Profile::BcaPhpSource if draft.scope.0 == 0 => {
                draft.target = Some(NodeId(0));
                draft.role = DocumentRole::FilePackage;
            }
            Profile::Jsdoc | Profile::BcaTypescriptSource => {
                let raw = &self.index.source.bytes()[node.node().byte_range()];
                let file = if self.index.profile == Profile::BcaTypescriptSource {
                    crate::lang_helpers::doc_text::tsdoc_module_with_budget(raw, budget)?
                } else {
                    crate::lang_helpers::doc_text::jsdoc_file_with_budget(raw, budget)?
                };
                if file {
                    draft.target = Some(NodeId(0));
                    draft.role = DocumentRole::FilePackage;
                } else {
                    draft.pending = true;
                }
            }
            _ => draft.pending = true,
        }
        Ok(())
    }

    fn rust_attribute(
        &mut self,
        id: NodeId,
        node: &Node<'s>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let carrier = self.rust_carrier(id, budget)?;
        if matches!(carrier, rust::Carrier::Other) {
            return Ok(());
        }
        let mut target = if node.kind() == "attribute_item" {
            self.index.canonical.nodes[id.0].following
        } else {
            let parent = self.index.canonical.nodes[id.0].parent.unwrap_or(NodeId(0));
            if parent.0 == 0 {
                Some(parent)
            } else {
                self.index.canonical.nodes[parent.0]
                    .parent
                    .filter(|&outer| {
                        matches!(
                            self.index.canonical.node(outer).kind(),
                            "mod_item" | "function_item"
                        )
                    })
            }
        };
        if node.kind() == "attribute_item" && self.index.canonical.nodes[id.0].following_gap {
            target = None;
        }
        let unassessed = matches!(
            carrier,
            rust::Carrier::Unknown | rust::Carrier::Doc(rust::Value::Pending)
        );
        let pending_scope = target
            .or(self.index.canonical.nodes[id.0].parent)
            .unwrap_or(NodeId(0));
        let evidence = self.index.canonical.nodes[id.0].evidence;
        if unassessed {
            let reason = if matches!(carrier, rust::Carrier::Unknown) {
                "Excluded or recovered Rust attribute path may carry documentation"
            } else {
                "Structured Rust doc/cfg_attr carrier awaits interpretation"
            };
            self.pend(pending_scope, AssessmentAxis::Occurrence, reason, evidence);
        }
        self.pend(
            pending_scope,
            AssessmentAxis::Publication,
            "Rust documentation/publication metadata awaits interpretation",
            evidence,
        );
        let rust::Carrier::Doc(value) = carrier else {
            return Ok(());
        };
        let source = self
            .index
            .source
            .pieces_with_budget(node.start_byte()..node.end_byte(), budget)?;
        let fragment = self.fragment(
            source,
            self.index.canonical.nodes[id.0].evidence,
            FragmentForm::Attribute,
        );
        self.pending_attributes.push((id, fragment, target));
        self.rust_values.insert(fragment, value);
        Ok(())
    }

    fn finish(&mut self, budget: &CollectionBudget) -> Result<(), CollectionError> {
        if self.index.profile == Profile::Irules {
            self.irules_unbound(budget)?;
        }
        self.pod_end(budget)?;
        self.hidden_end(budget)?;
        self.coalesce_rust(budget)?;
        self.combine_pending(budget)?;
        for draft in std::mem::take(&mut self.drafts) {
            budget.step()?;
            self.document(draft, budget)?;
        }
        self.pending_scopes(budget)?;
        self.order_results(budget)
    }

    fn pending_scopes(&mut self, budget: &CollectionBudget) -> Result<(), CollectionError> {
        for id in 0..self.index.canonical.nodes.len() {
            budget.step()?;
            if matches!(
                self.index.canonical.nodes[id].projection,
                Projection::Pending
            ) {
                self.pend(
                    NodeId(id),
                    AssessmentAxis::Owner,
                    "Recognized declaration requires a semantic projection",
                    self.index.canonical.nodes[id].evidence,
                );
            }
            if let Some(parent) = self.index.canonical.nodes[id].parent {
                let parent_node = &self.index.canonical.nodes[parent.0];
                let inherited = if parent_node.pending.is_empty() {
                    parent_node.pending_parent
                } else {
                    Some(parent)
                };
                self.index.canonical.nodes[id].pending_parent = inherited;
            }
        }
        Ok(())
    }

    fn order_results(&mut self, budget: &CollectionBudget) -> Result<(), CollectionError> {
        let mut keys = Vec::new();
        for document in self.index.facts.documents() {
            budget.step()?;
            // Every document holds a fragment of at least one piece.
            let key = self.index.facts.document_order(document);
            keys.push(key.map_err(|_| SourceError::Excluded)?);
        }
        for key in super::ordering::ordered(keys, budget)? {
            budget.step()?;
            self.index
                .documents_ordered
                .push(DocumentId(key.creation()));
        }
        let mut ranks = Vec::new();
        for _ in 0..self.index.facts.documents.len() {
            budget.step()?;
            ranks.push(0);
        }
        for (rank, &id) in self.index.documents_ordered.iter().enumerate() {
            budget.step()?;
            ranks[id.0] = rank;
        }
        let mut associations = Vec::new();
        for (ordinal, association) in self.index.facts.associations.iter().enumerate() {
            budget.step()?;
            let (anchor, slot) = association.owners.first().map_or((0, 0), |id| {
                let node = &self.index.canonical.nodes[self.index.owner_nodes[id.0].0];
                match &self.index.facts.owners[id.0] {
                    Owner::Slot(slot) => (slot.source.pieces()[0].range().start, slot.ordinal),
                    _ => (node.evidence.node().start_byte(), node.ordinal),
                }
            });
            associations.push((ranks[association.document.0], anchor, slot, ordinal));
        }
        for (_, _, _, ordinal) in super::ordering::ordered(associations, budget)? {
            budget.step()?;
            self.index.associations_ordered.push(AssociationId(ordinal));
        }
        for &id in &self.index.associations_ordered {
            budget.step()?;
            for &owner in &self.index.facts.associations[id.0].owners {
                budget.step()?;
                self.index.associations_by_owner[owner.0].push(id);
            }
        }
        self.order_qualifications(&ranks, budget)?;
        Ok(())
    }
}

/// The content of a rendered text: the text, or the reason it has none. A
/// source error, such as a cancellation, ends the collection.
fn text_content(result: Result<Content<'_>, TextError>) -> Result<Content<'_>, SourceError> {
    match result {
        Ok(content) => Ok(content),
        Err(TextError::Source(error)) => Err(error),
        Err(TextError::Unavailable(reason)) => Ok(Content::Unavailable(reason)),
    }
}

fn ldoc_standalone_member(
    profile: Profile,
    source: &[u8],
    member: &positional::RunMember<'_>,
    budget: &CollectionBudget,
) -> Result<bool, CollectionError> {
    if profile != Profile::Ldoc || !member.selected {
        return Ok(false);
    }
    crate::checker::lua::standalone_tag_with_budget(
        &source[member.node.node().byte_range()],
        budget,
    )
    .map_err(Into::into)
}

fn set_positional_target(
    draft: &mut Draft<'_>,
    profile: Profile,
    selection: positional::RunSelection,
    structural_tag: bool,
) {
    match selection {
        positional::RunSelection::Opener(positional::OpenerReason::FirstFile) => {
            draft.target = Some(NodeId(0));
            draft.role = DocumentRole::FilePackage;
            draft.binding = None;
        }
        positional::RunSelection::Opener(positional::OpenerReason::Tagged)
            if profile == Profile::Ldoc && draft.target.is_some() && !structural_tag => {}
        positional::RunSelection::Opener(
            positional::OpenerReason::Explicit | positional::OpenerReason::Tagged,
        ) => {
            draft.target = None;
            draft.pending = true;
            draft.binding = None;
        }
        _ => {}
    }
}

fn ts_line_continues<B: WorkBudget>(
    code: &[u8],
    start: usize,
    end: usize,
    budget: &B,
) -> Result<bool, B::Error> {
    let Some(gap) = code.get(start..end) else {
        return Ok(false);
    };
    for (at, &byte) in gap.iter().enumerate() {
        budget.bytes(1)?;
        if matches!(byte, b'\r' | b'\n')
            || (byte == 0xe2
                && matches!(gap.get(at..at + 3), Some(b"\xe2\x80\xa8" | b"\xe2\x80\xa9")))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn ts_using_assignment<B: WorkBudget>(
    assignment: &Node<'_>,
    code: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    let (Some(using), Some(left)) = (assignment.child(0), assignment.child_by_field_name("left"))
    else {
        return Ok(false);
    };
    if using.kind() != "using" || left.kind() != "identifier" {
        return Ok(false);
    }
    ts_line_continues(code, using.end_byte(), left.start_byte(), budget)
}

fn ts_async_export_value<B: WorkBudget>(
    value: &Node<'_>,
    code: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    let Some(async_token) = value.child(0).filter(|child| child.kind() == "async") else {
        return Ok(true);
    };
    let function = super::budget::child(value, |child| child.kind() == "function", budget)?;
    let Some(function) = function else {
        return Ok(false);
    };
    ts_line_continues(code, async_token.end_byte(), function.start_byte(), budget)
}

fn ts_await_using<'s, B: WorkBudget>(
    node: &Node<'s>,
    code: &[u8],
    ancestors: Ancestors<'s, '_>,
    budget: &B,
) -> Result<bool, B::Error> {
    if ancestors
        .parent(node)
        .is_none_or(|parent| parent.kind() != "expression_statement")
    {
        return Ok(false);
    }
    let await_token = super::budget::child(node, |child| child.kind() == "await", budget)?;
    let Some(await_token) = await_token else {
        return Ok(false);
    };
    let child = super::budget::child(
        node,
        |child| child.is_named() && !matches!(child.kind(), "comment" | "html_comment"),
        budget,
    )?;
    match child {
        Some(assignment) if assignment.kind() == "assignment_expression" => {
            if !ts_line_continues(
                code,
                await_token.end_byte(),
                assignment.start_byte(),
                budget,
            )? {
                return Ok(false);
            }
            ts_using_assignment(&assignment, code, budget)
        }
        _ => Ok(false),
    }
}

/// What precedes the comma before a trailing (`///<`) enumerator comment.
enum CommaPredecessor {
    /// Excluded bytes separate the comma from the code before it.
    Gap,
    /// The enumerator the comment documents.
    Enumerator(NodeId),
    /// No error-free enumerator precedes the comma.
    Unreadable,
}

// Steps back through the comma's canonical child batch: tree-sitter's
// `prev_sibling` re-derives the parent from the root on every call, which is
// quadratic over a documented enumerator list.
fn enum_comma_predecessor<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    source: &SourceContext<'_>,
    comma: NodeId,
    budget: &B,
) -> Result<CommaPredecessor, B::Error> {
    let record = &canonical.nodes[comma.0];
    let parent = record
        .parent
        .expect("invariant: the caller matched the comma's enumerator_list parent");
    let before = &canonical.children_of(parent)[..record.ordinal];
    let comma_start = canonical.node(comma).start_byte();
    for (at, &sibling) in before.iter().enumerate().rev() {
        budget.step()?;
        let node = canonical.node(sibling);
        if !source.covers_with_budget(node.end_byte()..comma_start, budget)? {
            return Ok(CommaPredecessor::Gap);
        }
        if node.kind() == "comment" {
            continue;
        }
        if node.kind() != "enumerator" || node.has_error() {
            return Ok(CommaPredecessor::Unreadable);
        }
        for &previous in before[..at].iter().rev() {
            budget.step()?;
            let previous = canonical.node(previous);
            if previous.kind() != "comment" {
                if previous.is_error() {
                    return Ok(CommaPredecessor::Unreadable);
                }
                break;
            }
        }
        return Ok(CommaPredecessor::Enumerator(sibling));
    }
    Ok(CommaPredecessor::Unreadable)
}

fn is_wrapper(profile: Profile, kind: &str) -> bool {
    match profile {
        Profile::Doxygen => matches!(kind, "template_declaration" | "linkage_specification"),
        Profile::Jsdoc => matches!(kind, "export_statement" | "ambient_declaration"),
        Profile::BcaTypescriptSource => matches!(
            kind,
            "export_statement"
                | "ambient_declaration"
                | "expression_statement"
                | "await_expression"
        ),
        Profile::Yard => matches!(
            kind,
            "if_modifier" | "unless_modifier" | "body_statement" | "block_body" | "then"
        ),
        Profile::Ldoc => kind == "block",
        _ => false,
    }
}

pub(super) fn conditional_kind(kind: &str) -> bool {
    matches!(
        kind,
        "preproc_if" | "preproc_ifdef" | "preproc_else" | "preproc_elif" | "preproc_elifdef"
    )
}

fn needs_slot(profile: Profile, kind: &str) -> bool {
    match profile {
        Profile::Doxygen => matches!(kind, "declaration" | "field_declaration"),
        Profile::GoDoc => matches!(kind, "field_declaration" | "method_elem" | "type_elem"),
        Profile::Jsdoc | Profile::BcaTypescriptSource => matches!(
            kind,
            "lexical_declaration"
                | "variable_declaration"
                | "using_declaration"
                | "expression_statement"
                | "required_parameter"
                | "optional_parameter"
        ),
        _ => false,
    }
}

fn fields_needed(profile: Profile, kind: &str) -> bool {
    (profile == Profile::Rust && kind == "attribute")
        || (profile == Profile::Doxygen
            && (matches!(
                kind,
                "declaration" | "field_declaration" | "function_definition"
            ) || kind.ends_with("declarator")))
        || (matches!(profile, Profile::Jsdoc | Profile::BcaTypescriptSource)
            && kind == "export_statement")
        || (profile == Profile::Yard && matches!(kind, "if_modifier" | "unless_modifier"))
}

fn transparent_doc_context(profile: Profile, kind: &str) -> bool {
    if profile == Profile::Kdoc && matches!(kind, "primary_constructor" | "getter" | "setter") {
        return true;
    }
    matches!(
        kind,
        "parameters"
            | "formal_parameters"
            | "function_value_parameters"
            | "class_parameters"
            | "class_parameter"
            | "parameter"
            | "required_parameter"
            | "optional_parameter"
            | "simple_parameter"
            | "property_promotion_parameter"
            | "modifiers"
    )
}

crate::observation::counter!(field_requests, cfg(any(test, feature = "test-support")));

#[cfg(test)]
mod assessment_tests;
#[cfg(test)]
mod c_family_tests;
#[cfg(test)]
mod cancellation_tests;
#[cfg(test)]
mod cost_tests;
#[cfg(test)]
mod csharp_tests;
#[cfg(test)]
mod elixir_tests;
#[cfg(test)]
mod form_tests;
#[cfg(test)]
mod go_tests;
#[cfg(test)]
mod groovy_tests;
#[cfg(test)]
mod irules_tests;
#[cfg(test)]
mod java_tests;
#[cfg(test)]
mod js_tests;
#[cfg(test)]
mod kotlin_tests;
#[cfg(test)]
mod lua_tests;
#[cfg(test)]
mod named_tests;
#[cfg(test)]
mod perl_tests;
#[cfg(test)]
mod php_tests;
#[cfg(test)]
mod projection_tests;
#[cfg(test)]
mod python_tests;
#[cfg(test)]
mod remediation_tests;
#[cfg(test)]
mod ruby_tests;
#[cfg(test)]
mod rust_tests;
#[cfg(test)]
mod shdoc_tests;
#[cfg(test)]
mod tcl_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod ts_tests;
