use super::*;

// Whether `gap` holds only Tcl blanks and backslash-newlines: a backslash
// before LF, CR LF or a CR alone, which Tcl reads as one blank.
fn joined_blanks(gap: &[u8], budget: &CollectionBudget) -> Result<bool, CollectionError> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum After {
        Blank,
        Backslash,
        EscapedCr,
    }
    let mut after = After::Blank;
    let stray = crate::documentation::byte_scan::position(
        gap,
        |byte| {
            let (next, joined) = match (after, byte) {
                (After::Backslash, b'\r') => (After::EscapedCr, true),
                (After::Backslash | After::EscapedCr, b'\n') => (After::Blank, true),
                (After::Backslash, _) => (After::Blank, false),
                (_, b'\\') => (After::Backslash, true),
                (_, byte) => (After::Blank, tcl_blank(byte)),
            };
            after = next;
            !joined
        },
        budget,
    )?;
    Ok(stray.is_none() && after != After::Backslash)
}

impl Builder<'_> {
    pub(in crate::documentation::collector) fn irules_body_assessment(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let node = self.index.canonical.node(id);
        if !matches!(
            Irules::from(node.kind_id()),
            Irules::WhenEvent | Irules::Procedure
        ) {
            return Ok(());
        }
        let Some(body) = self.irules_body(id, budget)? else {
            return Ok(());
        };
        if let Some(comment) = self.irules_initial_body_rows(body, budget)? {
            let evidence = self.index.canonical.nodes[comment.0].evidence;
            self.pend(id, AssessmentAxis::Occurrence, BODY_PENDING, evidence);
        }
        Ok(())
    }

    // The rows of Tcl's lead block, read as physical rows. See
    // `lang_helpers::irules::BODY_ROW_KINDS` for where this differs from
    // `tcl_family::BodyRows`.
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
            // Before the first row, a backslash before CR LF is bytes of the
            // gap from the brace, as the grammar's reading before LF alone is.
            let node = self.index.canonical.node(child);
            if above.is_none()
                && backslash_before_crlf(self.index.source.bytes(), node.byte_range())
            {
                continue;
            }
            if let Some(end) = self.irules_lead_row(body, open, above, child, budget)? {
                first.get_or_insert(child);
                self.irules_body_initial.insert(child);
                above = Some((child, end));
            } else if node.kind_id() != Irules::LBRACE as u16 {
                break;
            }
        }
        Ok(first)
    }

    // The spelling end of `child` when it is the next row of the lead block:
    // the first row, on the brace's row or below blank rows, or a row right
    // below the row `above`.
    fn irules_lead_row(
        &self,
        body: NodeId,
        open: NodeId,
        above: Option<(NodeId, usize)>,
        child: NodeId,
        budget: &CollectionBudget,
    ) -> Result<Option<usize>, CollectionError> {
        // Only the first accepted row can share the brace's row: a comment
        // runs to its row's end, so every later one starts below it.
        if let Some(end) = self.irules_brace_row(open, child, false, budget)? {
            return Ok(Some(end));
        }
        Ok(match row(&self.index, child, budget)? {
            Some(end) if self.irules_next_body_row(body, open, above, child, budget)? => Some(end),
            Some(_) if above.is_none() => self.irules_brace_row(open, child, true, budget)?,
            _ => None,
        })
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
    // is the first row of the body text, as Tcl's lead block reads it. With
    // `joined`, a comment that the grammar puts on a later row is on the
    // brace's row too when only blanks and backslash-newlines stand between:
    // Tcl joins a backslash and the line end after it into one blank, also
    // inside braces, as `tcl_family::BodyRows` reads it.
    fn irules_brace_row(
        &self,
        open: NodeId,
        child: NodeId,
        joined: bool,
        budget: &CollectionBudget,
    ) -> Result<Option<usize>, CollectionError> {
        let brace = self.index.canonical.node(open);
        if self.index.canonical.node(child).start_position().row != brace.end_position().row {
            let gap = brace.end_byte()..self.index.canonical.node(child).start_byte();
            let continued = joined
                && self.index.source.covers_with_budget(gap.clone(), budget)?
                && joined_blanks(&self.index.source.bytes()[gap.clone()], budget)?;
            return if continued {
                super::row_after(&self.index, child, gap.end, budget)
            } else {
                Ok(None)
            };
        }
        super::row_after(&self.index, child, brace.end_byte(), budget)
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
        let rows = following
            .start_position()
            .row
            .saturating_sub(self.index.canonical.node(prior).end_position().row);
        let line_ends = unescaped_line_ends(
            &code[span],
            first
                && line_continues(
                    &code[self.index.canonical.node(prior).start_byte()..end],
                    budget,
                )?,
            2,
            budget,
        )?;
        // Blank rows may stand between the brace and the first row, as before
        // Tcl's lead block; between two rows of the block they end it.
        let adjacent = if first {
            rows >= 1 && line_ends >= 1
        } else {
            rows == 1 && line_ends == 1
        };
        Ok(adjacent
            && (!first
                || independent_row(
                    &self.index,
                    self.index.canonical.parent_or_root(comment),
                    comment,
                    budget,
                )?))
    }
}
