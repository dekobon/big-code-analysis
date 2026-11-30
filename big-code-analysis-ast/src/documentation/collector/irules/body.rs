use super::*;

impl Builder<'_> {
    pub(in crate::documentation::collector) fn irules_body_assessment(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let node = self.index.canonical.node(id);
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
        let inside = self.index.canonical.children_of(body);
        let Some(&open) = inside.first() else {
            return Ok(None);
        };
        let mut above = None;
        let mut first = None;
        for &child in inside {
            budget.step()?;
            if newline(&self.index, child) {
                continue;
            }
            let accepted = match self.irules_brace_row(open, above, child, budget)? {
                Some(end) => Some(end),
                None => match row(&self.index, child, budget)? {
                    Some(end) if self.irules_next_body_row(body, open, above, child, budget)? => {
                        Some(end)
                    }
                    Some(_) => break,
                    None => None,
                },
            };
            if let Some(end) = accepted {
                first.get_or_insert(child);
                self.irules_body_initial.insert(child);
                above = Some((child, end));
            } else if self.index.canonical.node(child).kind_id() != Irules::LBRACE as u16 {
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
        if self.index.canonical.node(child).start_position().row
            == self.index.canonical.node(body).start_position().row
        {
            return Ok(false);
        }
        let (prior, end) = above.unwrap_or((open, self.index.canonical.node(open).end_byte()));
        self.irules_body_row(prior, end, child, above.is_none(), budget)
    }

    // A comment that follows the opening brace on its row, past blanks alone,
    // is the first row of the body text, as Tcl's lead block reads it.
    fn irules_brace_row(
        &self,
        open: NodeId,
        above: Option<(NodeId, usize)>,
        child: NodeId,
        budget: &CollectionBudget,
    ) -> Result<Option<usize>, CollectionError> {
        let (brace, comment) = (
            self.index.canonical.node(open),
            self.index.canonical.node(child),
        );
        if above.is_some()
            || comment.kind_id() != COMMENT_KIND
            || comment.is_missing()
            || comment.start_position().row != brace.end_position().row
        {
            return Ok(None);
        }
        let between = brace.end_byte()..comment.start_byte();
        let blank = self
            .index
            .source
            .covers_with_budget(between.clone(), budget)?
            && crate::documentation::byte_scan::position(
                &self.index.source.bytes()[between],
                |byte| !tcl_blank(byte),
                budget,
            )?
            .is_none();
        Ok(if blank {
            Some(spelling_end(&self.index, comment, budget)?)
        } else {
            None
        })
    }

    fn irules_mark_body_pending(&mut self, id: NodeId, comment: NodeId) {
        let evidence = self.index.canonical.nodes[comment.0].evidence;
        self.pend(id, AssessmentAxis::Occurrence, BODY_PENDING, evidence);
    }

    fn irules_body_row(
        &self,
        prior: NodeId,
        end: usize,
        comment: NodeId,
        first: bool,
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        let following = self.index.canonical.node(comment);
        let span = end..following.start_byte();
        if !self.index.source.covers_with_budget(span.clone(), budget)? {
            return Ok(false);
        }
        let code = self.index.source.bytes();
        Ok(following.start_position().row
            == self.index.canonical.node(prior).end_position().row + 1
            && unescaped_line_ends(
                &code[span],
                first
                    && line_continues(
                        &code[self.index.canonical.node(prior).start_byte()..end],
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
                )?))
    }
}
