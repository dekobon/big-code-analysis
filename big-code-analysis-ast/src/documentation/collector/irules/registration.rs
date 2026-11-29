use super::*;

impl Builder<'_> {
    pub(in crate::documentation::collector) fn irules_register(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let target_node = Node::from_tree_sitter(self.index.canonical.node(id));
        if !crate::IrulesCode::is_source_doc_target(
            &target_node,
            self.index.source.bytes(),
            Ancestors::unknown(),
        ) {
            return Ok(());
        }
        let scope = self.index.canonical.nodes[id.0].parent.unwrap_or(NodeId(0));
        let after = self.index.canonical.nodes[id.0].ordinal + 1;
        let next = self.index.canonical.children_of(scope).get(after).copied();
        let certainty = self.irules_owner_reason(id, scope, next, budget)?;
        if certainty.is_none() {
            self.add_owner(id, Owner::Node(self.index.canonical.nodes[id.0].evidence));
        } else {
            self.index.canonical.nodes[id.0].projection = Projection::Pending;
        }
        self.irules_leading(id, scope, certainty, budget)
    }

    fn irules_owner_reason(
        &mut self,
        id: NodeId,
        scope: NodeId,
        next: Option<NodeId>,
        budget: &CollectionBudget,
    ) -> Result<Option<UnresolvedReason>, CollectionError> {
        let node = self.index.canonical.node(id);
        let covered = self
            .index
            .source
            .covers_with_budget(node.byte_range(), budget)?;
        if !covered {
            return Ok(Some(UnresolvedReason::ExcludedGap));
        }
        if scope != NodeId(0) {
            return Ok(Some(UnresolvedReason::GrammarBoundary));
        }
        if node.kind_id() == Irules::Procedure as u16
            && !self.irules_static_name(self.index.canonical.children_of(id), budget)?
        {
            return Ok(Some(UnresolvedReason::Dynamic));
        }
        let listed = self
            .irules_scan
            .command_at(&self.index.source, node.start_byte(), budget)?;
        let expected = self.irules_command(id, budget)?;
        let certainty = match (listed, expected) {
            (Listed::Unknown, _) => Some(UnresolvedReason::ExcludedGap),
            (Listed::Command(actual), Some(expected)) if actual == expected => None,
            _ => Some(UnresolvedReason::GrammarBoundary),
        };
        if certainty.is_some() {
            return Ok(certainty);
        }
        self.irules_declaration_reason(id, next, budget)
    }

    fn irules_declaration_reason(
        &self,
        id: NodeId,
        next: Option<NodeId>,
        budget: &CollectionBudget,
    ) -> Result<Option<UnresolvedReason>, CollectionError> {
        let node = self.index.canonical.node(id);
        if next.is_some_and(|next| {
            let follower = self.index.canonical.node(next);
            follower.is_missing() && follower.start_byte() < self.index.source.bytes().len()
        }) || node.has_error()
            || node.is_missing()
        {
            return Ok(Some(UnresolvedReason::GrammarBoundary));
        }
        let body = self.irules_body(id, budget)?;
        if !matches!(body, Some(body) if self.irules_braces_match(id, body, budget)?) {
            return Ok(Some(UnresolvedReason::GrammarBoundary));
        }
        Ok(None)
    }

    pub(super) fn irules_body(
        &self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<Option<NodeId>, CollectionError> {
        for &child in self.index.canonical.children_of(id).iter().rev() {
            budget.step()?;
            if self.index.canonical.node(child).kind_id() == Irules::BracedWord as u16 {
                return Ok(Some(child));
            }
        }
        Ok(None)
    }

    pub(super) fn irules_braces_match(
        &self,
        id: NodeId,
        body: NodeId,
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        let node = self.index.canonical.node(id);
        let body = self.index.canonical.node(body);
        let correct_body = braced_word_end(
            &self.index.source.bytes()[..node.end_byte()],
            body.start_byte(),
            budget,
        )? == Some(body.end_byte());
        if !correct_body {
            return Ok(false);
        }
        if node.kind_id() != Irules::Procedure as u16 {
            return Ok(true);
        }
        match self.irules_arguments(id, budget)? {
            Some(argument)
                if self.index.source.bytes().get(argument.start_byte()) == Some(&b'{') =>
            {
                Ok(braced_word_end(
                    &self.index.source.bytes()[..argument.end_byte()],
                    argument.start_byte(),
                    budget,
                )? == Some(argument.end_byte()))
            }
            Some(argument) => Ok(!argument.has_error()
                && argument.named_child_count() == 1
                && argument
                    .named_child(0)
                    .is_some_and(|child| child.kind_id() == Irules::SimpleWord as u16)),
            None => Ok(false),
        }
    }

    fn irules_arguments<'a>(
        &'a self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<Option<tree_sitter::Node<'a>>, CollectionError> {
        for &child in self.index.canonical.children_of(id) {
            budget.step()?;
            let argument = self.index.canonical.node(child);
            if argument.kind_id() == Irules::Arguments as u16 {
                return Ok(Some(argument));
            }
        }
        Ok(None)
    }

    pub(super) fn irules_static_name(
        &self,
        children: &[NodeId],
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        let mut name = None;
        for &child in children.iter().skip(1) {
            budget.step()?;
            let node = self.index.canonical.node(child);
            if node.kind_id() == Irules::Arguments as u16 {
                break;
            }
            if node.has_error()
                || !matches!(node.kind_id(), kind if kind == Irules::SimpleWord as u16 || kind == Irules::EscapedCharacter as u16)
            {
                return Ok(false);
            }
            if let Some(end) = name
                && end != node.start_byte()
            {
                return Ok(false);
            }
            name = Some(node.end_byte());
        }
        Ok(name.is_some())
    }
}
