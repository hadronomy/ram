//! Checks every instruction against the instruction set.
//!
//! The rules come from the table in `ram_core`, which the compiler in `ram_vm`
//! also reads, so a body this pass accepts always compiles.

use std::any::TypeId;

use hir::body::Body;
use miette::Diagnostic;
use ram_core::{InstructionSet, Opcode, Operand, OperandKind};

use crate::context::AnalysisContext;
use crate::pass::AnalysisPass;

/// Reports unknown instructions, operands an instruction does not take, and
/// jumps to labels that do not exist.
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
        for instruction in &body.instructions {
            let Some(opcode) = set.opcode(&instruction.opcode) else {
                ctx.error_at_instruction(
                    format!("unknown instruction `{}`", instruction.opcode),
                    "use one of the instructions the language defines",
                    instruction.id,
                );
                continue;
            };
            let operand = match instruction.operand {
                None => None,
                Some(id) => match body.operand(id) {
                    Ok(operand) => Some((id, operand)),
                    Err(error) => {
                        let help = error.help().map(|help| help.to_string()).unwrap_or_default();
                        ctx.error_at_expr(error.to_string(), help, id);
                        continue;
                    }
                },
            };
            if let Err(error) = opcode.check(operand.as_ref().map(|(_, operand)| operand.kind())) {
                ctx.error_at_instruction(error.to_string(), accepted(opcode), instruction.id);
            } else if let Some((id, Operand::Label(name))) = operand
                && !defines_label(&body, name)
            {
                ctx.error_at_expr(
                    format!("undefined label `{name}`"),
                    format!("define it with `{name}:` before an instruction"),
                    id,
                );
            }
        }
        Ok(())
    }
}

fn defines_label(body: &Body, name: &str) -> bool {
    body.labels.iter().any(|label| label.name == name)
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
