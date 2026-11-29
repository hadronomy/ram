//! Instructions added on top of the standard set.

use crate::fault::FaultKind;
use crate::operand::OperandKind;

/// A named group of instructions added on top of the standard set.
///
/// A plugin is plain data, usually a `const`, and
/// [`InstructionSet::with_plugin`](crate::InstructionSet::with_plugin) checks
/// it once when it is added.
#[derive(Debug, Clone, Copy)]
pub struct Plugin {
    pub name: &'static str,
    pub instructions: &'static [CustomInstruction],
}

/// An instruction that a plugin adds.
#[derive(Debug, Clone, Copy)]
pub struct CustomInstruction {
    /// The canonical spelling, in upper case. Programs may write it in any case.
    pub name: &'static str,
    /// One sentence that says what the instruction does.
    pub doc: &'static str,
    pub action: Action,
}

/// What a custom instruction computes. Both kinds replace the accumulator, so
/// a plugin can never touch registers, the heap or control flow.
#[derive(Debug, Clone, Copy)]
pub enum Action {
    /// Computes a new accumulator from the old one, like `ABS`. Takes no
    /// operand.
    Unary(fn(acc: i64) -> Result<i64, FaultKind>),
    /// Computes a new accumulator from the old one and the operand's value,
    /// like `POW =2`. `operands` lists the operand kinds it accepts.
    Binary {
        operands: &'static [OperandKind],
        run: fn(acc: i64, operand: i64) -> Result<i64, FaultKind>,
    },
}
