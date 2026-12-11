//! Draft composition and once-per-document text materialization.

use super::*;
use crate::documentation::names::NameResolver;
use crate::documentation::text::TextError;

impl<'s> Builder<'s> {
    pub(super) fn coalesce_rust(
        &mut self,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        if self.index.profile != Profile::Rust {
            return Ok(());
        }
        let mut groups = HashMap::<NodeId, usize>::new();
        for mut draft in std::mem::take(&mut self.drafts) {
            budget.step()?;
            if let Some(target) = draft.target
                && matches!(draft.unresolved, None | Some(UnresolvedReason::ExcludedGap))
            {
                draft.role = self.rust_role(target);
                draft.scope = self.index.canonical.parent_or_root(target);
                if let Some(&index) = groups.get(&target) {
                    let composed = &mut self.drafts[index];
                    for fragment in draft.fragments {
                        budget.step()?;
                        composed.fragments.push(fragment);
                    }
                    composed.pending |= draft.pending;
                    composed.gap |= draft.gap;
                    composed.unresolved = composed.unresolved.or(draft.unresolved);
                    composed.binding = composed.binding.or(draft.binding);
                    continue;
                }
                groups.insert(target, self.drafts.len());
            }
            self.drafts.push(draft);
        }
        Ok(())
    }

    fn rust_role(&self, target: NodeId) -> DocumentRole {
        if target.0 == 0 || self.index.canonical.node(target).kind() == "mod_item" {
            DocumentRole::FilePackage
        } else {
            DocumentRole::Primary
        }
    }
    pub(super) fn combine_pending(
        &mut self,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let mut by_target = HashMap::new();
        for (index, draft) in self.drafts.iter().enumerate() {
            budget.step()?;
            if let Some(target) = draft.target
                && matches!(draft.unresolved, None | Some(UnresolvedReason::ExcludedGap))
                && matches!(
                    draft.role,
                    DocumentRole::Primary | DocumentRole::FilePackage
                )
            {
                by_target.insert(target, index);
            }
        }
        for (node, fragment, target) in std::mem::take(&mut self.pending_attributes) {
            budget.step()?;
            let pending = matches!(self.rust_values.get(&fragment), Some(rust::Value::Pending));
            let binding = target
                .filter(|_| self.index.canonical.node(node).kind() == "attribute_item")
                .map(|id| self.index.canonical.nodes[id.0].evidence);
            if let Some(&index) = target.as_ref().and_then(|target| by_target.get(target)) {
                let draft = &mut self.drafts[index];
                draft.fragments.push(fragment);
                draft.pending |= pending;
                draft.binding = draft.binding.or(binding);
            } else {
                let scope = self.index.canonical.parent_or_root(target.unwrap_or(node));
                if let Some(target) = target {
                    by_target.insert(target, self.drafts.len());
                }
                let role = target.map_or(DocumentRole::Primary, |id| self.rust_role(id));
                self.drafts.push(Draft {
                    binding,
                    pending: pending || target.is_none(),
                    ..Draft::new(vec![fragment], target, scope, role)
                });
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // One pass over one draft: content, composition, owners, assessments, association.
    pub(super) fn document(
        &mut self,
        mut draft: Draft<'s>,
        resolver: &mut NameResolver,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let literal = self.literal_draft(&draft);
        let (content, attribute) = if literal {
            (self.python_content(&draft, budget)?, false)
        } else {
            self.render_draft(&mut draft, budget)?
        };
        let prelex = self.index.profile == Profile::Javadoc
            && matches!(
                content,
                Content::Unavailable(UnavailableReason::UnsupportedDecoding)
            );
        let spelling = if prelex {
            draft.unresolved = Some(UnresolvedReason::GrammarBoundary);
            self.render_spelling(&draft, budget)?
        } else {
            None
        };
        let composition = if attribute {
            Composition::AttributeSequence
        } else if draft.fragments.len() == 1 {
            Composition::Single
        } else if literal {
            Composition::LiteralConcatenation
        } else {
            Composition::CommentRun
        };
        let unassessed_content = matches!(content, Content::PendingAdapter);
        let document = self.push_document(
            Document {
                fragments: std::mem::take(&mut draft.fragments),
                composition,
                role: draft.role,
                content,
            },
            spelling,
        );
        self.pod_pending_text(document);
        let mut owners = Vec::new();
        let mut stored = AssociationOwners::default();
        let mut pending = draft.pending;
        let mut named_resolution = None;
        if self.index.profile == Profile::Doxygen
            && draft.target.is_none()
            && !draft.gap
            && let Some(result) = self.named_document(document, draft.scope, resolver, budget)?
        {
            for candidate in result.owners {
                budget.step()?;
                self.candidate_qualifications(document, candidate, budget)?;
                owners.push(candidate.owner);
            }
            stored =
                AssociationOwners::new(&self.index.facts.owner_lists, result.first, result.second);
            named_resolution = result
                .reason
                .map(Resolution::Unresolved)
                .or_else(|| (!result.pending).then_some(Resolution::Resolved));
            pending = result.pending;
        }
        if let Some(target) = draft.target {
            match &self.index.canonical.nodes[target.0].projection {
                Projection::Ready(set) => {
                    draft.unresolved = draft.unresolved.or(self.index.canonical.nodes[target.0]
                        .qualification
                        .headline());
                    for &id in self.index.facts.owner_lists.owners(set) {
                        budget.step()?;
                        owners.push(id);
                    }
                    stored =
                        AssociationOwners::new(&self.index.facts.owner_lists, Some(*set), None);
                }
                Projection::Pending | Projection::Unsupported => pending = true,
            }
        }
        if named_resolution == Some(Resolution::Unresolved(UnresolvedReason::Ambiguous)) {
            draft.unresolved = None;
        }
        if pending {
            self.pending_document(
                &draft,
                document,
                &owners,
                attribute && unassessed_content,
                budget,
            )?;
            self.pending_conditional_selection(draft.target, document);
        }
        if literal && unassessed_content {
            self.python_pending_text(document, &owners, draft.target, budget)?;
        }
        if (!owners.is_empty() && (!pending || draft.target.is_some()))
            || draft.unresolved.is_some()
            || named_resolution.is_some()
        {
            debug_assert_eq!(stored.count(), owners.len());
            self.index.facts.associations.push(Association {
                document,
                owners: stored,
                resolution: draft
                    .unresolved
                    .map(Resolution::Unresolved)
                    .or(named_resolution)
                    .unwrap_or(Resolution::Resolved),
                convention: Convention(self.index.profile),
                binding: draft.binding,
                lexical_scope: self.index.canonical.nodes[draft.scope.0].evidence,
                publication: self.publication(draft.target, budget)?,
            });
        }
        Ok(())
    }

    fn publication(
        &self,
        target: Option<NodeId>,
        budget: &CollectionBudget,
    ) -> Result<Publication, SourceError> {
        if self.index.profile == Profile::Javadoc
            && target.is_some_and(|target| {
                self.index.canonical.node(target).kind() == "package_declaration"
            })
        {
            java_package_publication(self.index.context.logical_filename.as_deref(), budget)
        } else {
            Ok(Publication::Unknown)
        }
    }

    fn pending_document(
        &mut self,
        draft: &Draft<'s>,
        document: DocumentId,
        owners: &[OwnerId],
        pending_attribute_composition: bool,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let assessment = self.assess(Assessment {
            axis: if pending_attribute_composition {
                AssessmentAxis::Composition
            } else {
                AssessmentAxis::Owner
            },
            reason: if pending_attribute_composition {
                "Rust doc/cfg_attr carrier awaits adapter composition"
            } else if self.index.profile == Profile::Doxygen && draft.target.is_none() {
                "Exact named matching awaits supported signature grammar"
            } else {
                "Selected local or wrapper form awaits owner projection"
            },
            node: draft.binding,
            document: Some(document),
        });
        let scope = draft
            .target
            .unwrap_or(self.index.canonical.nodes[draft.scope.0].owner_context);
        self.attach(assessment, owners, scope, budget)
    }

    /// Attaches an assessment to each owner, or to `fallback`'s pending work
    /// when there is none.
    pub(super) fn attach(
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

    fn pending_conditional_selection(&mut self, target: Option<NodeId>, document: DocumentId) {
        if self.index.profile == Profile::CsharpXml
            && let Some(target) = target
            && conditional_kind(self.index.canonical.node(target).kind())
        {
            let assessment = self.assess(Assessment {
                axis: AssessmentAxis::Selection,
                reason: "Conditional XML documentation selection awaits branch interpretation",
                node: Some(self.index.canonical.nodes[target.0].evidence),
                document: Some(document),
            });
            self.index.canonical.nodes[target.0]
                .pending
                .push(assessment);
        }
    }

    fn named_document(
        &mut self,
        document: DocumentId,
        scope: NodeId,
        resolver: &mut NameResolver,
        budget: &CollectionBudget,
    ) -> Result<Option<super::super::names::NameResolution>, CollectionError> {
        for id in self.index.facts.documents[document.0]
            .fragments
            .iter()
            .rev()
        {
            budget.step()?;
            let fragment = &self.index.facts.fragments[id.0];
            let Some(node) = fragment.node else {
                continue;
            };
            if !self
                .index
                .source
                .covers_with_budget(node.node().byte_range(), budget)?
            {
                return Ok(None);
            }
            let raw = &self.index.source.bytes()[node.node().byte_range()];
            if let Some(command) =
                crate::lang_helpers::doxygen::structural_command_with_budget(raw, budget)?
            {
                if command.word != b"fn" {
                    return Ok(None);
                }
                // A shorter list than `inherit_context`'s on purpose. A block
                // that is a direct child of a function definition, a union or
                // a lambda stands in its header, not in its body, and resolves
                // in the scope around it, where the named declaration is. The
                // bodies are `compound_statement` or `field_declaration_list`
                // and resolve as before.
                let record = &self.index.canonical.nodes[scope.0];
                let scope = if matches!(
                    record.evidence.node().kind(),
                    "namespace_definition"
                        | "class_specifier"
                        | "struct_specifier"
                        | "compound_statement"
                ) {
                    scope
                } else {
                    record.name_scope
                };
                let qualification = record.qualification;
                let mut result = resolver.resolve_in(
                    command.argument,
                    scope,
                    &mut self.index.facts.owner_lists,
                    budget,
                )?;
                self.reference_qualifications(document, node, qualification, budget)?;
                if result.reason != Some(UnresolvedReason::Ambiguous) && !result.pending {
                    result.reason = qualification.headline().or(result.reason);
                }
                return Ok(Some(result));
            }
        }
        Ok(None)
    }

    fn render_draft(
        &self,
        draft: &mut Draft<'s>,
        budget: &CollectionBudget,
    ) -> Result<(Content<'s>, bool), CollectionError> {
        let mut keys = Vec::new();
        let mut attribute = false;
        for id in &draft.fragments {
            budget.step()?;
            let fragment = &self.index.facts.fragments[id.0];
            attribute |= fragment.form == FragmentForm::Attribute;
            keys.push((fragment.source.pieces()[0].range().start, id.0));
        }
        draft.fragments.clear();
        for (_, id) in crate::documentation::ordering::ordered(keys, budget)? {
            budget.step()?;
            draft.fragments.push(FragmentId(id));
        }
        let result = if self.index.profile == Profile::Irules
            && self.irules_continued_middle(draft, budget)?
        {
            Ok(Content::Unavailable(UnavailableReason::GrammarBoundary))
        } else if attribute {
            self.rust_content(draft, budget)
        } else if draft.gap {
            Ok(Content::Unavailable(UnavailableReason::ExcludedGap))
        } else {
            let fragments = self.draft_fragments(draft, budget)?;
            crate::documentation::text::comments::render(
                self.index.profile,
                &self.index.source,
                &fragments,
                budget,
            )
        };
        Ok((text_content(result)?, attribute))
    }

    fn render_spelling(
        &self,
        draft: &Draft<'s>,
        budget: &CollectionBudget,
    ) -> Result<Option<Content<'s>>, CollectionError> {
        let fragments = self.draft_fragments(draft, budget)?;
        match crate::documentation::text::comments::render_source_cleaned(
            self.index.profile,
            &self.index.source,
            &fragments,
            budget,
        ) {
            Ok(content) => Ok(Some(content)),
            Err(TextError::Source(error)) => Err(error.into()),
            Err(TextError::Unavailable(_)) => Ok(None),
        }
    }

    /// The fragments of a draft, in its order.
    pub(super) fn draft_fragments(
        &self,
        draft: &Draft<'s>,
        budget: &CollectionBudget,
    ) -> Result<Vec<&Fragment<'s>>, SourceError> {
        let mut fragments = Vec::with_capacity(draft.fragments.len());
        for id in &draft.fragments {
            budget.step()?;
            fragments.push(&self.index.facts.fragments[id.0]);
        }
        Ok(fragments)
    }
}

/// The content of a rendered text: the text, or the reason it has none. A
/// source error, such as a cancellation, ends the collection.
pub(super) fn text_content(
    result: Result<Content<'_>, TextError>,
) -> Result<Content<'_>, SourceError> {
    match result {
        Ok(content) => Ok(content),
        Err(TextError::Source(error)) => Err(error),
        Err(TextError::Unavailable(reason)) => Ok(Content::Unavailable(reason)),
    }
}

pub(super) fn java_package_publication<B: WorkBudget>(
    filename: Option<&str>,
    budget: &B,
) -> Result<Publication, SourceError> {
    let Some(name) = filename else {
        return Ok(Publication::Unknown);
    };
    let expected = b"package-info.java";
    if name.len() != expected.len() {
        return Ok(Publication::Ineligible);
    }
    for (&actual, &wanted) in name.as_bytes().iter().zip(expected) {
        crate::documentation::byte_scan::one(budget).map_err(Into::into)?;
        if actual != wanted {
            return Ok(Publication::Ineligible);
        }
    }
    Ok(Publication::Eligible)
}
