//! The collector's reading of a Bash source: where its walk stands for Bash.

use crate::documentation::UnresolvedReason;
use crate::documentation::streaming::positional::{OpenerReason, RunSelection, SourceRun};
use crate::lang_helpers::shdoc::scan::{Place, Scan};
use crate::lang_helpers::shdoc::target;
use crate::node::Node;
use crate::source::SourceContext;
use crate::work::SourceError;
use crate::work::budget::{WorkBudget, binary_search_end};

/// What the walk of the collector reads of a Bash source. The scan runs
/// with the walk: before the walk reads a node, the scan has read every
/// byte before it, and it says what Bash reads at the node's first byte.
/// The walk visits nodes in source order, so the scan reads each byte once.
#[derive(Default)]
pub(crate) struct Reading<'s> {
    scan: Option<Scan<'s>>,
    /// What the scan reads at the first byte of the node the walk entered.
    here: Place,
    /// The comment nodes entered since the last node of another kind, by
    /// first byte: the members of the run that the last of them ends.
    rows: Vec<(usize, Place)>,
}

impl<'s> Reading<'s> {
    /// The scan of `source`, at its first byte, over its included bytes:
    /// one step for each included range it copies.
    fn open<B: WorkBudget>(
        source: &SourceContext<'s>,
        budget: &B,
    ) -> Result<Scan<'s>, SourceError> {
        let mut ranges = Vec::with_capacity(source.continuous().len());
        for range in source.continuous() {
            budget.step().map_err(Into::into)?;
            ranges.push(range.clone());
        }
        Ok(Scan::new(source.bytes(), ranges))
    }

    /// Takes the next node of the walk, in source order. The first call
    /// starts the scan of `source`.
    pub(crate) fn enter<B: WorkBudget>(
        &mut self,
        source: &SourceContext<'s>,
        node: &Node<'_>,
        comment: bool,
        budget: &B,
    ) -> Result<(), SourceError> {
        let scan = match &mut self.scan {
            Some(scan) => scan,
            unopened => unopened.insert(Self::open(source, budget)?),
        };
        let start = node.start_byte();
        if comment {
            scan.read(start, budget).map_err(Into::into)?;
        } else {
            scan.advance(start, budget).map_err(Into::into)?;
        }
        if node.is_error() || node.is_missing() {
            // A recovery node may stand at the opener of a literal.
            scan.stop_at(start);
        }
        self.here = scan.place(start);
        if comment {
            // The node is a row only where the scan reads the same comment.
            if matches!(self.here, Place::Comment { end, .. } if end != node.end_byte()) {
                self.here = Place::Text;
            }
            self.rows.push((start, self.here));
        } else {
            self.rows.clear();
        }
        Ok(())
    }

    /// Leaves a node. The answer is why the end of a function is not
    /// confirmed: at the byte where the grammar ends it, the scan stands
    /// inside a string, a text or a form, or it stopped before that byte.
    pub(crate) fn leave<B: WorkBudget>(
        &mut self,
        node: &Node<'_>,
        budget: &B,
    ) -> Result<Option<UnresolvedReason>, B::Error> {
        let Some(scan) = self.scan.as_mut() else {
            return Ok(None);
        };
        scan.advance(node.end_byte(), budget)?;
        let open = target(node) && scan.inside(node.end_byte());
        Ok(open.then(|| scan.stopped().unwrap_or(UnresolvedReason::GrammarBoundary)))
    }

    /// Whether the node the walk entered stands inside a comment, a quoted
    /// string or the text of a here-document: it is not read.
    pub(crate) fn text(&self) -> bool {
        self.here == Place::Text
    }

    /// Whether the comment node the walk entered is no comment for Bash.
    pub(crate) fn unread(&self) -> bool {
        matches!(self.here, Place::Text | Place::Form | Place::Code { .. })
    }

    /// Whether the node the walk entered stands at or behind the place
    /// where the scan stopped.
    pub(crate) fn withheld(&self) -> bool {
        matches!(self.here, Place::Behind(_))
    }

    /// Whether a function the walk entered waits for a later decision: it
    /// stands in a substitution or another form that the scan read on its
    /// row, in back quotes, behind the place where the scan stopped, or
    /// where Bash starts no word.
    pub(crate) fn waits(&self) -> bool {
        matches!(
            self.here,
            Place::Form | Place::Unknown | Place::Behind(_) | Place::Code { word: false, .. }
        )
    }

    /// What the scan read at the comment node that starts at `start`.
    fn row<B: WorkBudget>(&self, start: usize, budget: &B) -> Result<Place, B::Error> {
        let at = binary_search_end(self.rows.len(), |at| self.rows[at].0 < start, budget)?;
        Ok(match self.rows.get(at) {
            Some((found, place)) if *found == start => *place,
            _ => Place::Text,
        })
    }

    /// Keeps the members of `run` that are comments for Bash. The answer
    /// is whether a row of the document does not open a line of its own
    /// or stands behind excluded bytes; `None`: a member among the rows of
    /// the document is no comment for Bash.
    fn rows<B: WorkBudget>(
        &self,
        run: &mut SourceRun<'s>,
        budget: &B,
    ) -> Result<Option<bool>, B::Error> {
        let (mut started, mut loose) = (false, false);
        let mut members = Vec::new();
        for member in std::mem::take(&mut run.members) {
            budget.step()?;
            started |= member.selected;
            match self.row(member.node.node().start_byte(), budget)? {
                Place::Comment { line, .. } => loose |= member.selected && !line,
                Place::Unknown => loose |= member.selected,
                _ if started => return Ok(None),
                _ => continue,
            }
            members.push(member);
        }
        run.members = members;
        Ok(Some(loose))
    }

    /// Whether Bash starts a command line at `start`. Behind the place
    /// where the scan stopped the answer is yes: there the function's own
    /// qualification says that its reading is not confirmed.
    fn opens_line<B: WorkBudget>(&mut self, start: usize, budget: &B) -> Result<bool, B::Error> {
        let Some(scan) = self.scan.as_mut() else {
            return Ok(true);
        };
        scan.advance(start, budget)?;
        Ok(match scan.place(start) {
            Place::Behind(_) => true,
            Place::Code { word, line } => word && line,
            _ => false,
        })
    }

    /// Confirms the run that the shared path decided at the comment node
    /// the walk entered. A member that is no comment for Bash is left
    /// out; if it stands among the rows of the document, the run is not
    /// read. If a row of the document or the function does not open a
    /// line of its own, or stands behind excluded bytes, the run is not
    /// selected: its rows are candidates, and without unbound retention
    /// only its directive rows are kept.
    pub(crate) fn confirm<B: WorkBudget>(
        &mut self,
        mut run: SourceRun<'s>,
        retain_unbound: bool,
        budget: &B,
    ) -> Result<Option<SourceRun<'s>>, B::Error> {
        if self.scan.is_none() {
            return Ok(Some(run));
        }
        let Some(mut loose) = self.rows(&mut run, budget)? else {
            return Ok(None);
        };
        if let (RunSelection::Opener(OpenerReason::FollowingItem), Some(function)) =
            (run.selection, run.target)
        {
            loose |= !self.opens_line(function.node().start_byte(), budget)?;
        }
        if loose {
            // Without a selected member the run gives no document; its
            // rows are candidates. The positional stream kept a directive
            // only when directive evidence was asked for, and never
            // selected it.
            run.members.retain_mut(|member| {
                member.selected = false;
                retain_unbound || member.directive
            });
            if !retain_unbound && run.members.is_empty() {
                return Ok(None);
            }
        }
        Ok(Some(run))
    }
}
