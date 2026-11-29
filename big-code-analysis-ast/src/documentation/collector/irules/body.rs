use super::*;

impl Builder<'_> {
    pub(in crate::documentation::collector) fn irules_body_assessment(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let node = syntax(&self.index, id);
        if !matches!(node.kind_id(), kind if kind == Irules::WhenEvent as u16 || kind == Irules::Procedure as u16)
        {
            return Ok(());
        }
        let Some(body) = self.irules_body(id, budget)? else {
            return Ok(());
        };
        let first = self.irules_initial_body_rows(body, budget)?;
        if let Some(comment) = first {
            self.irules_mark_body_pending(id, comment);
        }
        Ok(())
    }

    fn irules_initial_body_rows(
        &mut self,
        body: NodeId,
        budget: &CollectionBudget,
    ) -> Result<Option<NodeId>, CollectionError> {
        let inside = siblings(&self.index, body);
        let Some(&open) = inside.first() else {
            return Ok(None);
        };
        let mut above = None;
        let mut first = None;
        for &child in inside {
            budget.step()?;
            let current = syntax(&self.index, child);
            if newline(&self.index, child) {
                continue;
            }
            if let Some(end) = row(&self.index, child, budget)? {
                if !self.irules_next_body_row(body, open, above, child, budget)? {
                    break;
                }
                if first.is_none() {
                    first = Some(child);
                }
                self.irules_body_initial.insert(child);
                above = Some((child, end));
                continue;
            }
            if current.kind_id() != Irules::LBRACE as u16 {
                break;
            }
        }
        Ok(first)
    }

    fn irules_next_body_row(
        &self,
        body: NodeId,
        open: NodeId,
        above: Option<(NodeId, usize)>,
        child: NodeId,
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        if syntax(&self.index, child).start_position().row
            == syntax(&self.index, body).start_position().row
        {
            return Ok(false);
        }
        let (prior, end) = above.unwrap_or((open, syntax(&self.index, open).end_byte()));
        self.irules_body_row(prior, end, child, above.is_none(), budget)
    }

    fn irules_mark_body_pending(&mut self, id: NodeId, comment: NodeId) {
        let assessment = self.index.assessments.len();
        self.index.assessments.push(Assessment {
            axis: AssessmentAxis::Occurrence,
            reason: BODY_PENDING,
            node: Some(self.index.canonical.nodes[comment.0].evidence),
            document: None,
        });
        self.index.canonical.nodes[id.0].pending.push(assessment);
    }

    fn irules_body_row(
        &self,
        prior: NodeId,
        end: usize,
        comment: NodeId,
        first: bool,
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        let following = syntax(&self.index, comment);
        let span = end..following.start_byte();
        if !self.index.source.covers_with_budget(span.clone(), budget)? {
            return Ok(false);
        }
        let code = self.index.source.bytes();
        Ok(
            following.start_position().row == syntax(&self.index, prior).end_position().row + 1
                && unescaped_line_ends(
                    &code[span],
                    first
                        && line_continues(
                            &code[syntax(&self.index, prior).start_byte()..end],
                            budget,
                        )?,
                    2,
                    budget,
                )? == 1
                && (!first
                    || independent_row(
                        &self.index,
                        self.index.canonical.nodes[comment.0]
                            .parent
                            .unwrap_or(NodeId(0)),
                        comment,
                        budget,
                    )?),
        )
    }
}
