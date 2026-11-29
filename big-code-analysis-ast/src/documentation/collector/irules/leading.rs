use super::*;

impl Builder<'_> {
    #[allow(clippy::too_many_lines)] // Reads and stores one adjacent source run.
    pub(super) fn irules_leading(
        &mut self,
        target: NodeId,
        scope: NodeId,
        certainty: Option<UnresolvedReason>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let members = self.irules_leading_members(target, scope, budget)?;
        let Some(members) = members else {
            return Ok(());
        };
        self.irules_publish_leading(target, scope, certainty, members, budget)
    }

    fn irules_leading_members(
        &self,
        target: NodeId,
        scope: NodeId,
        budget: &CollectionBudget,
    ) -> Result<Option<Vec<(NodeId, usize)>>, CollectionError> {
        let last = self.irules_last_row(target, scope, budget)?;
        let Some((before, comment, end)) = last else {
            return Ok(None);
        };
        let mut members = vec![(comment, end)];
        self.irules_preceding_rows(scope, before - 1, &mut members, budget)?;
        self.irules_trim_top(scope, &mut members, budget)?;
        Ok((!members.is_empty()).then_some(members))
    }

    fn irules_trim_top(
        &self,
        scope: NodeId,
        members: &mut Vec<(NodeId, usize)>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let code = self.index.source.bytes();
        while let Some(&(top, _)) = members.last() {
            budget.step()?;
            if independent_row(&self.index, scope, top, budget)? {
                break;
            }
            let mut popped = members.pop();
            while let Some((id, end)) = popped {
                budget.step()?;
                let start = self.index.canonical.node(id).start_byte();
                if !line_continues(&code[start..end], budget)? {
                    break;
                }
                popped = members.pop();
            }
        }
        Ok(())
    }

    fn irules_last_row(
        &self,
        target: NodeId,
        scope: NodeId,
        budget: &CollectionBudget,
    ) -> Result<Option<(usize, NodeId, usize)>, CollectionError> {
        let children = self.index.canonical.children_of(scope);
        let mut before = self.index.canonical.nodes[target.0].ordinal;
        if before > 0 && newline(&self.index, children[before - 1]) {
            budget.step()?;
            before -= 1;
        }
        let comment = before
            .checked_sub(1)
            .and_then(|at| children.get(at))
            .copied();
        let Some(comment) = comment else {
            return Ok(None);
        };
        let end = row(&self.index, comment, budget)?;
        match end {
            Some(end) => {
                let adjacent = self.irules_adjacent(comment, end, target, budget)?;
                Ok(adjacent.then_some((before, comment, end)))
            }
            None => Ok(None),
        }
    }

    fn irules_preceding_rows(
        &self,
        scope: NodeId,
        mut at: usize,
        members: &mut Vec<(NodeId, usize)>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let children = self.index.canonical.children_of(scope);
        while at > 0 {
            budget.step()?;
            let previous = at - 1;
            if newline(&self.index, children[previous]) {
                at -= 1;
                continue;
            }
            let Some(previous_end) = row(&self.index, children[previous], budget)? else {
                break;
            };
            let lower = members.last().map_or(children[previous], |&(id, _)| id);
            if !self.irules_adjacent(children[previous], previous_end, lower, budget)? {
                break;
            }
            members.push((children[previous], previous_end));
            at = previous;
        }
        Ok(())
    }

    fn irules_adjacent(
        &self,
        upper: NodeId,
        end: usize,
        lower: NodeId,
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        let upper = self.index.canonical.node(upper);
        let lower = self.index.canonical.node(lower);
        let span = end..lower.start_byte();
        if !self.index.source.covers_with_budget(span.clone(), budget)? {
            return Ok(false);
        }
        let gap = &self.index.source.bytes()[span];
        Ok(upper.end_position().row + 1 == lower.start_position().row
            && unescaped_line_ends(gap, false, 2, budget)? == 1
            && crate::documentation::byte_scan::position(
                gap,
                |byte| !matches!(byte, b'\n' | b'\r' | b' ' | b'\t' | b'\x0b' | b'\x0c'),
                budget,
            )?
            .is_none())
    }

    fn irules_publish_leading(
        &mut self,
        target: NodeId,
        scope: NodeId,
        certainty: Option<UnresolvedReason>,
        members: Vec<(NodeId, usize)>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let uncertain = self
            .irules_continued_run(&members, budget)?
            .then_some(UnresolvedReason::GrammarBoundary)
            .or(certainty);
        let mut fragments = Vec::new();
        for (member, end) in members.into_iter().rev() {
            budget.step()?;
            let start = self.index.canonical.node(member).start_byte();
            let source = self.index.source.pieces_with_budget(start..end, budget)?;
            fragments.push(self.fragment(
                source,
                self.index.canonical.nodes[member.0].evidence,
                FragmentForm::Comment,
            ));
            self.irules_selected.insert(member);
        }
        self.drafts.push(Draft {
            fragments,
            target: Some(target),
            scope,
            binding: Some(self.index.canonical.nodes[target.0].evidence),
            role: DocumentRole::LeadingComment,
            unresolved: uncertain,
            pending: false,
            gap: false,
        });
        Ok(())
    }

    fn irules_continued_run(
        &self,
        members: &[(NodeId, usize)],
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        let Some(&(member, end)) = members.first() else {
            return Ok(false);
        };
        let start = self.index.canonical.node(member).start_byte();
        line_continues(&self.index.source.bytes()[start..end], budget).map_err(Into::into)
    }
}
