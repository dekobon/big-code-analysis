//! Fallible work accounting shared by source kernels and their infallible callers.

use std::convert::Infallible;

use super::SourceError;

/// Work accounting for a scan: each step and each byte is charged, and an
/// implementation may poll for cancellation as it charges.
///
/// A budget bounds the work done between two cancellation polls; it does not
/// cap the total work. The collection budget polls after a fixed number of
/// steps or bytes, and `NoBudget` charges nothing and never fails.
pub(crate) trait WorkBudget {
    type Error: Into<SourceError>;

    fn checkpoint(&self) -> Result<(), Self::Error>;
    fn step(&self) -> Result<(), Self::Error>;
    fn bytes(&self, count: usize) -> Result<(), Self::Error>;
    fn phase(&self) -> WorkPhase {
        WorkPhase::Collection
    }
    fn set_phase(&self, _: WorkPhase) {}
}

pub(crate) fn binary_search_end<B: WorkBudget>(
    mut end: usize,
    predicate: impl Fn(usize) -> bool,
    budget: &B,
) -> Result<usize, B::Error> {
    let mut first = 0;
    while first < end {
        budget.step()?;
        let middle = first + (end - first) / 2;
        if predicate(middle) {
            first = middle + 1;
        } else {
            end = middle;
        }
    }
    Ok(first)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WorkPhase {
    #[default]
    Collection,
    Classification,
    Projection,
    TsAwait,
    Ranges,
    Batch,
    Text,
    Decoration,
    Names,
    Ordering,
}

pub(crate) fn in_phase<T, B: WorkBudget>(
    budget: &B,
    phase: WorkPhase,
    action: impl FnOnce() -> T,
) -> T {
    struct Restore<'b, B: WorkBudget>(&'b B, WorkPhase);
    impl<B: WorkBudget> Drop for Restore<'_, B> {
        fn drop(&mut self) {
            self.0.set_phase(self.1);
        }
    }
    let _restore = Restore(budget, budget.phase());
    budget.set_phase(phase);
    action()
}

pub(crate) struct NoBudget;

impl WorkBudget for NoBudget {
    type Error = Infallible;

    #[inline]
    fn checkpoint(&self) -> Result<(), Infallible> {
        Ok(())
    }

    #[inline]
    fn step(&self) -> Result<(), Infallible> {
        Ok(())
    }

    #[inline]
    fn bytes(&self, _: usize) -> Result<(), Infallible> {
        Ok(())
    }
}

pub(crate) fn infallible<T>(result: Result<T, Infallible>) -> T {
    let Ok(value) = result;
    value
}

pub(crate) fn reverse<T, B: WorkBudget>(items: &mut [T], budget: &B) -> Result<(), B::Error> {
    for at in 0..items.len() / 2 {
        budget.step()?;
        items.swap(at, items.len() - at - 1);
    }
    Ok(())
}

/// The first of `items` that `hit` accepts: one step before each test.
pub(crate) fn position<T, B: WorkBudget>(
    items: &[T],
    mut hit: impl FnMut(&T) -> Result<bool, B::Error>,
    budget: &B,
) -> Result<Option<usize>, B::Error> {
    for (at, item) in items.iter().enumerate() {
        budget.step()?;
        if hit(item)? {
            return Ok(Some(at));
        }
    }
    Ok(None)
}

/// The last of `items` that `hit` accepts: one step before each test.
pub(crate) fn rposition<T, B: WorkBudget>(
    items: &[T],
    mut hit: impl FnMut(&T) -> Result<bool, B::Error>,
    budget: &B,
) -> Result<Option<usize>, B::Error> {
    for (at, item) in items.iter().enumerate().rev() {
        budget.step()?;
        if hit(item)? {
            return Ok(Some(at));
        }
    }
    Ok(None)
}

/// The `items` that `keep` accepts, in order: one step before each test.
pub(crate) fn filter<T: Copy, B: WorkBudget>(
    items: &[T],
    mut keep: impl FnMut(&T) -> Result<bool, B::Error>,
    budget: &B,
) -> Result<Vec<T>, B::Error> {
    let mut kept = Vec::new();
    for item in items {
        budget.step()?;
        if keep(item)? {
            kept.push(*item);
        }
    }
    Ok(kept)
}

/// Whether `left` and `right` hold the same bytes: one byte charged for
/// each pair compared, and none when the lengths differ.
pub(crate) fn same_bytes<B: WorkBudget>(
    left: &[u8],
    right: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    if left.len() != right.len() {
        return Ok(false);
    }
    for (l, r) in left.iter().zip(right) {
        budget.bytes(1)?;
        if l != r {
            return Ok(false);
        }
    }
    Ok(true)
}
