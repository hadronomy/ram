//! Compiling a HIR body into instructions the machine can run directly.

use std::collections::HashMap;

use hir::body::{Body, InvalidOperand};
use hir::ids::LocalDefId;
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
    /// from `set`. The op at `Pc::new(i)` is `body.instructions[i]`.
    pub fn compile(body: &Body, set: &InstructionSet) -> Result<Self, CompileError> {
        let pcs: HashMap<LocalDefId, Pc> = body
            .instructions
            .iter()
            .enumerate()
            .map(|(index, instruction)| Ok((instruction.id, pc(index, instruction.id)?)))
            .collect::<Result<_, CompileError>>()?;
        let last = body.instructions.last().map(|instruction| instruction.id);
        let end = pc(body.instructions.len(), last.unwrap_or_default())?;
        // A label after the last instruction points one past the end, where
        // the program stops.
        let labels: HashMap<&str, Pc> = body
            .labels
            .iter()
            .map(|label| {
                let target = label.instruction_id.and_then(|id| pcs.get(&id).copied());
                (label.name.as_str(), target.unwrap_or(end))
            })
            .collect();

        let mut program = Self { ops: Vec::with_capacity(body.instructions.len()), registers: 1 };
        for instruction in &body.instructions {
            let error = |kind| CompileError { instruction: instruction.id, kind };
            let opcode = set.opcode(&instruction.opcode).ok_or_else(|| {
                error(CompileErrorKind::UnknownInstruction(instruction.opcode.clone()))
            })?;
            let operand = match instruction.operand {
                Some(id) => Some(body.operand(id).map_err(|e| error(e.into()))?),
                None => None,
            };
            opcode.check(operand.as_ref().map(Operand::kind)).map_err(|e| error(e.into()))?;
            let op = lower(opcode, operand, &labels).map_err(error)?;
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

    /// The size the register file needs so that the program never grows it.
    pub(crate) fn register_count(&self) -> usize {
        self.registers
    }
}

fn pc(index: usize, instruction: LocalDefId) -> Result<Pc, CompileError> {
    Pc::try_from(index).map_err(|_| CompileError { instruction, kind: CompileErrorKind::TooLong })
}

/// Turns a checked instruction into an op. `opcode.check(operand)` has passed,
/// so the operand has a kind the opcode accepts.
fn lower(
    opcode: Opcode<'_>,
    operand: Option<Operand<&str>>,
    labels: &HashMap<&str, Pc>,
) -> Result<Op, CompileErrorKind> {
    let name = opcode.name();
    let value = || value(name, operand);
    let target = || target(name, operand);
    let jump = || match operand {
        Some(Operand::Label(label)) => {
            labels.get(label).copied().ok_or_else(|| CompileErrorKind::UndefinedLabel(label.into()))
        }
        other => Err(wrong_operand(name, other).into()),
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

fn value(opcode: &'static str, operand: Option<Operand<&str>>) -> Result<Value, OperandError> {
    match operand {
        Some(Operand::Immediate(number)) => Ok(Value::Immediate(number)),
        Some(Operand::Direct(register)) => Ok(Value::Register(register)),
        Some(Operand::Indirect(register)) => Ok(Value::Indirect(register)),
        Some(Operand::Indexed { base, index }) => Ok(Value::Indexed { base, index }),
        other => Err(wrong_operand(opcode, other)),
    }
}

fn target(opcode: &'static str, operand: Option<Operand<&str>>) -> Result<Target, OperandError> {
    match operand {
        Some(Operand::Direct(register)) => Ok(Target::Register(register)),
        Some(Operand::Indirect(register)) => Ok(Target::Indirect(register)),
        Some(Operand::Indexed { base, index }) => Ok(Target::Indexed { base, index }),
        other => Err(wrong_operand(opcode, other)),
    }
}

fn wrong_operand(opcode: &'static str, operand: Option<Operand<&str>>) -> OperandError {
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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, miette::Diagnostic)]
#[error("{kind}")]
#[diagnostic(forward(kind))]
pub struct CompileError {
    pub instruction: LocalDefId,
    pub kind: CompileErrorKind,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, miette::Diagnostic)]
pub enum CompileErrorKind {
    #[error("unknown instruction `{0}`")]
    #[diagnostic(code(ram::compile::unknown_instruction))]
    UnknownInstruction(String),

    #[error("undefined label `{0}`")]
    #[diagnostic(code(ram::compile::undefined_label))]
    UndefinedLabel(Box<str>),

    #[error(transparent)]
    #[diagnostic(transparent)]
    Operand(#[from] OperandError),

    #[error(transparent)]
    #[diagnostic(transparent)]
    InvalidOperand(#[from] InvalidOperand),

    #[error("the program has more than 2^32 instructions")]
    #[diagnostic(code(ram::compile::too_long))]
    TooLong,
}
