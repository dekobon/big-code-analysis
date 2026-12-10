//! The budgeted child scan, which charges one step per child it tests.

use crate::work::budget::WorkBudget;

pub(crate) fn child<'s, B: WorkBudget>(
    node: &crate::Node<'s>,
    predicate: impl Fn(&crate::Node<'s>) -> bool,
    budget: &B,
) -> Result<Option<crate::Node<'s>>, B::Error> {
    for child in node.children() {
        budget.step()?;
        if predicate(&child) {
            return Ok(Some(child));
        }
    }
    Ok(None)
}
