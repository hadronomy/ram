//! Registers and operands.

use std::fmt;
use std::num::TryFromIntError;

/// A register in the register file. Register 0 is the accumulator.
///
/// Programs name registers with literal numbers, so 65 536 of them is far more
/// than any program uses, and it keeps the register file a small dense array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Register(u16);

impl Register {
    /// The accumulator, which every arithmetic instruction reads and writes.
    pub const ACC: Self = Self(0);

    pub const fn new(index: u16) -> Self {
        Self(index)
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Fails for numbers below 0 or above 65 535.
impl TryFrom<i64> for Register {
    type Error = TryFromIntError;

    fn try_from(number: i64) -> Result<Self, Self::Error> {
        u16::try_from(number).map(Self)
    }
}

impl fmt::Display for Register {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "R{}", self.0)
    }
}

/// An operand as the program wrote it.
///
/// Only labels change from stage to stage, so `L` is what a label is at the
/// stage that holds the operand: a label id in the HIR, a program counter in
/// the VM. The other forms are the same everywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operand<L> {
    /// `=5`: the number itself.
    Immediate(i64),
    /// `3`: register 3.
    Direct(Register),
    /// `*3`: the heap cell whose address is in register 3.
    Indirect(Register),
    /// `2[3]`: the heap cell at 2 plus the value in register 3.
    Indexed { base: i64, index: Register },
    /// `loop`: the instruction after the label `loop:`.
    Label(L),
}

impl<L> Operand<L> {
    pub const fn kind(&self) -> OperandKind {
        match self {
            Self::Immediate(_) => OperandKind::Immediate,
            Self::Direct(_) => OperandKind::Direct,
            Self::Indirect(_) => OperandKind::Indirect,
            Self::Indexed { .. } => OperandKind::Indexed,
            Self::Label(_) => OperandKind::Label,
        }
    }

    /// The same operand, with its label turned into the next stage's label.
    pub fn map_label<M>(self, f: impl FnOnce(L) -> M) -> Operand<M> {
        match self {
            Self::Immediate(number) => Operand::Immediate(number),
            Self::Direct(register) => Operand::Direct(register),
            Self::Indirect(register) => Operand::Indirect(register),
            Self::Indexed { base, index } => Operand::Indexed { base, index },
            Self::Label(label) => Operand::Label(f(label)),
        }
    }
}

/// Prints the operand the way a program writes it.
impl<L: fmt::Display> fmt::Display for Operand<L> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Immediate(number) => write!(f, "={number}"),
            Self::Direct(register) => write!(f, "{}", register.0),
            Self::Indirect(register) => write!(f, "*{}", register.0),
            Self::Indexed { base, index } => write!(f, "{base}[{}]", index.0),
            Self::Label(label) => label.fmt(f),
        }
    }
}

/// The form of an operand, without its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperandKind {
    Immediate,
    Direct,
    Indirect,
    Indexed,
    Label,
}

impl fmt::Display for OperandKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Immediate => "immediate",
            Self::Direct => "direct",
            Self::Indirect => "indirect",
            Self::Indexed => "indexed",
            Self::Label => "label",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operands_print_as_written() {
        let r3 = Register::new(3);
        let printed = [
            Operand::Immediate(-5),
            Operand::Direct(r3),
            Operand::Indirect(r3),
            Operand::Indexed { base: 2, index: r3 },
            Operand::Label("loop"),
        ]
        .map(|operand| operand.to_string());
        assert_eq!(printed, ["=-5", "3", "*3", "2[3]", "loop"]);
    }

    #[test]
    fn mapping_a_label_keeps_every_other_form() {
        let r3 = Register::new(3);
        assert_eq!(Operand::Label("end").map_label(str::len), Operand::Label(3));
        assert_eq!(Operand::<&str>::Indirect(r3).map_label(str::len), Operand::Indirect(r3));
    }

    #[test]
    fn registers_cover_u16_only() {
        assert_eq!(Register::try_from(0), Ok(Register::ACC));
        assert!(Register::try_from(-1).is_err());
        assert!(Register::try_from(65_536).is_err());
    }
}
