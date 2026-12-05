//! Each instruction resolved once against the instruction set.
//!
//! The body keeps mnemonics as names, because plugins decide which names
//! exist. [`Ops::new`] looks each one up in the database's instruction set and
//! turns it into an [`Op`] that says what the instruction reads, writes and
//! where it goes. Every check reads ops, so none of them matches names.

use std::collections::HashMap;
use std::fmt;
use std::ops::Index;

use hir::{Body, Broken, InstructionId};
use la_arena::Arena;
use ram_core::{
    Action, FaultKind, InstructionSet, Mnemonic, Opcode, Operand, OperandError, OperandKind,
    Register,
};

use crate::lattice::{idx, index};

/// A register the program names, numbered densely. The accumulator is always
/// slot 0, so states are as wide as the program and not as wide as the
/// machine's 65 536 registers.
pub type Slot = la_arena::Idx<Register>;

/// The accumulator's slot.
pub const ACC: Slot = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(0));

/// A value an instruction reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    /// `=5`.
    Immediate(i64),
    /// `3`: a register.
    Register(Slot),
    /// `*3` or `2[3]`: a heap cell, whose address the register `via` gives.
    Heap { via: Slot },
}

/// Where an instruction writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Register(Slot),
    Heap { via: Slot },
}

/// The arithmetic instructions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arith {
    Add,
    Sub,
    Mul,
    Div,
}

impl Arith {
    /// What the machine computes, or why it faults.
    pub fn apply(self, acc: i64, operand: i64) -> Result<i64, FaultKind> {
        let result = match self {
            Self::Add => acc.checked_add(operand),
            Self::Sub => acc.checked_sub(operand),
            Self::Mul => acc.checked_mul(operand),
            Self::Div if operand == 0 => return Err(FaultKind::DivisionByZero),
            Self::Div => acc.checked_div(operand),
        };
        result.ok_or(FaultKind::Overflow)
    }

    pub const fn mnemonic(self) -> Mnemonic {
        match self {
            Self::Add => Mnemonic::Add,
            Self::Sub => Mnemonic::Sub,
            Self::Mul => Mnemonic::Mul,
            Self::Div => Mnemonic::Div,
        }
    }
}

/// The condition of a conditional jump, on the accumulator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cond {
    /// `JZERO`.
    Zero,
    /// `JGTZ`.
    Positive,
}

impl Cond {
    pub const fn holds(self, acc: i64) -> bool {
        match self {
            Self::Zero => acc == 0,
            Self::Positive => acc > 0,
        }
    }

    pub const fn mnemonic(self) -> Mnemonic {
        match self {
            Self::Zero => Mnemonic::Jzero,
            Self::Positive => Mnemonic::Jgtz,
        }
    }
}

/// What one instruction does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// `LOAD`: the accumulator takes the value.
    Load(Value),
    /// `ADD`, `SUB`, `MUL`, `DIV`: the accumulator combines with the value.
    Arith(Arith, Value),
    /// `STORE`: the place takes the accumulator.
    Store(Place),
    /// `READ`: the place takes the next input value.
    Read(Place),
    /// `WRITE`: the value goes to the output.
    Write(Value),
    /// `JUMP`, or `JGTZ` and `JZERO` with their condition. `to` is `None`
    /// for a label after the last instruction: the jump ends the run.
    Jump {
        when: Option<Cond>,
        to: Option<InstructionId>,
    },
    Halt,
    /// A plugin instruction: it replaces the accumulator, reading the value
    /// when it takes an operand, and it may fault.
    Custom(Option<Value>),
    /// The instruction did not resolve. It may read and write every
    /// register, so no check draws a conclusion from it, and it falls
    /// through to the next instruction.
    Invalid(Invalid),
}

/// Why an instruction did not resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invalid {
    /// The instruction set has no instruction by this name.
    Unknown,
    /// The operand does not fit the instruction.
    Operand { error: OperandError, accepted: Accepted },
    /// The operand did not lower. Lowering or the parser reported it.
    Broken,
}

impl Op {
    /// The registers the instruction reads. Empty for [`Op::Invalid`], which
    /// the analyses treat on their own.
    pub fn reads(self) -> impl Iterator<Item = Slot> {
        let via = |value: Value| match value {
            Value::Immediate(_) => None,
            Value::Register(slot) | Value::Heap { via: slot } => Some(slot),
        };
        let [first, second] = match self {
            Self::Load(value) | Self::Write(value) => [via(value), None],
            Self::Arith(_, value) | Self::Custom(Some(value)) => [Some(ACC), via(value)],
            Self::Store(Place::Register(_))
            | Self::Custom(None)
            | Self::Jump { when: Some(_), .. } => [Some(ACC), None],
            Self::Store(Place::Heap { via }) => [Some(ACC), Some(via)],
            Self::Read(Place::Heap { via }) => [Some(via), None],
            Self::Read(Place::Register(_))
            | Self::Jump { when: None, .. }
            | Self::Halt
            | Self::Invalid(_) => [None, None],
        };
        [first, second].into_iter().flatten()
    }

    /// The register the instruction writes, if it writes one. `None` for
    /// [`Op::Invalid`] too.
    pub const fn writes(self) -> Option<Slot> {
        match self {
            Self::Load(_) | Self::Arith(..) | Self::Custom(_) => Some(ACC),
            Self::Store(Place::Register(slot)) | Self::Read(Place::Register(slot)) => Some(slot),
            Self::Store(Place::Heap { .. })
            | Self::Read(Place::Heap { .. })
            | Self::Write(_)
            | Self::Jump { .. }
            | Self::Halt
            | Self::Invalid(_) => None,
        }
    }
}

/// The ops of a body, and the registers they name.
#[derive(Debug, PartialEq, Eq)]
pub struct Ops {
    /// By instruction position, which is the arena order of the body.
    ops: Vec<Op>,
    registers: Arena<Register>,
}

impl Ops {
    /// Resolves every instruction of `body` against `set`.
    pub fn new(body: &Body, set: &InstructionSet) -> Self {
        let mut registers = Registers::default();
        let ops = body
            .instructions()
            .map(|(_, instruction)| {
                let Some(opcode) = set.opcode(instruction.mnemonic.as_str()) else {
                    return Op::Invalid(Invalid::Unknown);
                };
                let operand = match instruction.operand {
                    None => None,
                    Some(Ok(operand)) => Some(operand),
                    Some(Err(Broken)) => return Op::Invalid(Invalid::Broken),
                };
                match opcode.check(operand.as_ref().map(Operand::kind)) {
                    Ok(()) => resolve(opcode, operand, body, &mut registers),
                    Err(error) => Op::Invalid(Invalid::Operand {
                        error,
                        accepted: Accepted { name: opcode.name(), kinds: opcode.operands() },
                    }),
                }
            })
            .collect();
        Self { ops, registers: registers.arena }
    }

    /// Every register the program names, with its slot. The accumulator
    /// comes first.
    pub fn registers(&self) -> &Arena<Register> {
        &self.registers
    }

    pub fn iter(&self) -> impl Iterator<Item = (InstructionId, Op)> + use<'_> {
        self.ops.iter().enumerate().map(|(i, &op)| (idx(i), op))
    }
}

impl Index<InstructionId> for Ops {
    type Output = Op;

    fn index(&self, id: InstructionId) -> &Op {
        &self.ops[index(id)]
    }
}

impl Index<Slot> for Ops {
    type Output = Register;

    fn index(&self, slot: Slot) -> &Register {
        &self.registers[slot]
    }
}

/// Gives each register a slot the first time the program names it.
struct Registers {
    arena: Arena<Register>,
    slots: HashMap<Register, Slot>,
}

impl Default for Registers {
    fn default() -> Self {
        let mut arena = Arena::new();
        let acc = arena.alloc(Register::ACC);
        Self { arena, slots: HashMap::from([(Register::ACC, acc)]) }
    }
}

impl Registers {
    fn slot(&mut self, register: Register) -> Slot {
        *self.slots.entry(register).or_insert_with(|| self.arena.alloc(register))
    }
}

/// An instruction whose operand `check` accepted.
fn resolve(
    opcode: Opcode<'_>,
    operand: Option<Operand<hir::LabelId>>,
    body: &Body,
    registers: &mut Registers,
) -> Op {
    let mut value = || operand.map(|operand| value(operand, registers));
    // `check` accepted the operand against the same table these arms come
    // from, so an instruction that takes an operand has one of a kind it
    // takes. A mismatch here means the table and this match disagree.
    let accepted = "`Opcode::check` accepted the operand";
    let mnemonic = match opcode {
        Opcode::Standard(mnemonic) => mnemonic,
        Opcode::Custom(custom) => {
            return Op::Custom(match custom.action {
                Action::Unary(_) => None,
                Action::Binary { .. } => Some(value().expect(accepted)),
            });
        }
    };
    let jump = |when| match operand {
        Some(Operand::Label(label)) => Op::Jump { when, to: body[label].target },
        _ => unreachable!("{accepted}"),
    };
    // Adding a standard instruction makes this match fail to compile until
    // it says what the instruction does.
    match mnemonic {
        Mnemonic::Load => Op::Load(value().expect(accepted)),
        Mnemonic::Add => Op::Arith(Arith::Add, value().expect(accepted)),
        Mnemonic::Sub => Op::Arith(Arith::Sub, value().expect(accepted)),
        Mnemonic::Mul => Op::Arith(Arith::Mul, value().expect(accepted)),
        Mnemonic::Div => Op::Arith(Arith::Div, value().expect(accepted)),
        Mnemonic::Write => Op::Write(value().expect(accepted)),
        Mnemonic::Store => Op::Store(place(value().expect(accepted))),
        Mnemonic::Read => Op::Read(place(value().expect(accepted))),
        Mnemonic::Jump => jump(None),
        Mnemonic::Jgtz => jump(Some(Cond::Positive)),
        Mnemonic::Jzero => jump(Some(Cond::Zero)),
        Mnemonic::Halt => Op::Halt,
    }
}

fn value(operand: Operand<hir::LabelId>, registers: &mut Registers) -> Value {
    match operand {
        Operand::Immediate(number) => Value::Immediate(number),
        Operand::Direct(register) => Value::Register(registers.slot(register)),
        Operand::Indirect(via) | Operand::Indexed { index: via, .. } => {
            Value::Heap { via: registers.slot(via) }
        }
        Operand::Label(_) => unreachable!("no instruction that reads a value takes a label"),
    }
}

fn place(value: Value) -> Place {
    match value {
        Value::Register(slot) => Place::Register(slot),
        Value::Heap { via } => Place::Heap { via },
        Value::Immediate(_) => unreachable!("no instruction that writes takes an immediate"),
    }
}

/// The operands an instruction takes, written as a sentence such as
/// `STORE takes a direct, indirect or indexed operand`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accepted {
    pub name: &'static str,
    pub kinds: &'static [OperandKind],
}

impl fmt::Display for Accepted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.name;
        match self.kinds {
            [] => write!(f, "{name} takes no operand"),
            [kind] => write!(f, "{name} takes {} {kind} operand", article(*kind)),
            [first, middle @ .., last] => {
                write!(f, "{name} takes {} {first}", article(*first))?;
                middle.iter().try_for_each(|kind| write!(f, ", {kind}"))?;
                write!(f, " or {last} operand")
            }
        }
    }
}

fn article(kind: OperandKind) -> &'static str {
    match kind {
        OperandKind::Immediate | OperandKind::Indirect | OperandKind::Indexed => "an",
        OperandKind::Direct | OperandKind::Label => "a",
    }
}

#[cfg(test)]
mod tests {
    use ram_core::Mnemonic;

    use super::*;

    #[test]
    fn help_lists_the_accepted_operands() {
        let help = |mnemonic: Mnemonic| {
            Accepted { name: mnemonic.name(), kinds: mnemonic.operands() }.to_string()
        };
        assert_eq!(help(Mnemonic::Halt), "HALT takes no operand");
        assert_eq!(help(Mnemonic::Jump), "JUMP takes a label operand");
        assert_eq!(help(Mnemonic::Store), "STORE takes a direct, indirect or indexed operand");
    }

    #[test]
    fn arithmetic_faults_as_the_machine_does() {
        assert_eq!(Arith::Div.apply(7, 2), Ok(3));
        assert_eq!(Arith::Div.apply(7, 0), Err(FaultKind::DivisionByZero));
        assert_eq!(Arith::Div.apply(i64::MIN, -1), Err(FaultKind::Overflow));
        assert_eq!(Arith::Add.apply(i64::MAX, 1), Err(FaultKind::Overflow));
    }
}
