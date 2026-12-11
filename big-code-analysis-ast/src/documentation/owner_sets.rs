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
}
