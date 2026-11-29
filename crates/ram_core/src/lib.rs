//! The RAM instruction set: what each instruction is called, which operands it
//! takes, and how a run can fail.
//!
//! The virtual machine in `ram_vm`, the checks in `hir_analysis` and the
//! completions in `ram_lsp` all read these definitions, so they cannot disagree
//! about the language.

mod fault;
mod instruction_set;
mod mnemonic;
mod operand;
mod plugin;

#[cfg(feature = "examples")]
pub mod examples;

pub use crate::fault::{Fault, FaultKind, Pc};
pub use crate::instruction_set::{InstructionSet, Opcode, OperandError, PluginError};
pub use crate::mnemonic::{Mnemonic, UnknownMnemonic};
pub use crate::operand::{Operand, OperandKind, Register};
pub use crate::plugin::{Action, CustomInstruction, Plugin};
