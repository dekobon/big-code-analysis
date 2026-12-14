use super::*;

impl<'s> Builder<'s> {
    pub(in crate::documentation::collector) fn irules_continued_middle(
        &self,
        draft: &Draft<'s>,
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        for id in &draft.fragments[..draft.fragments.len().saturating_sub(1)] {
            budget.step()?;
            let source = &self.index.facts.fragments[id.0].source;
            // Adjacent included ranges split a comment and exclude no byte, so
            // its end is read whole. A row with an excluded byte is no member
            // of a run (`row_after`).
            let Some(span) = source.span().filter(|_| !source.has_excluded_gap()) else {
                continue;
            };
            if line_continues(&self.index.source.bytes()[span], budget)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(in crate::documentation::collector) fn irules_unbound(
        &mut self,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        if !self.index.options.retain_unbound {
            return Ok(());
        }
        for id in 0..self.index.canonical.nodes.len() {
            budget.step()?;
            let id = NodeId(id);
            if self.irules_selected.contains(&id)
                || self.index.canonical.node(id).kind_id() != BODY_ROW_KINDS.comment
                || self.irules_body_initial.contains(&id)
            {
                continue;
            }
            let node = self.index.canonical.node(id);
            let end = spelling_end(&self.index, node, budget)?;
            let source = self
                .index
                .source
                .pieces_with_budget(node.start_byte()..end, budget)?;
            let fragment = self.fragment(
                source,
                self.index.canonical.nodes[id.0].evidence,
                FragmentForm::Comment,
            );
            self.index.evidence.push(CandidateEvidence {
                fragment,
                disposition: CandidateDisposition::Unattached,
            });
        }
        self.irules_sort_unbound(budget)
    }

    fn irules_sort_unbound(&mut self, budget: &CollectionBudget) -> Result<(), CollectionError> {
        let keys = self
            .index
            .evidence
            .iter()
            .enumerate()
            .map(|(at, candidate)| {
                let start = self.index.facts.fragments[candidate.fragment.0]
                    .source
                    .pieces()
                    .first()
                    .map_or(0, |piece| piece.range().start);
                (start, at)
            })
            .collect();
        let order = crate::documentation::ordering::ordered(keys, budget)?;
        let mut evidence: Vec<_> = std::mem::take(&mut self.index.evidence)
            .into_iter()
            .map(Some)
            .collect();
        for (_, at) in order {
            budget.step()?;
            if let Some(candidate) = evidence[at].take() {
                self.index.evidence.push(candidate);
            }
        }
        Ok(())
    }
}
