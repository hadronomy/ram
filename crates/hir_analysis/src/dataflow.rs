//! One solver for every dataflow analysis.
//!
//! An [`Analysis`] says what state it tracks and what one instruction does to
//! it. [`solve`] finds the fixpoint: the state at the start of each block that
//! no further pass over the program would change.

use fixedbitset::FixedBitSet;
use hir::InstructionId;
use la_arena::ArenaMap;

use crate::cfg::{Block, BlockId, Cfg, Terminator, blocks};
use crate::lattice::JoinSemiLattice;
use crate::ops::{Cond, Op, Ops};

/// Which way an analysis walks: with control flow, or against it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Backward,
}

/// A dataflow analysis: a state type, and what each instruction does to it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a dataflow analysis",
    note = "implement `Analysis`: a `Domain`, its `bottom` value, and `apply` for one instruction"
)]
pub trait Analysis {
    type Domain: Clone + JoinSemiLattice;

    /// Stable Rust has no defaults for associated types, so the direction is
    /// a constant. `solve` matches on it, and each copy of `solve` keeps one
    /// arm.
    const DIRECTION: Direction = Direction::Forward;

    /// The state every block starts from before anything flows into it.
    fn bottom(&self) -> Self::Domain;

    /// The state where the run starts. Forward analyses only: a backward
    /// analysis starts every exit at `bottom`.
    fn initialize(&self, _state: &mut Self::Domain) {}

    /// Applies one instruction, in the analysis direction.
    fn apply(&self, op: Op, state: &mut Self::Domain);

    /// Whether the conditional jump that ends `block` goes its way in
    /// `state`: `None` when both edges can run. Forward analyses only. An
    /// analysis that does not track the accumulator can still answer from a
    /// [`Flow`](crate::flow::Flow) it holds.
    fn branch(&self, _block: BlockId, _cond: Cond, _state: &Self::Domain) -> Option<bool> {
        None
    }
}

/// The fixpoint of an analysis.
pub struct Results<A: Analysis> {
    /// The state where the walk through each block starts: before the first
    /// instruction going forward, after the last going backward.
    start: ArenaMap<BlockId, A::Domain>,
}

impl<A: Analysis> Results<A> {
    pub fn start(&self, block: BlockId) -> &A::Domain {
        &self.start[block]
    }

    /// The state where the walk through `block` ends.
    pub fn end(&self, analysis: &A, cfg: &Cfg, ops: &Ops, block: BlockId) -> A::Domain {
        let mut state = self.start[block].clone();
        walk::<A>(&cfg[block], |id| analysis.apply(ops[id], &mut state));
        state
    }

    /// Calls `f` with each instruction and the state just before it in the
    /// analysis direction: the state before it runs going forward, the state
    /// after it runs going backward.
    pub fn visit(
        &self,
        analysis: &A,
        cfg: &Cfg,
        ops: &Ops,
        mut f: impl FnMut(InstructionId, &A::Domain),
    ) {
        for (block, data) in cfg.blocks() {
            let mut state = self.start[block].clone();
            walk::<A>(data, |id| {
                f(id, &state);
                analysis.apply(ops[id], &mut state);
            });
        }
    }
}

/// Visits the instructions of a block in the analysis direction.
fn walk<A: Analysis>(block: &Block, f: impl FnMut(InstructionId)) {
    match A::DIRECTION {
        Direction::Forward => block.instructions.clone().for_each(f),
        Direction::Backward => block.instructions.clone().rev().for_each(f),
    }
}

/// Runs `analysis` to its fixpoint.
///
/// Each block has a rank: its place in reverse postorder going forward, in
/// postorder going backward. The solver always takes the dirty block of
/// lowest rank, so it visits a block after its dirty predecessors, and code
/// without loops takes one pass. A back edge sends it back at once, before it
/// uses a stale state further on. This is the order rustc's solver uses.
///
/// Going forward, an edge that [`Analysis::branch`] rules out carries
/// nothing, and a block that nothing reaches keeps `bottom`.
pub fn solve<A: Analysis>(analysis: &A, cfg: &Cfg, ops: &Ops) -> Results<A> {
    let bottom = analysis.bottom();
    let mut start: ArenaMap<BlockId, A::Domain> =
        cfg.blocks().map(|(block, _)| (block, bottom.clone())).collect();
    if A::DIRECTION == Direction::Forward
        && let Some(entry) = cfg.entry()
    {
        analysis.initialize(&mut start[entry]);
    }

    let order: Vec<BlockId> = match A::DIRECTION {
        Direction::Forward => cfg.reverse_postorder().to_vec(),
        Direction::Backward => cfg.reverse_postorder().iter().rev().copied().collect(),
    };
    let mut rank: ArenaMap<BlockId, usize> = ArenaMap::with_capacity(cfg.len());
    for (r, &block) in order.iter().enumerate() {
        rank.insert(block, r);
    }

    let mut dirty = FixedBitSet::with_capacity(order.len());
    dirty.insert_range(..);
    let mut state = bottom;
    let mut visits = 0_usize;
    while let Some(r) = dirty.minimum() {
        if visits.is_multiple_of(256) {
            base_db::checkpoint();
        }
        visits += 1;
        dirty.remove(r);
        let block = order[r];
        state.clone_from(&start[block]);
        walk::<A>(&cfg[block], |id| analysis.apply(ops[id], &mut state));

        let propagate = |to: BlockId| {
            if start[to].join(&state)
                && let Some(&r) = rank.get(to)
            {
                dirty.insert(r);
            }
        };
        match A::DIRECTION {
            Direction::Forward => {
                let terminator = cfg[block].terminator;
                let decided = match terminator {
                    Terminator::Branch { cond, .. } => analysis.branch(block, cond, &state),
                    Terminator::Halt | Terminator::Goto(_) => None,
                };
                blocks(terminator.targets(decided)).for_each(propagate);
            }
            Direction::Backward => cfg.predecessors(block).iter().copied().for_each(propagate),
        }
    }
    Results { start }
}
