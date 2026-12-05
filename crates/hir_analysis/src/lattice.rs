//! The states a dataflow analysis can hold.
//!
//! A state type is a join-semilattice: two states merge into the smallest
//! state that covers both. The solver merges states where control flow meets
//! and stops when no merge grows a state, so every analysis here ends.
//!
//! Domains are built from the small lattices in this module instead of being
//! written by hand. Constant propagation, for example, is
//! `Reachable<Vec<Flat<i64>>>`: no run gets here, or each register holds
//! nothing yet, one known value, or any value.
//!
//! The trait has no `PartialOrd` supertrait, for the reason rustc gives: the
//! standard types order lexically, not by inclusion, and the solver never
//! compares two states except for equality.

use std::fmt;
use std::marker::PhantomData;

use fixedbitset::FixedBitSet;
use la_arena::{Idx, RawIdx};

/// A state type that the solver can merge.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be a dataflow state",
    label = "this type has no `join`",
    note = "implement `JoinSemiLattice::join`: merge `other` into `self` and return `true` if `self` grew"
)]
pub trait JoinSemiLattice: Eq {
    /// Merges `other` into `self`, and returns whether `self` changed.
    #[must_use = "the solver revisits a block only when its state grew"]
    fn join(&mut self, other: &Self) -> bool;
}

/// Nothing yet, exactly one value, or more than one value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Flat<T> {
    #[default]
    Bottom,
    Exactly(T),
    Top,
}

impl<T: Copy> Flat<T> {
    /// The value, when there is exactly one.
    pub fn known(self) -> Option<T> {
        match self {
            Self::Exactly(value) => Some(value),
            Self::Bottom | Self::Top => None,
        }
    }
}

impl<T: Clone + Eq> JoinSemiLattice for Flat<T> {
    fn join(&mut self, other: &Self) -> bool {
        let joined = match (&*self, other) {
            (Self::Top, _) | (_, Self::Bottom) => return false,
            (Self::Exactly(a), Self::Exactly(b)) if a == b => return false,
            (Self::Bottom, Self::Exactly(b)) => Self::Exactly(b.clone()),
            _ => Self::Top,
        };
        *self = joined;
        true
    }
}

/// A state, or no state at all because no run gets here.
///
/// It is the bottom that a forward analysis starts every block with, so a
/// block that no open edge reaches keeps `No` and the analysis knows it is
/// dead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reachable<T> {
    No,
    Yes(T),
}

impl<T: JoinSemiLattice + Clone> JoinSemiLattice for Reachable<T> {
    fn join(&mut self, other: &Self) -> bool {
        match (&mut *self, other) {
            (_, Self::No) => false,
            (Self::No, Self::Yes(_)) => {
                self.clone_from(other);
                true
            }
            (Self::Yes(this), Self::Yes(other)) => this.join(other),
        }
    }
}

/// Element `i` joins element `i`. Both sides must have the same length.
impl<L: JoinSemiLattice> JoinSemiLattice for Vec<L> {
    fn join(&mut self, other: &Self) -> bool {
        debug_assert_eq!(self.len(), other.len(), "pointwise states have one length");
        // `|`, not `||`: every element must join, even after one grew.
        self.iter_mut().zip(other).fold(false, |grew, (a, b)| a.join(b) | grew)
    }
}

/// A set of `Idx<T>`, one bit each, joined by union.
///
/// A raw bit set takes any number, so a block could end up in a set of
/// registers. This one takes only `Idx<T>`.
pub struct IdxSet<T> {
    bits: FixedBitSet,
    // `fn() -> T` keeps the set `Send` and `Sync` whatever `T` is.
    _of: PhantomData<fn() -> T>,
}

impl<T> IdxSet<T> {
    /// A set that can hold the first `len` ids, with none of them in it.
    pub fn empty(len: usize) -> Self {
        Self { bits: FixedBitSet::with_capacity(len), _of: PhantomData }
    }

    pub fn insert(&mut self, idx: Idx<T>) {
        self.bits.insert(index(idx));
    }

    /// Puts every id the set can hold into it.
    pub fn insert_all(&mut self) {
        self.bits.insert_range(..);
    }

    pub fn remove(&mut self, idx: Idx<T>) {
        self.bits.remove(index(idx));
    }

    pub fn contains(&self, idx: Idx<T>) -> bool {
        self.bits.contains(index(idx))
    }

    pub fn iter(&self) -> impl Iterator<Item = Idx<T>> + use<'_, T> {
        self.bits.ones().map(idx)
    }
}

// Written by hand: a derive would ask `T: Clone`, `T: Eq` and so on of a type
// the set never stores.
impl<T> Clone for IdxSet<T> {
    fn clone(&self) -> Self {
        Self { bits: self.bits.clone(), _of: PhantomData }
    }

    fn clone_from(&mut self, source: &Self) {
        self.bits.clone_from(&source.bits);
    }
}

impl<T> PartialEq for IdxSet<T> {
    fn eq(&self, other: &Self) -> bool {
        self.bits == other.bits
    }
}

impl<T> Eq for IdxSet<T> {}

impl<T> fmt::Debug for IdxSet<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.bits.ones()).finish()
    }
}

impl<T> JoinSemiLattice for IdxSet<T> {
    fn join(&mut self, other: &Self) -> bool {
        let grew = !other.bits.is_subset(&self.bits);
        self.bits.union_with(&other.bits);
        grew
    }
}

/// The position of an id in its arena.
pub(crate) fn index<T>(idx: Idx<T>) -> usize {
    u32::from(idx.into_raw()) as usize
}

/// The id at a position in its arena.
pub(crate) fn idx<T>(index: usize) -> Idx<T> {
    let raw = u32::try_from(index).expect("an arena holds fewer than 2^32 items");
    Idx::from_raw(RawIdx::from(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Join must be idempotent and commutative, and report growth exactly
    /// when the state changed.
    fn check_laws<L: JoinSemiLattice + Clone + fmt::Debug>(values: &[L]) {
        for a in values {
            let mut same = a.clone();
            assert!(!same.join(a), "{a:?} ∨ {a:?} grew");
            for b in values {
                let (mut ab, mut ba) = (a.clone(), b.clone());
                let grew = ab.join(b);
                let _ = ba.join(a);
                assert_eq!(ab, ba, "{a:?} ∨ {b:?}");
                assert_eq!(grew, ab != *a, "{a:?} ∨ {b:?} reported growth wrongly");
            }
        }
    }

    #[test]
    fn flat_is_a_lattice() {
        check_laws(&[Flat::Bottom, Flat::Exactly(1), Flat::Exactly(2), Flat::Top]);
    }

    #[test]
    fn reachable_is_a_lattice() {
        check_laws(&[Reachable::No, Reachable::Yes(Flat::Exactly(1)), Reachable::Yes(Flat::Top)]);
    }

    #[test]
    fn pointwise_joins_every_element() {
        let mut a = vec![Flat::Exactly(1), Flat::Bottom];
        assert!(a.join(&vec![Flat::Exactly(2), Flat::Exactly(3)]));
        assert_eq!(a, [Flat::Top, Flat::Exactly(3)]);
        check_laws(&[vec![Flat::Bottom, Flat::Top], vec![Flat::Exactly(1), Flat::Bottom]]);
    }

    #[test]
    fn idx_set_is_a_lattice() {
        struct Item;
        let set = |members: &[usize]| {
            let mut set = IdxSet::<Item>::empty(4);
            members.iter().for_each(|&i| set.insert(idx(i)));
            set
        };
        check_laws(&[set(&[]), set(&[0]), set(&[1, 3]), set(&[0, 1, 2, 3])]);
        assert_eq!(format!("{:?}", set(&[1, 3])), "{1, 3}");
        let mut all = set(&[]);
        all.insert_all();
        assert_eq!(all.iter().map(index).collect::<Vec<_>>(), [0, 1, 2, 3]);
    }
}
