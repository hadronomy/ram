//! What can run: conditional constant propagation and its summary.
//!
//! [`Constants`] tracks the value of every register on the paths that can
//! run. A conditional jump whose accumulator is known goes one way only, and
//! the other edge carries nothing, so the code behind it stays unreachable
//! and adds no values of its own. That is Wegman and Zadeck's conditional
//! constant propagation, in dataflow form.
//!
//! [`Flow`] keeps only what the checks need from it: which blocks a run can
//! enter, which jumps always go one way, and which instructions always fault.

use std::ops::Index;

use hir::InstructionId;
use la_arena::ArenaMap;
use ram_core::FaultKind;

use crate::cfg::{BlockId, Cfg, Target, Terminator};
use crate::dataflow::{Analysis, Results, solve};
use crate::lattice::{Flat, IdxSet, Reachable, index};
use crate::ops::{ACC, Arith, Cond, Op, Ops, Place, Slot, Value};

/// The value of each register, by slot, on the paths that can run.
pub struct Constants {
    slots: usize,
}

impl Constants {
    pub fn new(ops: &Ops) -> Self {
        Self { slots: ops.registers().len() }
    }
}

pub type Registers = Reachable<Vec<Flat<i64>>>;

impl Analysis for Constants {
    type Domain = Registers;

    fn bottom(&self) -> Registers {
        Reachable::No
    }

    fn initialize(&self, state: &mut Registers) {
        // A run starts with every register at zero.
        *state = Reachable::Yes(vec![Flat::Exactly(0); self.slots]);
    }

    fn apply(&self, op: Op, state: &mut Registers) {
        let Reachable::Yes(registers) = state else { return };
        let acc = index(ACC);
        match op {
            Op::Load(value) => registers[acc] = read(registers, value),
            Op::Arith(arith, value) => match fold(arith, registers[acc], read(registers, value)) {
                Ok(result) => registers[acc] = result,
                // The machine faults, so no run gets past this.
                Err(_) => *state = Reachable::No,
            },
            Op::Store(Place::Register(slot)) => registers[index(slot)] = registers[acc],
            Op::Read(Place::Register(slot)) => registers[index(slot)] = Flat::Top,
            Op::Custom(_) => registers[acc] = Flat::Top,
            Op::Invalid(_) => registers.fill(Flat::Top),
            Op::Store(Place::Heap { .. })
            | Op::Read(Place::Heap { .. })
            | Op::Write(_)
            | Op::Jump { .. }
            | Op::Halt => {}
        }
    }

    fn branch(&self, _block: BlockId, cond: Cond, state: &Registers) -> Option<bool> {
        let Reachable::Yes(registers) = state else { return None };
        registers[index(ACC)].known().map(|acc| cond.holds(acc))
    }
}

/// What arithmetic gives when only some values are known, or the fault
/// every run gets. A divisor of 0 faults whatever the accumulator holds.
fn fold(arith: Arith, acc: Flat<i64>, operand: Flat<i64>) -> Result<Flat<i64>, FaultKind> {
    match (acc, operand) {
        (_, Flat::Exactly(0)) if arith == Arith::Div => Err(FaultKind::DivisionByZero),
        (Flat::Exactly(a), Flat::Exactly(b)) => arith.apply(a, b).map(Flat::Exactly),
        _ => Ok(Flat::Top),
    }
}

/// What a value reads as. The heap is not tracked, since any write through a
/// register can change any cell.
fn read(registers: &[Flat<i64>], value: Value) -> Flat<i64> {
    match value {
        Value::Immediate(number) => Flat::Exactly(number),
        Value::Register(slot) => registers[index(slot)],
        Value::Heap { .. } => Flat::Top,
    }
}

/// What each register holds at one point of every run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterValues(Vec<Flat<i64>>);

impl Index<Slot> for RegisterValues {
    type Output = Flat<i64>;

    fn index(&self, slot: Slot) -> &Flat<i64> {
        &self.0[index(slot)]
    }
}

/// A conditional jump that always goes one way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    /// Whether the jump is always taken.
    pub taken: bool,
    /// The accumulator the condition always sees.
    pub acc: i64,
}

/// What can run, from the fixpoint of [`Constants`].
#[derive(Debug, PartialEq, Eq)]
pub struct Flow {
    /// The blocks a run can enter.
    reachable: IdxSet<crate::cfg::Block>,
    /// The blocks a run can leave through their terminator. A block a run
    /// enters but never leaves ends in a certain fault.
    leaves: IdxSet<crate::cfg::Block>,
    /// The conditional jumps in reachable blocks that always go one way.
    decided: ArenaMap<BlockId, Decision>,
    /// The instructions a run reaches that always fault, and why.
    faults: Vec<(InstructionId, FaultKind)>,
    /// What each register holds where each block starts.
    start: ArenaMap<BlockId, Registers>,
}

impl Flow {
    pub fn new(cfg: &Cfg, ops: &Ops) -> Self {
        let constants = Constants::new(ops);
        let results = solve(&constants, cfg, ops);
        Self::from_results(&constants, &results, cfg, ops)
    }

    fn from_results(
        constants: &Constants,
        results: &Results<Constants>,
        cfg: &Cfg,
        ops: &Ops,
    ) -> Self {
        let mut reachable = IdxSet::empty(cfg.len());
        let mut leaves = IdxSet::empty(cfg.len());
        let mut decided = ArenaMap::default();
        for (block, data) in cfg.blocks() {
            if results.start(block) == &Reachable::No {
                continue;
            }
            reachable.insert(block);
            let end = results.end(constants, cfg, ops, block);
            if end == Reachable::No {
                continue;
            }
            leaves.insert(block);
            if let Terminator::Branch { cond, .. } = data.terminator
                && let Reachable::Yes(registers) = &end
                && let Some(acc) = registers[index(ACC)].known()
            {
                decided.insert(block, Decision { taken: cond.holds(acc), acc });
            }
        }

        let mut faults = Vec::new();
        results.visit(constants, cfg, ops, |id, before| {
            if let (Reachable::Yes(registers), Op::Arith(arith, value)) = (before, ops[id])
                && let Err(fault) = fold(arith, registers[index(ACC)], read(registers, value))
            {
                faults.push((id, fault));
            }
        });
        let start = cfg.blocks().map(|(block, _)| (block, results.start(block).clone())).collect();
        Self { reachable, leaves, decided, faults, start }
    }

    /// Whether a run can enter `block`.
    pub fn reaches(&self, block: BlockId) -> bool {
        self.reachable.contains(block)
    }

    /// Whether a conditional jump that ends `block` always goes one way:
    /// `Some(true)` when it is always taken.
    pub fn decided(&self, block: BlockId) -> Option<bool> {
        self.decision(block).map(|decision| decision.taken)
    }

    /// The conditional jump that ends `block`, when it always goes one way.
    pub fn decision(&self, block: BlockId) -> Option<Decision> {
        self.decided.get(block).copied()
    }

    /// Where a run can go from `block`. Empty when no run enters the block
    /// or every run faults in it.
    pub fn targets(&self, cfg: &Cfg, block: BlockId) -> impl Iterator<Item = Target> + use<> {
        let leaves = self.leaves.contains(block);
        cfg[block].terminator.targets(self.decided(block)).filter(move |_| leaves)
    }

    /// Whether a run can take the edge from `from` to `to`.
    pub fn is_open(&self, cfg: &Cfg, from: BlockId, to: BlockId) -> bool {
        self.targets(cfg, from).any(|target| target == Target::Block(to))
    }

    /// Whether a run that enters `block` can end there without a fault.
    pub fn halts_in(&self, cfg: &Cfg, block: BlockId) -> bool {
        self.leaves.contains(block) && cfg[block].terminator.halts(self.decided(block))
    }

    /// What each register holds just before `instruction` runs. `None` when
    /// no run gets there.
    pub fn registers_before(
        &self,
        cfg: &Cfg,
        ops: &Ops,
        instruction: InstructionId,
    ) -> Option<RegisterValues> {
        let constants = Constants::new(ops);
        let block = cfg.block_of(instruction);
        let mut state = self.start[block].clone();
        for id in cfg[block].instructions.clone().take_while(|&id| id != instruction) {
            constants.apply(ops[id], &mut state);
        }
        match state {
            Reachable::Yes(values) => Some(RegisterValues(values)),
            Reachable::No => None,
        }
    }

    /// The instructions a run reaches that always fault, in source order.
    pub fn faults(&self) -> &[(InstructionId, FaultKind)] {
        &self.faults
    }
}
