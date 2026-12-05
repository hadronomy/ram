//! The instructions a program may use.

use crate::mnemonic::Mnemonic;
use crate::operand::OperandKind;
use crate::plugin::{Action, CustomInstruction, Plugin};

/// The instructions a program may use: the standard set, plus the instructions
/// of every plugin added with [`with_plugin`](Self::with_plugin).
#[derive(Debug, Clone, Default)]
pub struct InstructionSet {
    custom: Vec<CustomInstruction>,
}

impl InstructionSet {
    /// The standard instructions and nothing else.
    pub fn standard() -> Self {
        Self::default()
    }

    /// Adds a plugin's instructions.
    pub fn with_plugin(mut self, plugin: Plugin) -> Result<Self, PluginError> {
        for instruction in plugin.instructions {
            let name = instruction.name;
            if self.opcode(name).is_some() {
                return Err(PluginError::Duplicate { plugin: plugin.name, name });
            }
            // A label names a position in the program, which has no value an
            // accumulator could be combined with.
            if let Action::Binary { operands, .. } = instruction.action
                && operands.contains(&OperandKind::Label)
            {
                return Err(PluginError::LabelOperand { plugin: plugin.name, name });
            }
            self.custom.push(*instruction);
        }
        Ok(self)
    }

    /// Looks an instruction up by name, ignoring ASCII case.
    pub fn opcode(&self, name: &str) -> Option<Opcode<'_>> {
        if let Ok(mnemonic) = name.parse() {
            return Some(Opcode::Standard(mnemonic));
        }
        self.custom.iter().find(|custom| custom.name.eq_ignore_ascii_case(name)).map(Opcode::Custom)
    }

    /// Every instruction in the set: the standard ones first, in table order.
    pub fn opcodes(&self) -> impl Iterator<Item = Opcode<'_>> + use<'_> {
        let standard = Mnemonic::ALL.iter().copied().map(Opcode::Standard);
        standard.chain(self.custom.iter().map(Opcode::Custom))
    }
}

/// An instruction found in an [`InstructionSet`].
#[derive(Debug, Clone, Copy)]
pub enum Opcode<'a> {
    Standard(Mnemonic),
    Custom(&'a CustomInstruction),
}

impl Opcode<'_> {
    /// The canonical spelling, in upper case.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Standard(mnemonic) => mnemonic.name(),
            Self::Custom(custom) => custom.name,
        }
    }

    /// One sentence that says what the instruction does.
    pub const fn doc(self) -> &'static str {
        match self {
            Self::Standard(mnemonic) => mnemonic.doc(),
            Self::Custom(custom) => custom.doc,
        }
    }

    /// The operand kinds the instruction accepts. Empty means it takes no
    /// operand.
    pub const fn operands(self) -> &'static [OperandKind] {
        match self {
            Self::Standard(mnemonic) => mnemonic.operands(),
            Self::Custom(CustomInstruction { action: Action::Unary(_), .. }) => &[],
            Self::Custom(CustomInstruction { action: Action::Binary { operands, .. }, .. }) => {
                operands
            }
        }
    }

    /// Checks that an operand of this kind, or no operand, is one this
    /// instruction accepts.
    pub fn check(self, operand: Option<OperandKind>) -> Result<(), OperandError> {
        let opcode = self.name();
        let accepted = self.operands();
        match operand {
            None if accepted.is_empty() => Ok(()),
            None => Err(OperandError::Missing { opcode }),
            Some(_) if accepted.is_empty() => Err(OperandError::Unexpected { opcode }),
            Some(kind) if accepted.contains(&kind) => Ok(()),
            Some(kind) => Err(OperandError::WrongKind { opcode, kind }),
        }
    }
}

/// An operand that does not fit its instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OperandError {
    #[error("{opcode} needs an operand")]
    Missing { opcode: &'static str },

    #[error("{opcode} takes no operand")]
    Unexpected { opcode: &'static str },

    #[error("{opcode} does not take {kind} operands")]
    WrongKind { opcode: &'static str, kind: OperandKind },
}

impl OperandError {
    /// A stable name for the error, such as `ram::operand::missing`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Missing { .. } => "ram::operand::missing",
            Self::Unexpected { .. } => "ram::operand::unexpected",
            Self::WrongKind { .. } => "ram::operand::wrong_kind",
        }
    }
}

/// A plugin that [`InstructionSet::with_plugin`] refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PluginError {
    #[error("plugin `{plugin}` adds {name}, which the instruction set already has")]
    Duplicate { plugin: &'static str, name: &'static str },

    #[error("plugin `{plugin}` lets {name} take a label, which has no value")]
    LabelOperand { plugin: &'static str, name: &'static str },
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOUBLE: CustomInstruction = CustomInstruction {
        name: "DOUBLE",
        doc: "Double the accumulator.",
        action: Action::Unary(|acc| Ok(acc * 2)),
    };

    fn plugin(instructions: &'static [CustomInstruction]) -> Plugin {
        Plugin { name: "test", instructions }
    }

    #[test]
    fn finds_standard_and_custom_instructions_in_any_case() {
        let set = InstructionSet::standard().with_plugin(plugin(&[DOUBLE])).unwrap();
        assert!(matches!(set.opcode("jmp"), Some(Opcode::Standard(Mnemonic::Jump))));
        assert!(
            matches!(set.opcode("double"), Some(Opcode::Custom(custom)) if custom.name == "DOUBLE")
        );
        assert!(set.opcode("TRIPLE").is_none());
        assert_eq!(set.opcodes().count(), Mnemonic::ALL.len() + 1);
    }

    #[test]
    fn refuses_plugins_that_clash_or_take_labels() {
        const LOAD: CustomInstruction = CustomInstruction { name: "load", ..DOUBLE };
        const GOTO: CustomInstruction = CustomInstruction {
            name: "GOTO",
            doc: "Not a real instruction.",
            action: Action::Binary { operands: &[OperandKind::Label], run: |acc, _| Ok(acc) },
        };
        let standard = InstructionSet::standard;
        assert_eq!(
            standard().with_plugin(plugin(&[LOAD])).unwrap_err(),
            PluginError::Duplicate { plugin: "test", name: "load" }
        );
        assert_eq!(
            standard().with_plugin(plugin(&[DOUBLE, DOUBLE])).unwrap_err(),
            PluginError::Duplicate { plugin: "test", name: "DOUBLE" }
        );
        assert_eq!(
            standard().with_plugin(plugin(&[GOTO])).unwrap_err(),
            PluginError::LabelOperand { plugin: "test", name: "GOTO" }
        );
    }

    #[test]
    fn checks_operands_against_the_table() {
        let store = Opcode::Standard(Mnemonic::Store);
        let halt = Opcode::Standard(Mnemonic::Halt);
        let direct = Some(OperandKind::Direct);
        assert_eq!(store.check(direct), Ok(()));
        assert_eq!(
            store.check(Some(OperandKind::Immediate)),
            Err(OperandError::WrongKind { opcode: "STORE", kind: OperandKind::Immediate })
        );
        assert_eq!(store.check(None), Err(OperandError::Missing { opcode: "STORE" }));
        assert_eq!(halt.check(None), Ok(()));
        assert_eq!(halt.check(direct), Err(OperandError::Unexpected { opcode: "HALT" }));
    }
}
