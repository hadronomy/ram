//! The RAM virtual machine.
//!
//! [`Program::compile`] checks a HIR body against an
//! [`InstructionSet`](ram_core::InstructionSet) once and resolves its labels.
//! [`Machine::run`] then executes the result with no lookups and no operand
//! checks left to do. [`PackageExt::program`] does both steps as a salsa query.
//!
//! ```
//! # use ram_vm::{Machine, Program, Tape};
//! # fn run(program: &Program) -> Result<(), ram_core::Fault> {
//! let mut tape = Tape::new(vec![2, 3]);
//! let halted = Machine::new(program).run(&mut tape)?;
//! println!("{} steps, output {:?}", halted.steps, tape.output);
//! # Ok(())
//! # }
//! ```

mod machine;
mod program;
mod queries;
mod storage;
mod tape;
#[cfg(test)]
mod tests;

pub use crate::machine::{Halted, Machine};
pub use crate::program::{CompileError, CompileErrorKind, Op, Program, Target, Value};
pub use crate::queries::PackageExt;
pub use crate::storage::{Heap, Registers};
pub use crate::tape::Tape;
