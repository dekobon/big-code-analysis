//! Bounded same-file exact structural names and signatures.
//!
//! Keys are hashed and compared byte by byte as they are built, and keep
//! the lexical token boundaries of the spelling. An entry is keyed by the
//! canonical scope of its declaration, and equal spellings in one scope
//! share it. A candidate whose header the narrow grammar cannot key is
//! complex: a name reference that reaches one stays pending. So does one
//! that reaches a declaration with no owner to list, such as a function
//! among several declarators, which counts as one more candidate.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher, RandomState};

use super::budget::WorkBudget;
use super::canonical::NodeId;
use super::owner_sets::{OwnerLists, OwnerSet};
use super::qualifications::QualificationSet;
use super::{OwnerId, UnresolvedReason};

#[cfg(test)]
mod budget_tests;
mod grammar;
#[cfg(test)]
mod miss_tests;
mod tokens;

/// The name index while candidates are inserted. Resolution needs a
/// [`NameResolver`], which takes the index whole.
#[derive(Default)]
pub(super) struct Names {
    identifiers: HashMap<(NodeId, u64), Vec<NameEntry>>,
    signatures: HashMap<(NodeId, u64), Vec<NameEntry>>,
    candidates: Vec<NamedOwner>,
    hasher: RandomState,
}

/// The name index after its last insertion. It accepts no candidate, so a
/// set an entry caches on its first resolution stays that entry's set.
pub(super) struct NameResolver {
    names: Names,
    /// Whether a resolution returned each candidate, by `CandidateId`. Set
    /// when an entry's set is built, which is the only time its candidates
    /// are read.
    reached: Vec<bool>,
}

struct NameEntry {
    spelling: Vec<u8>,
    owners: Vec<CandidateId>,
    complex: Vec<CandidateId>,
    /// Declarations of the name that have no owner to list: each counts as
    /// a complex candidate, so a reference that reaches the entry stays
    /// pending and is not unique.
    unowned: usize,
    /// The set of `owners`, built by the first resolution that reads it.
    owner_set: Option<StoredSet>,
    /// The set of `complex`, built by the first resolution that reads it.
    complex_set: Option<StoredSet>,
}

/// A candidate set an entry stored, with the qualification headline of its
/// candidate when it has exactly one, so a later resolution reads neither.
#[derive(Clone, Copy)]
struct StoredSet {
    set: OwnerSet,
    headline: Option<UnresolvedReason>,
}

#[derive(Clone, Copy)]
struct CandidateId(usize);

#[derive(Clone, Copy)]
pub(super) struct NamedOwner {
    pub(super) owner: OwnerId,
    pub(super) qualification: QualificationSet,
}

pub(super) struct NameResolution {
    /// The stored set of the first owners.
    pub(super) first: Option<OwnerSet>,
    /// The stored set of the owners after them.
    pub(super) second: Option<OwnerSet>,
    pub(super) reason: Option<UnresolvedReason>,
    pub(super) pending: bool,
}

impl NameResolution {
    /// The owners of `first`, then those of `second`.
    #[cfg(test)]
    fn owner_ids(&self, lists: &OwnerLists) -> Vec<OwnerId> {
        [self.first, self.second]
            .iter()
            .flatten()
            .flat_map(|set| lists.owners(set).iter().copied())
            .collect()
    }

    /// A reference the narrow grammar cannot read: no owner and no reason.
    fn pending() -> Self {
        Self {
            first: None,
            second: None,
            reason: None,
            pending: true,
        }
    }
}

crate::observation::counter!(name_bytes, cfg(any(test, feature = "test-support")));
crate::observation::counter!(name_candidates, cfg(any(test, feature = "test-support")));
crate::observation::counter!(key_bytes_stored, cfg(any(test, feature = "test-support")));

fn key<B: WorkBudget>(
    bytes: &[u8],
    hasher: &RandomState,
    budget: &B,
) -> Result<(u64, Vec<u8>), B::Error> {
    super::budget::in_phase(budget, super::budget::WorkPhase::Names, || {
        let Some(tokens) = tokens::tokens(bytes, budget)? else {
            return Ok((0, Vec::new()));
        };
        emit_key(&tokens, hasher, budget)
    })
}

/// The key of a reference or a signature the grammar has read, from its key
/// tokens, so both sides of a match are keyed alike.
fn reference_key<B: WorkBudget>(
    reference: &tokens::Reference<'_>,
    hasher: &RandomState,
    budget: &B,
) -> Result<(u64, Vec<u8>), B::Error> {
    super::budget::in_phase(budget, super::budget::WorkPhase::Names, || {
        emit_key(&reference.key, hasher, budget)
    })
}

fn emit_key<B: WorkBudget>(
    tokens: &[&[u8]],
    hasher: &RandomState,
    budget: &B,
) -> Result<(u64, Vec<u8>), B::Error> {
    let mut hash = hasher.build_hasher();
    let mut key = Vec::new();
    for (position, token) in tokens.iter().enumerate() {
        budget.step()?;
        if position != 0 {
            charge(2, budget)?;
            hash.write_u8(0);
            key.push(0);
        }
        for &byte in *token {
            charge(2, budget)?;
            hash.write_u8(byte);
            key.push(byte);
        }
    }
    Ok((hash.finish(), key))
}

fn charge<B: WorkBudget>(count: usize, budget: &B) -> Result<(), B::Error> {
    budget.bytes(count)?;
    name_bytes::record_n(count);
    Ok(())
}

fn same_spelling<B: WorkBudget>(left: &[u8], right: &[u8], budget: &B) -> Result<bool, B::Error> {
    name_candidates::record();
    if left.len() != right.len() {
        return Ok(false);
    }
    for (left, right) in left.iter().zip(right) {
        charge(1, budget)?;
        if left != right {
            return Ok(false);
        }
    }
    Ok(true)
}

fn insert_entry<B: WorkBudget>(
    bucket: &mut Vec<NameEntry>,
    spelling: Vec<u8>,
    owner: CandidateId,
    complex: bool,
    budget: &B,
) -> Result<(), B::Error> {
    let at = entry_at(bucket, spelling, budget)?;
    let entry = &mut bucket[at];
    entry.owners.push(owner);
    if complex {
        entry.complex.push(owner);
    }
    Ok(())
}

/// Where `spelling`'s entry stands in `bucket`, added without a candidate
/// when there is none.
fn entry_at<B: WorkBudget>(
    bucket: &mut Vec<NameEntry>,
    spelling: Vec<u8>,
    budget: &B,
) -> Result<usize, B::Error> {
    for (at, entry) in bucket.iter().enumerate() {
        budget.step()?;
        if same_spelling(&entry.spelling, &spelling, budget)? {
            return Ok(at);
        }
    }
    for _ in &spelling {
        budget.bytes(1)?;
    }
    key_bytes_stored::record_n(spelling.len());
    bucket.push(NameEntry {
        spelling,
        owners: Vec::new(),
        complex: Vec::new(),
        unowned: 0,
        owner_set: None,
        complex_set: None,
    });
    Ok(bucket.len() - 1)
}

fn lookup<'a, B: WorkBudget>(
    bucket: Option<&'a mut Vec<NameEntry>>,
    key: &[u8],
    budget: &B,
) -> Result<Option<&'a mut NameEntry>, B::Error> {
    for entry in bucket.into_iter().flatten() {
        budget.step()?;
        if same_spelling(&entry.spelling, key, budget)? {
            return Ok(Some(entry));
        }
    }
    Ok(None)
}

/// Returns the cached candidate set, building it and marking its candidates
/// reached on first resolution.
///
/// The set is that of the candidates `ids`: `cached`, or else the set built
/// and cached now. Only the build reads the candidates, one step each. No
/// candidate gives no set.
fn resolve_candidate_set<B: WorkBudget>(
    candidates: &[NamedOwner],
    reached: &mut [bool],
    ids: &[CandidateId],
    cached: &mut Option<StoredSet>,
    lists: &mut OwnerLists,
    budget: &B,
) -> Result<Option<StoredSet>, B::Error> {
    // bca: suppress(nargs) -- one entry's candidate list and cached set, borrowed apart from `Names`, the reached flags, the arena and the budget.
    if cached.is_some() || ids.is_empty() {
        return Ok(*cached);
    }
    let mut built = Vec::new();
    for &id in ids {
        budget.step()?;
        reached[id.0] = true;
        built.push(candidates[id.0].owner);
    }
    let headline = match ids {
        [id] => candidates[id.0].qualification.headline(),
        _ => None,
    };
    *cached = Some(StoredSet {
        set: lists.set_with_budget(&built, budget)?,
        headline,
    });
    Ok(*cached)
}

impl Names {
    #[cfg(test)]
    pub(super) fn insert<B: WorkBudget>(
        &mut self,
        name: &[u8],
        signature: &[u8],
        owner: OwnerId,
        budget: &B,
    ) -> Result<(), B::Error> {
        self.insert_candidate(
            name,
            Some(signature),
            NodeId(0),
            NamedOwner {
                owner,
                qualification: QualificationSet::default(),
            },
            budget,
        )
    }

    pub(super) fn insert_candidate<B: WorkBudget>(
        &mut self,
        name: &[u8],
        signature: Option<&[u8]>,
        scope: NodeId,
        owner: NamedOwner,
        budget: &B,
    ) -> Result<(), B::Error> {
        let (hash, name) = key(name, &self.hasher, budget)?;
        let signature = if let Some(signature) = signature
            && let Some(tokens) = tokens::tokens(signature, budget)?
            && tokens.len() > 1
            && let Some(reference) = tokens::reference(&tokens, budget)?
        {
            Some(reference_key(&reference, &self.hasher, budget)?)
        } else {
            None
        };
        let id = CandidateId(self.candidates.len());
        self.candidates.push(owner);
        insert_entry(
            self.identifiers.entry((scope, hash)).or_default(),
            name,
            id,
            signature.is_none(),
            budget,
        )?;
        if let Some((hash, spelling)) = signature {
            insert_entry(
                self.signatures.entry((scope, hash)).or_default(),
                spelling,
                id,
                false,
                budget,
            )?;
        }
        Ok(())
    }

    /// Records a declaration of `name` in `scope` that has no owner to
    /// list. A reference to the name counts it as a complex candidate.
    pub(super) fn insert_unowned<B: WorkBudget>(
        &mut self,
        name: &[u8],
        scope: NodeId,
        budget: &B,
    ) -> Result<(), B::Error> {
        let (hash, name) = key(name, &self.hasher, budget)?;
        let bucket = self.identifiers.entry((scope, hash)).or_default();
        let at = entry_at(bucket, name, budget)?;
        bucket[at].unowned += 1;
        Ok(())
    }

    /// Ends insertion: the index can only resolve from now on.
    pub(super) fn into_resolver(self) -> NameResolver {
        let reached = vec![false; self.candidates.len()];
        NameResolver {
            names: self,
            reached,
        }
    }
}

impl NameResolver {
    #[cfg(test)]
    pub(super) fn resolve<B: WorkBudget>(
        &mut self,
        reference: &[u8],
        lists: &mut OwnerLists,
        budget: &B,
    ) -> Result<(Vec<OwnerId>, Option<UnresolvedReason>), B::Error> {
        let result = self.resolve_in(reference, NodeId(0), lists, budget)?;
        Ok((result.owner_ids(lists), result.reason))
    }

    /// Every inserted candidate, in insertion order, with whether a
    /// resolution returned it.
    pub(super) fn candidates(&self) -> impl Iterator<Item = (NamedOwner, bool)> + '_ {
        self.names
            .candidates
            .iter()
            .copied()
            .zip(self.reached.iter().copied())
    }

    /// Resolves `reference` in `scope`. The candidate sets of the entries it
    /// reads are stored in `lists` by the first resolution and shared by the
    /// later ones.
    pub(super) fn resolve_in<B: WorkBudget>(
        &mut self,
        reference: &[u8],
        scope: NodeId,
        lists: &mut OwnerLists,
        budget: &B,
    ) -> Result<NameResolution, B::Error> {
        let Self { names, reached } = self;
        let Some(tokens) = tokens::tokens(reference, budget)? else {
            return Ok(NameResolution::pending());
        };
        let Some(read) = tokens::reference(&tokens, budget)? else {
            return Ok(NameResolution::pending());
        };
        let (hash, spelling) = reference_key(&read, &names.hasher, budget)?;
        let signatures = tokens.len() > 1;
        let index = if signatures {
            &mut names.signatures
        } else {
            &mut names.identifiers
        };
        let mut first = None;
        let mut second = None;
        let mut pending = false;
        let mut unowned = 0;
        if let Some(entry) = lookup(index.get_mut(&(scope, hash)), &spelling, budget)? {
            if !signatures {
                pending = !entry.complex.is_empty();
                unowned = entry.unowned;
            }
            first = resolve_candidate_set(
                &names.candidates,
                reached,
                &entry.owners,
                &mut entry.owner_set,
                lists,
                budget,
            )?;
        }
        if signatures {
            let (name_hash, name_key) = key(read.name, &names.hasher, budget)?;
            if let Some(entry) = lookup(
                names.identifiers.get_mut(&(scope, name_hash)),
                &name_key,
                budget,
            )? {
                pending = !entry.complex.is_empty();
                unowned = entry.unowned;
                second = resolve_candidate_set(
                    &names.candidates,
                    reached,
                    &entry.complex,
                    &mut entry.complex_set,
                    lists,
                    budget,
                )?;
            }
        }
        let count: usize = [first, second]
            .iter()
            .flatten()
            .map(|stored| lists.owners(&stored.set).len())
            .sum::<usize>()
            + unowned;
        let reason = match count {
            0 => Some(UnresolvedReason::NoMatchingTarget),
            // A set is stored only for a candidate, so the one owner is the
            // one candidate of whichever set is present; a lone unowned
            // declaration has neither, and stays pending.
            1 => first.or(second).and_then(|stored| stored.headline),
            _ => Some(UnresolvedReason::Ambiguous),
        };
        Ok(NameResolution {
            first: first.map(|stored| stored.set),
            second: second.map(|stored| stored.set),
            reason,
            pending: pending || unowned != 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documentation::budget::NoBudget;

    #[test]
    fn duplicate_names_share_spelling_and_query_compares_once() {
        let mut names = Names::default();
        let name = b"a".repeat(4096);
        for ordinal in 0..128 {
            names
                .insert(&name, &name, OwnerId(ordinal), &NoBudget)
                .unwrap();
        }
        assert_eq!(names.identifiers.values().map(Vec::len).sum::<usize>(), 1);
        let entry = &names.identifiers.values().next().unwrap()[0];
        assert_eq!(entry.spelling.len(), 4096);
        assert_eq!(entry.owners.len(), 128);
        let before = name_candidates::observed();
        let (owners, reason) = names
            .into_resolver()
            .resolve(&name, &mut OwnerLists::default(), &NoBudget)
            .unwrap();
        assert_eq!(reason, Some(UnresolvedReason::Ambiguous));
        assert_eq!(owners.len(), 128);
        assert_eq!(name_candidates::observed() - before, 1);
    }

    #[test]
    fn hash_collision_does_not_substitute_another_name() {
        let mut names = Names::default();
        let (hash, _) = key(b"f", &names.hasher, &NoBudget).unwrap();
        names.candidates = vec![
            NamedOwner {
                owner: OwnerId(0),
                qualification: QualificationSet::default(),
            },
            NamedOwner {
                owner: OwnerId(1),
                qualification: QualificationSet::default(),
            },
        ];
        names.identifiers.insert(
            (NodeId(0), hash),
            vec![
                NameEntry {
                    spelling: b"g".to_vec(),
                    owners: vec![CandidateId(0)],
                    complex: Vec::new(),
                    unowned: 0,
                    owner_set: None,
                    complex_set: None,
                },
                NameEntry {
                    spelling: b"f".to_vec(),
                    owners: vec![CandidateId(1)],
                    complex: Vec::new(),
                    unowned: 0,
                    owner_set: None,
                    complex_set: None,
                },
            ],
        );
        let before = name_candidates::observed();
        let (owners, reason) = names
            .into_resolver()
            .resolve(b"f", &mut OwnerLists::default(), &NoBudget)
            .unwrap();
        assert_eq!(reason, None);
        assert_eq!(owners.iter().map(|owner| owner.0).collect::<Vec<_>>(), [1]);
        assert_eq!(name_candidates::observed() - before, 2);
    }

    fn set_ordinals(lists: &OwnerLists, set: Option<OwnerSet>) -> Vec<usize> {
        set.map_or_else(Vec::new, |set| {
            lists.owners(&set).iter().map(|owner| owner.0).collect()
        })
    }

    /// Whether both sets name one stored list: the same arena slice, not
    /// equal contents.
    fn same_list(lists: &OwnerLists, left: Option<OwnerSet>, right: Option<OwnerSet>) -> bool {
        match (left, right) {
            (Some(left @ OwnerSet::Many(_)), Some(right @ OwnerSet::Many(_))) => {
                std::ptr::eq(lists.owners(&left), lists.owners(&right))
            }
            _ => false,
        }
    }

    #[test]
    fn two_resolutions_of_one_name_share_one_stored_set() {
        let mut names = Names::default();
        let mut lists = OwnerLists::default();
        for ordinal in [4, 2, 7] {
            names
                .insert(b"f", b"f", OwnerId(ordinal), &NoBudget)
                .unwrap();
        }
        let mut resolver = names.into_resolver();
        let first = resolver
            .resolve_in(b"f", NodeId(0), &mut lists, &NoBudget)
            .unwrap();
        // expected: the three candidates are one list, stored once.
        assert_eq!((lists.lists(), lists.elements()), (1, 3));
        let second = resolver
            .resolve_in(b"f", NodeId(0), &mut lists, &NoBudget)
            .unwrap();
        assert_eq!((lists.lists(), lists.elements()), (1, 3));
        assert!(same_list(&lists, first.first, second.first));
        assert_eq!(set_ordinals(&lists, second.first), [4, 2, 7]);
        assert!(first.second.is_none() && second.second.is_none());
        assert_eq!(
            second
                .owner_ids(&lists)
                .iter()
                .map(|owner| owner.0)
                .collect::<Vec<_>>(),
            [4, 2, 7]
        );
    }

    #[test]
    fn a_signature_reference_shares_its_exact_and_complex_sets() {
        let mut names = Names::default();
        let mut lists = OwnerLists::default();
        for (ordinal, signature) in [
            (0, "int f(int x)"),
            (1, "int f(int values[2])"),
            (2, "int f(int x)"),
            (3, "int f(int values[2])"),
        ] {
            names
                .insert(b"f", signature.as_bytes(), OwnerId(ordinal), &NoBudget)
                .unwrap();
        }
        let mut resolver = names.into_resolver();
        let first = resolver
            .resolve_in(b"int f(int x)", NodeId(0), &mut lists, &NoBudget)
            .unwrap();
        // expected: owners 0 and 2 match the signature exactly, and 1 and 3
        // are the plain name's complex candidates: two lists of two.
        assert_eq!((lists.lists(), lists.elements()), (2, 4));
        assert_eq!(set_ordinals(&lists, first.first), [0, 2]);
        assert_eq!(set_ordinals(&lists, first.second), [1, 3]);
        let second = resolver
            .resolve_in(b"int f(int x)", NodeId(0), &mut lists, &NoBudget)
            .unwrap();
        assert_eq!((lists.lists(), lists.elements()), (2, 4));
        assert!(same_list(&lists, first.first, second.first));
        assert!(same_list(&lists, first.second, second.second));
    }

    #[test]
    fn mixed_resolutions_of_one_name_store_each_list_once() {
        let mut names = Names::default();
        let mut lists = OwnerLists::default();
        for (ordinal, signature) in [
            (0, "int f(int x)"),
            (1, "int f(int values[2])"),
            (2, "int f(int x)"),
            (3, "int f(int values[2])"),
        ] {
            names
                .insert(b"f", signature.as_bytes(), OwnerId(ordinal), &NoBudget)
                .unwrap();
        }
        let mut resolver = names.into_resolver();
        let mut resolve = |reference: &[u8], lists: &mut OwnerLists| {
            resolver
                .resolve_in(reference, NodeId(0), lists, &NoBudget)
                .unwrap()
        };
        let plain = resolve(b"f", &mut lists);
        // expected: the plain name's four candidates are one list.
        assert_eq!((lists.lists(), lists.elements()), (1, 4));
        assert_eq!(set_ordinals(&lists, plain.first), [0, 1, 2, 3]);
        let signature = resolve(b"int f(int x)", &mut lists);
        // expected: the exact matches 0 and 2 and the complex candidates 1
        // and 3 add one list of two each.
        assert_eq!((lists.lists(), lists.elements()), (3, 8));
        assert_eq!(set_ordinals(&lists, signature.first), [0, 2]);
        assert_eq!(set_ordinals(&lists, signature.second), [1, 3]);
        // expected: later resolutions of either kind, in mixed order, read
        // the stored lists and add none.
        for (reference, earlier) in [
            (b"f".as_slice(), &plain),
            (b"int f(int x)", &signature),
            (b"int f(int x)", &signature),
            (b"f", &plain),
        ] {
            let again = resolve(reference, &mut lists);
            assert_eq!((lists.lists(), lists.elements()), (3, 8));
            assert!(same_list(&lists, earlier.first, again.first));
            if earlier.second.is_some() {
                assert!(same_list(&lists, earlier.second, again.second));
            }
        }
    }

    #[test]
    fn a_missing_name_and_one_candidate_store_no_list() {
        let mut lists = OwnerLists::default();
        let missing = Names::default()
            .into_resolver()
            .resolve_in(b"f", NodeId(0), &mut lists, &NoBudget)
            .unwrap();
        assert!(missing.first.is_none() && missing.second.is_none());
        let mut names = Names::default();
        names.insert(b"f", b"f", OwnerId(3), &NoBudget).unwrap();
        let one = names
            .into_resolver()
            .resolve_in(b"f", NodeId(0), &mut lists, &NoBudget)
            .unwrap();
        assert!(matches!(one.first, Some(OwnerSet::One(OwnerId(3)))));
        assert_eq!((lists.lists(), lists.elements()), (0, 0));
    }
}
