//! What happens to each register: which ones a run may have written, and
//! which ones a later instruction may still read.

use ram_core::Register;

use crate::cfg::BlockId;
use crate::dataflow::{Analysis, Direction};
use crate::flow::Flow;
use crate::lattice::{IdxSet, Reachable};
use crate::ops::{Cond, Op, Ops};

/// The registers some path from the start has written. A register outside
/// the set at a read has not been written on any path, so it still holds 0.
pub struct Written<'a> {
    slots: usize,
    flow: &'a Flow,
}

impl<'a> Written<'a> {
    pub fn new(ops: &Ops, flow: &'a Flow) -> Self {
        Self { slots: ops.registers().len(), flow }
    }
}

impl Analysis for Written<'_> {
    type Domain = Reachable<IdxSet<Register>>;

    fn bottom(&self) -> Self::Domain {
        Reachable::No
    }

    fn initialize(&self, state: &mut Self::Domain) {
        *state = Reachable::Yes(IdxSet::empty(self.slots));
    }

    fn apply(&self, op: Op, state: &mut Self::Domain) {
        let Reachable::Yes(written) = state else { return };
        match op {
            // It may write anything, so nothing after it is surely unwritten.
            Op::Invalid(_) => written.insert_all(),
            op => op.writes().into_iter().for_each(|slot| written.insert(slot)),
        }
    }

    /// The jumps constant propagation decided, so a write behind a jump that
    /// never goes there does not count.
    fn branch(&self, block: BlockId, _cond: Cond, _state: &Self::Domain) -> Option<bool> {
        self.flow.decided(block)
    }
}

/// The registers some later instruction may read before writing them.
pub struct Liveness {
    slots: usize,
}

impl Liveness {
    pub fn new(ops: &Ops) -> Self {
        Self { slots: ops.registers().len() }
    }
}

impl Analysis for Liveness {
    type Domain = IdxSet<Register>;
    const DIRECTION: Direction = Direction::Backward;

    fn bottom(&self) -> Self::Domain {
        IdxSet::empty(self.slots)
    }

    fn apply(&self, op: Op, live: &mut Self::Domain) {
        if let Op::Invalid(_) = op {
            // It may read anything, so no store before it is dead.
            live.insert_all();
            return;
        }
        // Going backward, the write comes first: `ADD 1` writes the
        // accumulator and also reads it, so the accumulator stays live.
        op.writes().into_iter().for_each(|slot| live.remove(slot));
        op.reads().for_each(|slot| live.insert(slot));
    }
}
