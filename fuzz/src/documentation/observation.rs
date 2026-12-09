#[cfg(test)]
use super::{Check, Parsed};
use big_code_analysis_ast::documentation::CollectionError;
#[cfg(test)]
use big_code_analysis_ast::{
    cancel::ParseCancel,
    documentation::{DocumentationContext, DocumentationOptions, collect},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Parse,
    #[cfg(test)]
    IncludedParse(usize),
    Collection(Result<(), CollectionError>),
    Repeat,
    CloneRejected,
    ShiftRejected,
    EditRejected,
    #[cfg(test)]
    ActiveWitness,
    OwnerQuery,
    NodeProjection,
    NodeOwners,
    NodeAssociations,
}

#[cfg(test)]
thread_local! {
    static RECORDING: std::cell::RefCell<Option<Vec<Event>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
const RECORDING_LIMIT: usize = 64;

pub(super) fn record(event: Event) {
    #[cfg(test)]
    RECORDING.with_borrow_mut(|recording| {
        if let Some(events) = recording {
            assert!(
                events.len() < RECORDING_LIMIT,
                "bounded operation recorder overflow"
            );
            events.push(event);
        }
    });
    #[cfg(not(test))]
    let _ = event;
}

pub(super) fn observed<T>(event: Event, result: T) -> T {
    record(event);
    result
}

#[cfg(test)]
pub(super) fn active_witness(
    flag: &ParseCancel,
    parsed: &Parsed<'_>,
    options: &DocumentationOptions,
) -> Check {
    if RECORDING.with_borrow(Option::is_some) {
        flag.cancel();
        let result = collect(
            parsed.language,
            parsed.tree,
            parsed.source,
            &DocumentationContext::default(),
            options,
        );
        super::require(
            result.err() == Some(CollectionError::Cancelled),
            "active scope installation witness",
        )?;
        record(Event::ActiveWitness);
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn capture<T>(action: impl FnOnce() -> T) -> (T, Vec<Event>) {
    struct Restore(Option<Vec<Event>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            RECORDING.with_borrow_mut(|current| *current = self.0.take());
        }
    }
    let previous =
        RECORDING.with_borrow_mut(|current| current.replace(Vec::with_capacity(RECORDING_LIMIT)));
    let _restore = Restore(previous);
    let result = action();
    let events = RECORDING.with_borrow_mut(|current| current.take().unwrap());
    (result, events)
}
