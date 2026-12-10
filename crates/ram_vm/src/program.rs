//! Compiling a HIR body into instructions the machine can run directly.

use hir::{Body, Broken, InstructionId};
use la_arena::ArenaMap;
use ram_core::{
    Action, CustomInstruction, FaultKind, InstructionSet, Mnemonic, Opcode, Operand, OperandError,
    Pc, Register,
};

/// Where an instruction reads its value from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    /// `=5`
    Immediate(i64),
    /// `3`
    Register(Register),
    /// `*3`
    Indirect(Register),
    /// `2[3]`
    Indexed { base: i64, index: Register },
}

/// Where an instruction writes its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// `3`
    Register(Register),
    /// `*3`
    Indirect(Register),
    /// `2[3]`
    Indexed { base: i64, index: Register },
}

/// An instruction after compilation: its operand checked and its label
/// resolved.
#[derive(Debug, Clone, Copy)]
pub enum Op {
    Load(Value),
    Store(Target),
    Add(Value),
    Sub(Value),
    Mul(Value),
    Div(Value),
    Jump(Pc),
    JumpIfPositive(Pc),
    JumpIfZero(Pc),
    Read(Target),
    Write(Value),
    Halt,
    /// A plugin instruction that takes no operand.
    Unary(fn(i64) -> Result<i64, FaultKind>),
    /// A plugin instruction that takes a value operand.
    Binary(fn(i64, i64) -> Result<i64, FaultKind>, Value),
}

/// A program ready to run. Only [`Program::compile`] builds one, so every
/// operand in it is valid and every jump lands inside the program or exactly
/// at its end.
#[derive(Debug, Clone, Default)]
pub struct Program {
    ops: Vec<Op>,
    /// One more than the highest register the program names, and at least 1
    /// for the accumulator.
    registers: usize,
}

impl Program {
    /// Compiles every instruction in `body`, which must only use instructions
    /// from `set`. The op at `Pc::new(i)` is the body's `i`-th instruction.
    pub fn compile(body: &Body, set: &InstructionSet) -> Result<Self, CompileError> {
        // A label after the last instruction points one past the end, where
        // the program stops.
        let end = pc(body.instructions().len());
        let mut labels = ArenaMap::default();
        for (id, label) in body.labels() {
            labels.insert(id, label.target.map_or(end, |target| pc(index(target))));
        }

        let mut program = Self { ops: Vec::with_capacity(body.instructions().len()), registers: 1 };
        for (id, instruction) in body.instructions() {
            let error = |kind| CompileError { instruction: id, kind };
            let mnemonic = instruction.mnemonic.as_str();
            let opcode = set
                .opcode(mnemonic)
                .ok_or_else(|| error(CompileErrorKind::UnknownInstruction(mnemonic.into())))?;
            let operand = match instruction.operand {
                None => None,
                Some(Ok(operand)) => Some(operand.map_label(|label| labels[label])),
                Some(Err(Broken)) => return Err(error(CompileErrorKind::BrokenOperand)),
            };
            opcode.check(operand.as_ref().map(Operand::kind)).map_err(|e| error(e.into()))?;
            let op = lower(opcode, operand).map_err(error)?;
            program.registers = program.registers.max(highest_register(&op) + 1);
            program.ops.push(op);
        }
        Ok(program)
    }

    pub fn get(&self, pc: Pc) -> Option<Op> {
        self.ops.get(pc.index()).copied()
    }

    pub fn len(&self) -> usize {
        self.ops.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// Whether a run can read input: whether the program has a `READ`.
    pub fn reads_input(&self) -> bool {
        self.ops.iter().any(|op| matches!(op, Op::Read(_)))
    }

    /// The size the register file needs so that the program never grows it.
    pub(crate) fn register_count(&self) -> usize {
        self.registers
    }
}

/// The position of an instruction in its body. Arena order is program order.
fn index(id: InstructionId) -> usize {
    u32::from(id.into_raw()) as usize
}

/// An arena holds fewer than 2^32 values, so every position and the end fit.
fn pc(index: usize) -> Pc {
    Pc::try_from(index).expect("a body holds fewer than 2^32 instructions")
}

/// Turns a checked instruction into an op. `opcode.check(operand)` has passed,
/// so the operand has a kind the opcode accepts.
fn lower(opcode: Opcode<'_>, operand: Option<Operand<Pc>>) -> Result<Op, CompileErrorKind> {
    let name = opcode.name();
    let value = || value(name, operand);
    let target = || target(name, operand);
    let jump = || match operand {
        Some(Operand::Label(pc)) => Ok(pc),
        other => Err(wrong_operand(name, other)),
    };
    Ok(match opcode {
        Opcode::Standard(mnemonic) => match mnemonic {
            Mnemonic::Load => Op::Load(value()?),
            Mnemonic::Store => Op::Store(target()?),
            Mnemonic::Add => Op::Add(value()?),
            Mnemonic::Sub => Op::Sub(value()?),
            Mnemonic::Mul => Op::Mul(value()?),
            Mnemonic::Div => Op::Div(value()?),
            Mnemonic::Jump => Op::Jump(jump()?),
            Mnemonic::Jgtz => Op::JumpIfPositive(jump()?),
            Mnemonic::Jzero => Op::JumpIfZero(jump()?),
            Mnemonic::Read => Op::Read(target()?),
            Mnemonic::Write => Op::Write(value()?),
            Mnemonic::Halt => Op::Halt,
        },
        Opcode::Custom(CustomInstruction { action, .. }) => match *action {
            Action::Unary(run) => Op::Unary(run),
            Action::Binary { run, .. } => Op::Binary(run, value()?),
        },
    })
}

fn value(opcode: &'static str, operand: Option<Operand<Pc>>) -> Result<Value, OperandError> {
    match operand {
        Some(Operand::Immediate(number)) => Ok(Value::Immediate(number)),
        Some(Operand::Direct(register)) => Ok(Value::Register(register)),
        Some(Operand::Indirect(register)) => Ok(Value::Indirect(register)),
        Some(Operand::Indexed { base, index }) => Ok(Value::Indexed { base, index }),
        other => Err(wrong_operand(opcode, other)),
    }
}

fn target(opcode: &'static str, operand: Option<Operand<Pc>>) -> Result<Target, OperandError> {
    match operand {
        Some(Operand::Direct(register)) => Ok(Target::Register(register)),
        Some(Operand::Indirect(register)) => Ok(Target::Indirect(register)),
        Some(Operand::Indexed { base, index }) => Ok(Target::Indexed { base, index }),
        other => Err(wrong_operand(opcode, other)),
    }
}

fn wrong_operand(opcode: &'static str, operand: Option<Operand<Pc>>) -> OperandError {
    match operand {
        Some(operand) => OperandError::WrongKind { opcode, kind: operand.kind() },
        None => OperandError::Missing { opcode },
    }
}

fn highest_register(op: &Op) -> usize {
    let value = |value: &Value| match value {
        Value::Immediate(_) => 0,
        Value::Register(register)
        | Value::Indirect(register)
        | Value::Indexed { index: register, .. } => register.index(),
    };
    let target = |target: &Target| match target {
        Target::Register(register)
        | Target::Indirect(register)
        | Target::Indexed { index: register, .. } => register.index(),
    };
    match op {
        Op::Load(v)
        | Op::Add(v)
        | Op::Sub(v)
        | Op::Mul(v)
        | Op::Div(v)
        | Op::Write(v)
        | Op::Binary(_, v) => value(v),
        Op::Store(t) | Op::Read(t) => target(t),
        Op::Jump(_) | Op::JumpIfPositive(_) | Op::JumpIfZero(_) | Op::Halt | Op::Unary(_) => 0,
    }
}

/// An instruction that cannot be compiled, and which one it is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind}")]
pub struct CompileError {
    pub instruction: InstructionId,
    pub kind: CompileErrorKind,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompileErrorKind {
    #[error("unknown instruction `{0}`")]
    UnknownInstruction(String),

    #[error("this operand has errors")]
    BrokenOperand,

    #[error(transparent)]
    Operand(#[from] OperandError),
}

impl CompileErrorKind {
    /// A stable name for the error, such as `ram::compile::broken_operand`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownInstruction(_) => "ram::compile::unknown_instruction",
            Self::BrokenOperand => "ram::compile::broken_operand",
            Self::Operand(error) => error.code(),
        }
    }

    /// What to do about the error, if there is a usual fix.
    pub fn help(&self) -> Option<&'static str> {
        match self {
            Self::BrokenOperand => Some("fix the errors reported for it first"),
            Self::UnknownInstruction(_) | Self::Operand(_) => None,
        }
    }
}
