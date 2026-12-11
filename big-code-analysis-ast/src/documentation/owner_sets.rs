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
        let start = self.elements.len();
        self.elements.extend_from_slice(owners);
        self.lists.push(start..self.elements.len());
        OwnerSet::Many(ListId(self.lists.len() - 1))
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

    pub(super) fn iter<'a>(&'a self, lists: &'a OwnerLists) -> impl Iterator<Item = OwnerId> + 'a {
        self.sets
            .iter()
            .flatten()
            .flat_map(|set| lists.owners(set).iter().copied())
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
