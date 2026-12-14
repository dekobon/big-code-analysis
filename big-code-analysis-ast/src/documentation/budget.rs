//! The collection budget and its test hooks, over the kernel re-exported from `crate::work`.
//!
//! The budget bounds the work between two cancellation polls in the scans this
//! crate owns. A single tree-sitter call or allocation is not interrupted, and
//! dropping the partial state of a cancelled collection still costs the
//! storage it holds.

pub(crate) use crate::node::child;
pub(crate) use crate::work::budget::*;

use std::cell::Cell;

use super::SourceError;

/// Steps of collection work between two cancellation polls.
pub(super) const STEP_INTERVAL: usize = 1_024;
/// Source bytes charged between two cancellation polls; a bulk copy is split
/// into chunks of at most this size so a poll is never further away.
pub(super) const BYTE_INTERVAL: usize = 16 * 1_024;

#[derive(Default)]
pub(super) struct CollectionBudget {
    steps: Cell<usize>,
    bytes: Cell<usize>,
    phase: Cell<WorkPhase>,
}

// These count actual checkpoints, not calls to a generic NoBudget wrapper.
crate::observation::counter!(polls, cfg(any(test, feature = "test-support")));
crate::observation::counter!(byte_charges, cfg(any(test, feature = "test-support")));

/// Steps and bytes charged to every `CollectionBudget` on this thread.
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(super) struct Charges {
    pub(super) steps: usize,
    pub(super) bytes: usize,
}

#[cfg(test)]
thread_local! {
    static CHARGES: Cell<Charges> = const { Cell::new(Charges { steps: 0, bytes: 0 }) };
}

#[cfg(test)]
pub(super) fn charges() -> Charges {
    CHARGES.with(Cell::get)
}

impl CollectionBudget {
    fn charge(
        &self,
        counter: &Cell<usize>,
        count: usize,
        interval: usize,
    ) -> Result<(), SourceError> {
        let mut remaining = count;
        while remaining >= interval - counter.get() {
            remaining -= interval - counter.get();
            counter.set(0);
            self.checkpoint()?;
        }
        counter.set(counter.get() + remaining);
        Ok(())
    }
}

impl WorkBudget for CollectionBudget {
    type Error = SourceError;

    fn checkpoint(&self) -> Result<(), SourceError> {
        polls::record();
        #[cfg(test)]
        cancel_at_checkpoint(self.phase.get());
        self.steps.set(0);
        self.bytes.set(0);
        if crate::cancel::requested() {
            Err(SourceError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn step(&self) -> Result<(), SourceError> {
        #[cfg(test)]
        CHARGES.with(|charges| {
            charges.update(|total| Charges {
                steps: total.steps + 1,
                ..total
            });
        });
        self.charge(&self.steps, 1, STEP_INTERVAL)
    }

    fn bytes(&self, count: usize) -> Result<(), SourceError> {
        #[cfg(test)]
        CHARGES.with(|charges| {
            charges.update(|total| Charges {
                bytes: total.bytes + count,
                ..total
            });
        });
        byte_charges::record();
        self.charge(&self.bytes, count, BYTE_INTERVAL)
    }
    fn phase(&self) -> WorkPhase {
        self.phase.get()
    }
    fn set_phase(&self, phase: WorkPhase) {
        self.phase.set(phase);
    }
}

#[cfg(test)]
thread_local! {
    static CANCEL_AT: Cell<Option<usize>> = const { Cell::new(None) };
    static CANCEL_PHASE: Cell<Option<WorkPhase>> = const { Cell::new(None) };
}

#[cfg(test)]
fn cancel_at_checkpoint(phase: WorkPhase) {
    CANCEL_AT.with(|at| {
        if at.get() == Some(polls::observed()) {
            crate::cancel::cancel_installed_for_test();
        }
    });
    CANCEL_PHASE.with(|wanted| {
        if wanted.get() == Some(phase) {
            crate::cancel::cancel_installed_for_test();
        }
    });
}

#[cfg(test)]
pub(super) fn cancel_in_phase<T>(phase: WorkPhase, action: impl FnOnce() -> T) -> T {
    struct Restore(Option<WorkPhase>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CANCEL_PHASE.with(|slot| slot.set(self.0));
        }
    }
    let _restore = Restore(CANCEL_PHASE.with(|slot| slot.replace(Some(phase))));
    crate::cancel::ParseCancel::new().run(action)
}

#[cfg(test)]
pub(super) fn cancel_after<T>(checkpoints: usize, action: impl FnOnce() -> T) -> T {
    struct Restore(Option<usize>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CANCEL_AT.with(|at| at.set(self.0));
        }
    }
    let previous = CANCEL_AT.with(|at| at.replace(Some(polls::observed() + checkpoints)));
    let _restore = Restore(previous);
    crate::cancel::ParseCancel::new().run(action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_work_and_explicit_checkpoints_have_bounded_intervals() {
        let budget = CollectionBudget::default();
        let before = polls::observed();
        for _ in 0..STEP_INTERVAL - 1 {
            budget.step().unwrap();
        }
        budget.bytes(BYTE_INTERVAL - 1).unwrap();
        assert_eq!(polls::observed() - before, 0);
        budget.step().unwrap();
        assert_eq!(polls::observed() - before, 1);
        budget.bytes(BYTE_INTERVAL).unwrap();
        assert_eq!(polls::observed() - before, 2);
        budget.checkpoint().unwrap();
        assert_eq!(polls::observed() - before, 3);
    }

    #[test]
    fn a_long_byte_charge_polls_at_each_interval_from_its_remainder() {
        let budget = CollectionBudget::default();
        budget.bytes(5).unwrap();
        assert_eq!(budget.bytes.get(), 5);
        let before = polls::observed();
        budget.bytes(3 * BYTE_INTERVAL + 7).unwrap();
        // expected: from 5 bytes, the interval fills after BYTE_INTERVAL - 5
        // and twice more, three polls for 3 BYTE_INTERVAL - 5 bytes; the
        // last 12 of the charge are the remainder.
        assert_eq!(polls::observed() - before, 3);
        assert_eq!(budget.bytes.get(), 12);
        assert_eq!(budget.steps.get(), 0);
    }

    #[test]
    fn a_cancellation_on_the_second_poll_of_one_byte_charge_propagates() {
        let budget = CollectionBudget::default();
        budget.bytes(5).unwrap();
        let before = polls::observed();
        let charged = cancel_after(2, || budget.bytes(3 * BYTE_INTERVAL + 7));
        // expected: the first poll passes and the second, the one
        // `cancel_after(2)` cancels, ends the charge with its error, before
        // the third interval is reached.
        assert_eq!(charged, Err(SourceError::Cancelled));
        assert_eq!(polls::observed() - before, 2);
    }

    #[test]
    fn no_budget_never_polls_even_under_active_cancellation() {
        let flag = crate::cancel::ParseCancel::new();
        flag.cancel();
        let before = polls::observed();
        flag.run(|| {
            infallible(NoBudget.checkpoint());
            infallible(NoBudget.step());
            infallible(NoBudget.bytes(usize::MAX));
        });
        assert_eq!(polls::observed() - before, 0);
    }
}
