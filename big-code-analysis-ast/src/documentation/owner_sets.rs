//! Owner lists stored once in one arena, and the copyable sets that name them.

use std::ops::Range;

use super::OwnerId;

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
    /// at most once; every other owner is in none. `set` checks the bound in
    /// debug builds to catch a broken lifecycle; correctness does not rest on
    /// it.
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
    /// One owner is held inline; any other count, zero included, appends a list.
    pub(super) fn set(&mut self, owners: &[OwnerId]) -> OwnerSet {
        if let [owner] = owners {
            return OwnerSet::One(*owner);
        }
        let list = self.append(owners);
        debug_assert!(
            owners.iter().all(|owner| self.lists_of(*owner).len() <= 2),
            "an owner is in more than two lists"
        );
        OwnerSet::Many(list)
    }

    /// Appends a list of `owners`, of any length, with no bound on the
    /// lists an owner is in: only a test can put an owner in a third list.
    #[cfg(test)]
    pub(super) fn set_unchecked_for_tests(&mut self, owners: &[OwnerId]) -> OwnerSet {
        OwnerSet::Many(self.append(owners))
    }

    fn append(&mut self, owners: &[OwnerId]) -> ListId {
        let list = ListId(self.lists.len());
        let start = self.elements.len();
        self.elements.extend_from_slice(owners);
        self.lists.push(start..self.elements.len());
        for owner in owners {
            if self.lists_of.len() <= owner.0 {
                self.lists_of.resize_with(owner.0 + 1, Vec::new);
            }
            self.lists_of[owner.0].push(list);
        }
        list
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

    pub(super) fn push(&mut self, set: OwnerSet, referrer: T) {
        match set {
            OwnerSet::One(owner) => self.by_owner[owner.0].push(referrer),
            OwnerSet::Many(list) => {
                if self.by_list.len() <= list.0 {
                    self.by_list.resize_with(list.0 + 1, Vec::new);
                }
                self.by_list[list.0].push(referrer);
            }
        }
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
