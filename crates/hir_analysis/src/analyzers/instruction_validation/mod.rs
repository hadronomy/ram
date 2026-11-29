//! Checks every instruction against the instruction set.
//!
//! The rules come from the table in `ram_core`, which the compiler in `ram_vm`
//! also reads, so a body this pass accepts always compiles.

use std::any::TypeId;

use hir::Broken;
use miette::Diagnostic;
use ram_core::{InstructionSet, Opcode, OperandKind};

use crate::context::AnalysisContext;
use crate::pass::AnalysisPass;

/// Reports unknown instructions and operands an instruction does not take.
/// Lowering reports labels that do not exist.
#[derive(Default)]
pub struct InstructionValidationAnalysis;

impl AnalysisPass for InstructionValidationAnalysis {
    type Output = ();

    fn name(&self) -> &'static str {
        "InstructionValidationAnalysis"
    }

    fn dependencies(&self) -> Vec<TypeId> {
        vec![]
    }

    fn run(&self, ctx: &mut AnalysisContext) -> Result<Self::Output, Box<dyn Diagnostic>> {
        let body = ctx.body().clone();
        let set = InstructionSet::standard();
        for (id, instruction) in body.instructions() {
            let Some(opcode) = set.opcode(instruction.mnemonic.as_str()) else {
                ctx.error_at_instruction(
                    format!("unknown instruction `{}`", instruction.mnemonic),
                    "use one of the instructions the language defines",
                    id,
                );
                continue;
            };
            let kind = match instruction.operand {
                None => None,
                Some(Ok(operand)) => Some(operand.kind()),
                // Lowering or the parser already reported this operand.
                Some(Err(Broken)) => continue,
            };
            if let Err(error) = opcode.check(kind) {
                ctx.error_at_instruction(error.to_string(), accepted(opcode), id);
            }
        }
        Ok(())
    }
}

/// Says which operands an instruction takes, for example
/// `STORE takes a direct, indirect or indexed operand`.
fn accepted(opcode: Opcode<'_>) -> String {
    let name = opcode.name();
    match opcode.operands() {
        [] => format!("{name} takes no operand"),
        [kind] => format!("{name} takes {} {kind} operand", article(*kind)),
        [first, middle @ .., last] => {
            let middle: String = middle.iter().map(|kind| format!(", {kind}")).collect();
            format!("{name} takes {} {first}{middle} or {last} operand", article(*first))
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
        let help = |mnemonic| accepted(Opcode::Standard(mnemonic));
        assert_eq!(help(Mnemonic::Halt), "HALT takes no operand");
        assert_eq!(help(Mnemonic::Jump), "JUMP takes a label operand");
        assert_eq!(help(Mnemonic::Store), "STORE takes a direct, indirect or indexed operand");
    }
}
