//! One forward pass over the statements of a `defmodule … do … end` body.
//! It reads the tree and the source and writes nothing to the index.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::ops::Range;

use super::super::*;
use super::syntax::{
    Attribute, CallbackKey, Gap, Kind, Word, at_operator, attribute, callback, definition, kind,
    plain, same, word,
};

pub(super) struct Carrier {
    pub(super) node: NodeId,
    // The bytes between the quotes of a plain string value.
    pub(super) text: Option<Range<usize>>,
}

// The clauses of one kind, name and source-written arity, in source order.
pub(super) struct Group {
    pub(super) kind: Kind,
    name: Range<usize>,
    pub(super) clauses: Vec<NodeId>,
    pub(super) carriers: Vec<Carrier>,
    // The clause that took the first attribute.
    pub(super) binding: Option<NodeId>,
    // Excluded bytes separate an attribute from the clause that takes it.
    pub(super) has_excluded_gap: bool,
}

#[derive(Default)]
pub(super) struct Reading {
    pub(super) groups: Vec<Group>,
    pub(super) moduledocs: Vec<Carrier>,
    // Documentation attributes that no owner this adapter recognizes takes.
    pub(super) unowned: Vec<Carrier>,
    // Documentation attributes that hold a syntax error or are joined to the
    // statement before them.
    pub(super) recovered: Vec<NodeId>,
    // Definitions that are not read.
    pub(super) pending: Vec<NodeId>,
}

enum Reads {
    Sets(Attribute),
    Defines(Kind),
    Unread,
    Other,
}

struct Reader<'i, 's, B> {
    index: &'i DocumentationIndex<'s>,
    budget: &'i B,
    by_key: HashMap<(Kind, usize, u64), Vec<usize>>,
    // The names of the callbacks declared so far, by whether each is a macro
    // callback, its arity and the hash of its name.
    callbacks: HashMap<(bool, usize, u64), Vec<Range<usize>>>,
    hasher: RandomState,
    // The `@doc` attributes that wait for a definition, and whether
    // excluded bytes lie behind the first of them.
    run: Vec<Carrier>,
    run_has_excluded_gap: bool,
    found: Reading,
}

// `gaps` says how each child of the body stands to the statement before it.
pub(super) fn read<B: WorkBudget<Error = SourceError>>(
    index: &DocumentationIndex<'_>,
    body: NodeId,
    gaps: &[Option<Gap>],
    budget: &B,
) -> Result<Reading, SourceError> {
    let mut reader = Reader {
        index,
        budget,
        by_key: HashMap::new(),
        callbacks: HashMap::new(),
        hasher: RandomState::new(),
        run: Vec::new(),
        run_has_excluded_gap: false,
        found: Reading::default(),
    };
    for (at, &child) in index.canonical.children_of(body).iter().enumerate() {
        budget.step()?;
        reader.child(child, gaps.get(at).copied().flatten())?;
    }
    reader.release();
    Ok(reader.found)
}

impl<B: WorkBudget<Error = SourceError>> Reader<'_, '_, B> {
    fn child(&mut self, child: NodeId, gap: Option<Gap>) -> Result<(), SourceError> {
        let statement = self.index.canonical.node(child);
        let recovered = statement.is_error() || statement.is_missing();
        if (statement.kind() == "comment" || !statement.is_named()) && !recovered {
            // A comment, `do`, `end` or `;`.
            return Ok(());
        }
        // Excluded bytes before the statement bar an attribute that waits.
        self.run_has_excluded_gap |= gap == Some(Gap::Excluded) && !self.run.is_empty();
        let included = !recovered
            && self
                .index
                .source
                .covers_with_budget(statement.byte_range(), self.budget)?;
        let reads = if included {
            self.reads(child)?
        } else {
            Reads::Other
        };
        self.apply(
            child,
            reads,
            included && gap != Some(Gap::Joined) && !statement.has_error(),
        )
    }

    fn reads(&self, child: NodeId) -> Result<Reads, SourceError> {
        let canonical = &self.index.canonical;
        if at_operator(canonical, child, self.budget)? {
            let sets = attribute(self.index, child, self.budget)?;
            return Ok(Reads::Sets(sets));
        }
        let word = if kind(canonical, child) == "call" {
            word(self.index, child, self.budget)?
        } else {
            Word::Other
        };
        Ok(match word {
            Word::Definition(kind) => Reads::Defines(kind),
            Word::Unread => Reads::Unread,
            _ => Reads::Other,
        })
    }

    fn apply(&mut self, child: NodeId, reads: Reads, sound: bool) -> Result<(), SourceError> {
        let carrier = |text| Carrier { node: child, text };
        match (reads, sound) {
            (Reads::Sets(Attribute::Doc), true) => {
                let text = self.plain(child)?;
                self.run.push(carrier(text));
            }
            (Reads::Sets(Attribute::Moduledoc), true) => {
                let text = self.plain(child)?;
                self.found.moduledocs.push(carrier(text));
            }
            (Reads::Sets(Attribute::Typedoc), true) => self.found.unowned.push(carrier(None)),
            // Any other attribute is read past.
            (Reads::Sets(Attribute::Other), true) => {}
            // A later clause of a callback is read past too.
            (Reads::Sets(Attribute::Callback), true) => {
                if self.first_callback(child)? {
                    self.release();
                }
            }
            (Reads::Defines(kind), true) => return self.define(child, kind),
            (Reads::Sets(Attribute::Doc | Attribute::Moduledoc | Attribute::Typedoc), false) => {
                self.found.recovered.push(child);
                self.release();
            }
            (Reads::Defines(_), false) | (Reads::Unread, _) => {
                self.found.pending.push(child);
                self.release();
            }
            // Any other statement ends the run without an owner.
            _ => self.release(),
        }
        Ok(())
    }

    fn plain(&self, statement: NodeId) -> Result<Option<Range<usize>>, SourceError> {
        plain(&self.index.canonical, statement, self.budget)
    }

    fn release(&mut self) {
        self.found.unowned.append(&mut self.run);
        self.run_has_excluded_gap = false;
    }

    fn define(&mut self, child: NodeId, kind: Kind) -> Result<(), SourceError> {
        let key = definition(self.index, child, self.budget)?;
        let Some((name, arity)) = key else {
            self.found.pending.push(child);
            self.release();
            return Ok(());
        };
        let group = self.group(kind, name, arity)?;
        let group = &mut self.found.groups[group];
        group.clauses.push(child);
        if !self.run.is_empty() {
            group.binding.get_or_insert(child);
            group.has_excluded_gap |= self.run_has_excluded_gap;
            group.carriers.append(&mut self.run);
            self.run_has_excluded_gap = false;
        }
        Ok(())
    }

    // Whether `child` takes the waiting `@doc`: the compiler stores it for
    // the first clause of a callback kind, name and arity only ("store doc
    // only once in case callback has multiple clauses", kernel/typespec.ex).
    // A clause whose key this adapter cannot read takes it too.
    fn first_callback(&mut self, child: NodeId) -> Result<bool, SourceError> {
        match callback(self.index, child, self.budget)? {
            Some(key) => self.new_callback(key),
            None => Ok(true),
        }
    }

    // Whether no callback of the same kind, name and arity came before. A
    // new one is recorded.
    fn new_callback(&mut self, key: CallbackKey) -> Result<bool, SourceError> {
        let hash = self.hashed(key.name.clone())?;
        let bucket = self
            .callbacks
            .entry((key.macro_callback, key.arity, hash))
            .or_default();
        let (source, budget, name) = (self.index.source.bytes(), self.budget, key.name);
        let known = find_or_insert(bucket, name.clone(), budget, |known| {
            same(source, known.clone(), name.clone(), budget)
        })?;
        Ok(known.is_none())
    }

    // The hash of a name's bytes, charged one byte each. It only finds the
    // candidates a name is compared with.
    fn hashed(&self, name: Range<usize>) -> Result<u64, SourceError> {
        let mut hash = self.hasher.build_hasher();
        for &byte in &self.index.source.bytes()[name] {
            self.budget.bytes(1)?;
            hash.write_u8(byte);
        }
        Ok(hash.finish())
    }

    // The group of the same kind, name and arity, or a new one.
    fn group(
        &mut self,
        kind: Kind,
        name: Range<usize>,
        arity: usize,
    ) -> Result<usize, SourceError> {
        let hash = self.hashed(name.clone())?;
        let bucket = self.by_key.entry((kind, arity, hash)).or_default();
        let (source, budget, groups) = (self.index.source.bytes(), self.budget, &self.found.groups);
        let known = find_or_insert(bucket, groups.len(), budget, |&group| {
            same(source, groups[group].name.clone(), name.clone(), budget)
        })?;
        if let Some(group) = known {
            return Ok(group);
        }
        self.found.groups.push(Group {
            kind,
            name,
            clauses: Vec::new(),
            carriers: Vec::new(),
            binding: None,
            has_excluded_gap: false,
        });
        Ok(self.found.groups.len() - 1)
    }
}

// The entry of a hash bucket that `same` finds, one step per entry compared;
// without one, `new` is pushed and `None` is the answer.
fn find_or_insert<T: Clone, B: WorkBudget<Error = SourceError>>(
    bucket: &mut Vec<T>,
    new: T,
    budget: &B,
    same: impl Fn(&T) -> Result<bool, SourceError>,
) -> Result<Option<T>, SourceError> {
    for known in bucket.iter() {
        budget.step()?;
        if same(known)? {
            return Ok(Some(known.clone()));
        }
    }
    bucket.push(new);
    Ok(None)
}
