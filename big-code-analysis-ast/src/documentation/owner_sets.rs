//! Owner lists stored once in one arena, and the copyable sets that name them.

use std::ops::Range;

use super::OwnerId;
use super::budget::WorkBudget;
#[cfg(test)]
use super::budget::{NoBudget, infallible};

#[derive(Clone, Copy)]
pub(super) struct ListId(usize);

super::opaque_id_debug!(ListId);

/// The owners a node stands for: one inline, or a list in [`OwnerLists`].
#[derive(Clone, Copy, Debug)]
pub(super) enum OwnerSet {
    One(OwnerId),
    Many(ListId),
}

/// Every owner list, each appended once and never changed afterwards, so
/// nodes that stand for the same owners share one list.
#[derive(Default)]
pub(super) struct OwnerLists {
    elements: Vec<OwnerId>,
    lists: Vec<Range<usize>>,
    /// The lists each owner is in, by `OwnerId`, in creation order. An
    /// owner's view reads all of them, however many there are. The collector
    /// puts an owner in at most two, which is what keeps a view's merge cheap:
    /// a slot owner is in its declaration's slot list and is never a name
    /// candidate; a name candidate is inserted once, into one identifier
    /// entry and into either one signature entry or that identifier entry's
    /// complex candidates, and a `NameResolver` stores each entry's two lists
    /// at most once; every other owner is in none. `set_with_budget` checks
    /// the bound in debug builds, owner by owner as it records them, to
    /// catch a broken lifecycle; correctness
    /// does not rest on it. The table only grows, so its rows cost at most
    /// one step per owner over a whole collection.
    lists_of: Vec<Vec<ListId>>,
}

// Hand-written so the public `Facts` debug output shows each list's owners
// and no arena offset, as `opaque_id_debug!` does for ids.
impl std::fmt::Debug for OwnerLists {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_list()
            .entries(self.lists.iter().map(|list| &self.elements[list.clone()]))
            .finish()
    }
}

impl OwnerLists {
    #[cfg(test)]
    pub(super) fn set(&mut self, owners: &[OwnerId]) -> OwnerSet {
        infallible(self.set_with_budget(owners, &NoBudget))
    }

    /// One owner is held inline; any other count, zero included, appends a list.
    pub(super) fn set_with_budget<B: WorkBudget>(
        &mut self,
        owners: &[OwnerId],
        budget: &B,
    ) -> Result<OwnerSet, B::Error> {
        if let [owner] = owners {
            return Ok(OwnerSet::One(*owner));
        }
        Ok(OwnerSet::Many(self.append(owners, true, budget)?))
    }

    /// Appends a list of `owners`, of any length, with no bound on the
    /// lists an owner is in: only a test can put an owner in a third list.
    #[cfg(test)]
    pub(super) fn set_unchecked_for_tests(&mut self, owners: &[OwnerId]) -> OwnerSet {
        OwnerSet::Many(infallible(self.append(owners, false, &NoBudget)))
    }

    /// One step for each owner, and one for each membership row the table
    /// grows by: an owner far past the table's end costs a row per ordinal.
    /// The list grows with its owners, so an append the budget stops leaves
    /// a shorter list that each owner it holds records. When `bounded`, a
    /// debug build checks each owner's bound as it records the membership.
    fn append<B: WorkBudget>(
        &mut self,
        owners: &[OwnerId],
        bounded: bool,
        budget: &B,
    ) -> Result<ListId, B::Error> {
        let list = ListId(self.lists.len());
        let start = self.elements.len();
        self.lists.push(start..start);
        for &owner in owners {
            budget.step()?;
            while self.lists_of.len() <= owner.0 {
                budget.step()?;
                self.lists_of.push(Vec::new());
            }
            self.elements.push(owner);
            self.lists[list.0].end += 1;
            self.lists_of[owner.0].push(list);
            debug_assert!(
                !bounded || self.lists_of[owner.0].len() <= 2,
                "an owner is in more than two lists"
            );
        }
        Ok(list)
    }

    /// The lists `owner` is in, in creation order.
    pub(super) fn lists_of(&self, owner: OwnerId) -> &[ListId] {
        self.lists_of.get(owner.0).map_or(&[], Vec::as_slice)
    }

    pub(super) fn owners<'a>(&'a self, set: &'a OwnerSet) -> &'a [OwnerId] {
        match set {
            OwnerSet::One(owner) => std::slice::from_ref(owner),
            OwnerSet::Many(list) => &self.elements[self.lists[list.0].clone()],
        }
    }

    pub(super) fn is_empty(&self, set: OwnerSet) -> bool {
        match set {
            OwnerSet::One(_) => false,
            OwnerSet::Many(list) => self.lists[list.0].is_empty(),
        }
    }

    #[cfg(test)]
    pub(super) fn lists(&self) -> usize {
        self.lists.len()
    }

    #[cfg(test)]
    pub(super) fn elements(&self) -> usize {
        self.elements.len()
    }
}

/// The owners of one association: the owners of `first`, then those of
/// `second`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct AssociationOwners {
    sets: [Option<OwnerSet>; 2],
    count: usize,
}

impl AssociationOwners {
    pub(super) fn new(
        lists: &OwnerLists,
        first: Option<OwnerSet>,
        second: Option<OwnerSet>,
    ) -> Self {
        let sets = [first, second];
        let count = sets
            .iter()
            .flatten()
            .map(|set| lists.owners(set).len())
            .sum();
        Self { sets, count }
    }

    pub(super) fn count(&self) -> usize {
        self.count
    }

    pub(super) fn get(&self, lists: &OwnerLists, mut position: usize) -> Option<OwnerId> {
        for set in self.sets.iter().flatten() {
            let owners = lists.owners(set);
            if let Some(&owner) = owners.get(position) {
                return Some(owner);
            }
            position -= owners.len();
        }
        None
    }

    #[cfg(test)]
    pub(super) fn iter<'a>(&'a self, lists: &'a OwnerLists) -> impl Iterator<Item = OwnerId> + 'a {
        self.sets
            .iter()
            .flatten()
            .flat_map(|set| lists.owners(set).iter().copied())
    }

    pub(super) fn sets(&self) -> impl Iterator<Item = OwnerSet> + '_ {
        self.sets.iter().flatten().copied()
    }
}

/// The records that refer to each owner set, each recorded once on the set
/// it names: per list, by `ListId`, and per owner, by `OwnerId`, for a
/// single-owner set or a record filed on one owner directly. An owner's
/// records are those of its own vector and of the lists it is in.
pub(super) struct SetReferrers<T> {
    by_list: Vec<Vec<T>>,
    by_owner: Vec<Vec<T>>,
}

impl<T> Default for SetReferrers<T> {
    fn default() -> Self {
        Self {
            by_list: Vec::new(),
            by_owner: Vec::new(),
        }
    }
}

impl<T> SetReferrers<T> {
    /// Adds the empty vector of the owner created next.
    pub(super) fn add_owner(&mut self) {
        self.by_owner.push(Vec::new());
    }

    /// The records filed on `owner` itself, in recording order.
    pub(super) fn owner(&self, owner: OwnerId) -> &[T] {
        &self.by_owner[owner.0]
    }

    /// The records that refer to `list`, in recording order.
    pub(super) fn list(&self, list: ListId) -> &[T] {
        self.by_list.get(list.0).map_or(&[], Vec::as_slice)
    }

    /// Files `referrer` on `owner` itself, whose row `add_owner` made.
    pub(super) fn push_on_owner(&mut self, owner: OwnerId, referrer: T) {
        self.by_owner[owner.0].push(referrer);
    }

    /// Files `referrer` on `set`. The list table starts empty and grows to
    /// the list a referrer first names, one step for each row it adds, so
    /// each list's row costs one step over a whole collection.
    pub(super) fn push<B: WorkBudget>(
        &mut self,
        set: OwnerSet,
        referrer: T,
        budget: &B,
    ) -> Result<(), B::Error> {
        match set {
            OwnerSet::One(owner) => self.push_on_owner(owner, referrer),
            OwnerSet::Many(list) => {
                while self.by_list.len() <= list.0 {
                    budget.step()?;
                    self.by_list.push(Vec::new());
                }
                self.by_list[list.0].push(referrer);
            }
        }
        Ok(())
    }

    /// The rows of the list table: one for each list id up to the highest
    /// that has had a referrer.
    #[cfg(test)]
    pub(super) fn list_rows(&self) -> usize {
        self.by_list.len()
    }

    /// Every recorded referrer, summed over all sets.
    #[cfg(test)]
    pub(super) fn entries(&self) -> usize {
        self.by_list
            .iter()
            .chain(&self.by_owner)
            .map(Vec::len)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordinals(lists: &OwnerLists, set: &OwnerSet) -> Vec<usize> {
        lists.owners(set).iter().map(|owner| owner.0).collect()
    }

    #[test]
    fn one_owner_is_held_inline_and_adds_no_list() {
        let mut lists = OwnerLists::default();
        let set = lists.set(&[OwnerId(7)]);
        assert!(matches!(set, OwnerSet::One(OwnerId(7))));
        assert_eq!(ordinals(&lists, &set), [7]);
        assert!(!lists.is_empty(set));
        assert_eq!((lists.lists(), lists.elements()), (0, 0));
    }

    #[test]
    fn zero_and_three_owners_each_add_one_list_in_order() {
        let mut lists = OwnerLists::default();
        let empty = lists.set(&[]);
        assert!(matches!(empty, OwnerSet::Many(_)));
        assert_eq!(ordinals(&lists, &empty), [0_usize; 0]);
        assert!(lists.is_empty(empty));
        assert_eq!((lists.lists(), lists.elements()), (1, 0));
        let three = lists.set(&[OwnerId(4), OwnerId(2), OwnerId(9)]);
        assert!(matches!(three, OwnerSet::Many(_)));
        assert_eq!(ordinals(&lists, &three), [4, 2, 9]);
        assert!(!lists.is_empty(three));
        assert_eq!((lists.lists(), lists.elements()), (2, 3));
        // The earlier list is unchanged by the later append.
        assert_eq!(ordinals(&lists, &empty), [0_usize; 0]);
    }

    #[test]
    fn equal_lists_are_stored_twice() {
        let mut lists = OwnerLists::default();
        let first = lists.set(&[OwnerId(1), OwnerId(2)]);
        let second = lists.set(&[OwnerId(1), OwnerId(2)]);
        assert_eq!(ordinals(&lists, &first), [1, 2]);
        assert_eq!(ordinals(&lists, &second), [1, 2]);
        assert_eq!((lists.lists(), lists.elements()), (2, 4));
    }

    #[test]
    fn each_owner_records_the_lists_it_is_in_in_creation_order() {
        let mut lists = OwnerLists::default();
        lists.set(&[OwnerId(3)]);
        let first = lists.set(&[OwnerId(1), OwnerId(3)]);
        lists.set(&[]);
        let second = lists.set(&[OwnerId(3), OwnerId(2)]);
        let ids = |owner| -> Vec<usize> {
            lists
                .lists_of(OwnerId(owner))
                .iter()
                .map(|list| list.0)
                .collect()
        };
        let (OwnerSet::Many(first), OwnerSet::Many(second)) = (first, second) else {
            panic!("two owners make a list");
        };
        // expected: an inline set and an empty list add no membership; owner 3
        // is in both lists, 1 in the first, 2 in the second, 0 and 4 in none.
        assert_eq!(ids(3), [first.0, second.0]);
        assert_eq!(ids(1), [first.0]);
        assert_eq!(ids(2), [second.0]);
        assert_eq!(ids(0), [0_usize; 0]);
        assert_eq!(ids(4), [0_usize; 0]);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "an owner is in more than two lists")]
    fn a_third_list_of_one_owner_is_refused_in_debug_builds() {
        let mut lists = OwnerLists::default();
        lists.set(&[OwnerId(0), OwnerId(1)]);
        lists.set(&[OwnerId(0), OwnerId(2)]);
        lists.set(&[OwnerId(0), OwnerId(3)]);
    }

    /// Builds `owners` under a collection budget, with a cancelled flag
    /// installed when `cancelled`: the answer and the polls it made.
    fn build_polling(
        lists: &mut OwnerLists,
        owners: &[OwnerId],
        cancelled: bool,
    ) -> (Result<OwnerSet, crate::documentation::SourceError>, usize) {
        use crate::documentation::budget::{CollectionBudget, polls};
        let flag = crate::cancel::ParseCancel::new();
        if cancelled {
            flag.cancel();
        }
        let before = polls::observed();
        let built = flag.run(|| lists.set_with_budget(owners, &CollectionBudget::default()));
        (built, polls::observed() - before)
    }

    #[test]
    fn a_long_list_observes_cancellation_while_it_records_memberships() {
        use crate::documentation::budget::STEP_INTERVAL;
        let mut lists = OwnerLists::default();
        let last = OwnerId(STEP_INTERVAL);
        // Rows for every owner below exist already, so only the owners of
        // the long list are charged.
        let earlier = lists.set(&[last, OwnerId(0)]);
        let owners: Vec<_> = (0..=STEP_INTERVAL).map(OwnerId).collect();
        let (built, polls) = build_polling(&mut lists, &owners, true);
        // expected: one step per owner, so the poll after STEP_INTERVAL steps
        // sees the flag before the last of the STEP_INTERVAL + 1 owners is
        // recorded.
        assert!(matches!(
            built,
            Err(crate::documentation::SourceError::Cancelled)
        ));
        assert_eq!(polls, 1);
        let OwnerSet::Many(earlier) = earlier else {
            panic!("two owners make a list");
        };
        assert_eq!(
            lists
                .lists_of(last)
                .iter()
                .map(|list| list.0)
                .collect::<Vec<_>>(),
            [earlier.0]
        );
    }

    #[test]
    fn growing_the_membership_table_is_charged_row_by_row() {
        use crate::documentation::budget::{STEP_INTERVAL, charges};
        let high = 4 * STEP_INTERVAL;
        let owners = [OwnerId(high), OwnerId(high + 1)];
        let before = charges().steps;
        let mut lists = OwnerLists::default();
        let (built, _) = build_polling(&mut lists, &owners, false);
        assert!(built.is_ok());
        // expected: one step for each of the two owners, and one for each row
        // the empty table grows by, high + 2 of them.
        assert_eq!(charges().steps - before, 2 + (high + 2));
        let mut lists = OwnerLists::default();
        let (built, polls) = build_polling(&mut lists, &owners, true);
        // expected: the first poll, after STEP_INTERVAL steps, falls inside
        // the growth for the first owner, which is then in no list.
        assert!(matches!(
            built,
            Err(crate::documentation::SourceError::Cancelled)
        ));
        assert_eq!(polls, 1);
        assert!(lists.lists_of(OwnerId(high)).is_empty());
    }

    /// The bound is checked where each owner's membership is recorded, so
    /// no pass over the owners runs after the last step is charged: one
    /// would read the whole list where no poll can stop it.
    #[cfg(debug_assertions)]
    #[test]
    fn an_owner_past_its_bound_is_refused_before_the_next_owner_is_charged() {
        use crate::documentation::budget::{CollectionBudget, charges};
        let mut lists = OwnerLists::default();
        lists.set(&[OwnerId(0), OwnerId(7)]);
        lists.set(&[OwnerId(0), OwnerId(7)]);
        let owners: Vec<_> = (0..8).map(OwnerId).collect();
        let before = charges().steps;
        let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            lists.set_with_budget(&owners, &CollectionBudget::default())
        }));
        let payload = refused.expect_err("a third list of owner 0 is refused");
        let message = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str));
        assert_eq!(message, Some("an owner is in more than two lists"));
        // expected: rows 0 to 7 exist, so owner 0 costs one step and its third
        // list is refused then; a check after the loop would come only after
        // all eight owners were charged.
        assert_eq!(charges().steps - before, 1);
    }

    /// Files `referrer` on list `list` of an empty table under a collection
    /// budget, with a cancelled flag installed when `cancelled`: the answer,
    /// the steps charged and the polls made.
    fn file_on_list<T>(
        referrers: &mut SetReferrers<T>,
        list: usize,
        referrer: T,
        cancelled: bool,
    ) -> (Result<(), crate::documentation::SourceError>, usize, usize) {
        use crate::documentation::budget::{CollectionBudget, charges, polls};
        let flag = crate::cancel::ParseCancel::new();
        if cancelled {
            flag.cancel();
        }
        let (steps, before) = (charges().steps, polls::observed());
        let filed = flag.run(|| {
            referrers.push(
                OwnerSet::Many(ListId(list)),
                referrer,
                &CollectionBudget::default(),
            )
        });
        (filed, charges().steps - steps, polls::observed() - before)
    }

    /// The first referrer of list `last`, past `last` lists with none, on a
    /// table of `T`: the steps and polls of the growth, and that a stop is
    /// observed inside it.
    fn referrer_table_growth<T>(referrer: impl Fn() -> T) {
        use crate::documentation::budget::STEP_INTERVAL;
        let last = 4 * STEP_INTERVAL;
        let mut referrers = SetReferrers::default();
        let (filed, steps, _) = file_on_list(&mut referrers, last, referrer(), false);
        assert!(filed.is_ok());
        // expected: one step for each of the last + 1 rows the empty table
        // grows by, and none for the referrer itself.
        assert_eq!(steps, last + 1);
        assert_eq!(referrers.list_rows(), last + 1);
        assert_eq!(referrers.list(ListId(last)).len(), 1);
        // expected: a referrer on a list whose row exists charges nothing.
        let (filed, steps, _) = file_on_list(&mut referrers, last, referrer(), false);
        assert!(filed.is_ok());
        assert_eq!((steps, referrers.list(ListId(last)).len()), (0, 2));
        let mut referrers = SetReferrers::default();
        let (filed, steps, polls) = file_on_list(&mut referrers, last, referrer(), true);
        // expected: the first poll, after STEP_INTERVAL steps, falls inside
        // the growth, which ends there without the referrer.
        assert!(matches!(
            filed,
            Err(crate::documentation::SourceError::Cancelled)
        ));
        assert_eq!((steps, polls), (STEP_INTERVAL, 1));
        assert_eq!(referrers.list_rows(), STEP_INTERVAL - 1);
        assert_eq!(referrers.entries(), 0);
    }

    #[test]
    fn growing_the_association_referrer_table_is_charged_row_by_row() {
        referrer_table_growth(|| crate::documentation::AssociationId(7));
    }

    #[test]
    fn growing_the_assessment_referrer_table_is_charged_row_by_row() {
        referrer_table_growth(|| crate::documentation::AssessmentId(7));
    }

    #[test]
    fn debug_lists_owners_without_arena_offsets() {
        let mut lists = OwnerLists::default();
        lists.set(&[OwnerId(5), OwnerId(6)]);
        lists.set(&[]);
        assert_eq!(format!("{lists:?}"), "[[OwnerId(..), OwnerId(..)], []]");
    }

    /// The owners at positions `0..=count` read with `get`; an absent owner
    /// reads as `usize::MAX`, so the last entry is `usize::MAX` when `count`
    /// is right.
    fn read_by_position(lists: &OwnerLists, owners: &AssociationOwners) -> Vec<usize> {
        (0..=owners.count())
            .map(|position| {
                owners
                    .get(lists, position)
                    .map_or(usize::MAX, |owner| owner.0)
            })
            .collect()
    }

    fn read_by_iter(lists: &OwnerLists, owners: &AssociationOwners) -> Vec<usize> {
        owners.iter(lists).map(|owner| owner.0).collect()
    }

    #[test]
    fn default_association_owners_are_empty() {
        let lists = OwnerLists::default();
        let owners = AssociationOwners::default();
        assert_eq!(owners.count(), 0);
        assert!(owners.get(&lists, 0).is_none());
        assert_eq!(read_by_iter(&lists, &owners), [0_usize; 0]);
    }

    #[test]
    fn one_set_is_read_in_order() {
        let mut lists = OwnerLists::default();
        let one = lists.set(&[OwnerId(7)]);
        let owners = AssociationOwners::new(&lists, Some(one), None);
        assert_eq!(owners.count(), 1);
        assert_eq!(read_by_position(&lists, &owners), [7, usize::MAX]);
        assert_eq!(read_by_iter(&lists, &owners), [7]);
        let many = lists.set(&[OwnerId(4), OwnerId(2), OwnerId(9)]);
        let owners = AssociationOwners::new(&lists, Some(many), None);
        assert_eq!(owners.count(), 3);
        assert_eq!(read_by_position(&lists, &owners), [4, 2, 9, usize::MAX]);
        assert_eq!(read_by_iter(&lists, &owners), [4, 2, 9]);
    }

    #[test]
    fn two_sets_read_the_first_then_the_second() {
        let mut lists = OwnerLists::default();
        let first = lists.set(&[OwnerId(3), OwnerId(1)]);
        let second = lists.set(&[OwnerId(8), OwnerId(5), OwnerId(6)]);
        let owners = AssociationOwners::new(&lists, Some(first), Some(second));
        assert_eq!(owners.count(), 5);
        // expected: positions 0 and 1 are the first set's, 2 to 4 the
        // second's, and position 5 is past the end.
        assert_eq!(owners.get(&lists, 1).map(|owner| owner.0), Some(1));
        assert_eq!(owners.get(&lists, 2).map(|owner| owner.0), Some(8));
        assert!(owners.get(&lists, 5).is_none());
        assert_eq!(
            read_by_position(&lists, &owners),
            [3, 1, 8, 5, 6, usize::MAX]
        );
        assert_eq!(read_by_iter(&lists, &owners), [3, 1, 8, 5, 6]);
        let inline = AssociationOwners::new(&lists, Some(OwnerSet::One(OwnerId(0))), Some(first));
        assert_eq!(inline.count(), 3);
        assert_eq!(read_by_position(&lists, &inline), [0, 3, 1, usize::MAX]);
        assert_eq!(read_by_iter(&lists, &inline), [0, 3, 1]);
    }

    #[test]
    fn an_absent_first_set_reads_the_second_alone() {
        let mut lists = OwnerLists::default();
        let second = lists.set(&[OwnerId(2), OwnerId(4)]);
        let owners = AssociationOwners::new(&lists, None, Some(second));
        assert_eq!(owners.count(), 2);
        assert_eq!(read_by_position(&lists, &owners), [2, 4, usize::MAX]);
        assert_eq!(read_by_iter(&lists, &owners), [2, 4]);
        let empty = lists.set(&[]);
        let owners = AssociationOwners::new(&lists, Some(empty), Some(second));
        assert_eq!(owners.count(), 2);
        assert_eq!(read_by_position(&lists, &owners), [2, 4, usize::MAX]);
        assert_eq!(read_by_iter(&lists, &owners), [2, 4]);
    }
}
