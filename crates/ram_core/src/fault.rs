//! How a run can fail.

use std::fmt;

/// The position of an instruction in a program, counting from zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Pc(u32);

impl Pc {
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// The instruction after this one.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// Fails when a program has more than `u32::MAX` instructions.
impl TryFrom<usize> for Pc {
    type Error = std::num::TryFromIntError;

    fn try_from(index: usize) -> Result<Self, Self::Error> {
        u32::try_from(index).map(Self)
    }
}

impl fmt::Display for Pc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Why a run stopped before reaching `HALT`, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, miette::Diagnostic)]
#[error("{kind}")]
#[diagnostic(forward(kind))]
pub struct Fault {
    /// The instruction that failed.
    pub pc: Pc,
    pub kind: FaultKind,
}

/// What went wrong in a [`Fault`]. Plugin instructions return this too, since
/// they do not know where in the program they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, miette::Diagnostic)]
pub enum FaultKind {
    #[error("division by zero")]
    #[diagnostic(code(ram::vm::division_by_zero), help("check the divisor with JZERO first"))]
    DivisionByZero,

    #[error("the result does not fit in a 64-bit integer")]
    #[diagnostic(code(ram::vm::overflow))]
    Overflow,

    #[error("heap address {0} is out of range")]
    #[diagnostic(code(ram::vm::bad_address), help("heap addresses run from 0 to 2^30 - 1"))]
    BadAddress(i64),

    #[error("the program read more input than it was given")]
    #[diagnostic(code(ram::vm::input_exhausted))]
    InputExhausted,

    #[error("the program ran {0} steps without halting")]
    #[diagnostic(code(ram::vm::step_limit))]
    StepLimit(u64),

    /// A plugin instruction refused its input, for a reason it states.
    #[error("{0}")]
    #[diagnostic(code(ram::vm::plugin))]
    Plugin(&'static str),
}
