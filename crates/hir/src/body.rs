//! The body of a file: its instructions and labels.

use std::borrow::Borrow;
use std::fmt;
use std::ops::Index;

use la_arena::{Arena, Idx};
use ram_core::Operand;
use smol_str::{SmolStr, StrExt as _};

pub type InstructionId = Idx<Instruction>;
pub type LabelId = Idx<Label>;

/// A name as the program wrote it: a label or a mnemonic.
///
/// A name of up to 23 bytes lives inline, and that covers every mnemonic and
/// nearly every label. So lowering allocates nothing for names, and a body
/// frees nothing for them when it drops.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(SmolStr);

impl Name {
    pub fn new(text: &str) -> Self {
        Self(SmolStr::new(text))
    }

    /// The name in ASCII upper case, as mnemonics are kept.
    pub fn uppercase(text: &str) -> Self {
        Self(text.to_ascii_uppercase_smolstr())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Lets maps keyed by `Name` look up a `&str`. `Name` hashes and compares
/// exactly as its text does, which is what `Borrow` requires.
impl Borrow<str> for Name {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An operand that did not lower. Its diagnostic is in the source map, or the
/// parser already reported it, so checks skip it instead of reporting it twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Broken;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    /// The mnemonic in upper case. It is not checked against an instruction
    /// set, because plugins decide which names exist.
    pub mnemonic: Name,
    pub operand: Option<Result<Operand<LabelId>, Broken>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub name: Name,
    /// The instruction the label names: the one on its line, or the next one
    /// below it. `None` for a label after the last instruction, which names
    /// the end of the program.
    pub target: Option<InstructionId>,
}

/// What a file does: its instructions in source order, and its labels.
///
/// `Default` is the body of an empty file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Body {
    pub(crate) instructions: Arena<Instruction>,
    pub(crate) labels: Arena<Label>,
}

impl Body {
    /// The instructions in source order, which is also the order they run in.
    pub fn instructions(
        &self,
    ) -> impl ExactSizeIterator<Item = (InstructionId, &Instruction)> + DoubleEndedIterator {
        self.instructions.iter()
    }

    /// The labels in source order.
    pub fn labels(&self) -> impl ExactSizeIterator<Item = (LabelId, &Label)> + DoubleEndedIterator {
        self.labels.iter()
    }

    /// One instruction as a program writes it, such as `JUMP loop`.
    pub fn display_instruction(&self, id: InstructionId) -> impl fmt::Display {
        fmt::from_fn(move |f| {
            let instruction = &self[id];
            f.write_str(instruction.mnemonic.as_str())?;
            match instruction.operand {
                None => Ok(()),
                Some(Err(Broken)) => f.write_str(" ?"),
                Some(Ok(operand)) => write!(f, " {}", operand.map_label(|label| &self[label].name)),
            }
        })
    }

    /// One line per instruction, after the labels that name it. Labels after
    /// the last instruction come last, on lines of their own.
    pub fn display(&self) -> impl fmt::Display {
        fmt::from_fn(move |f| {
            let labels_of = |target: Option<InstructionId>| {
                let mut text = String::new();
                for (_, label) in self.labels().filter(|(_, label)| label.target == target) {
                    text.push_str(label.name.as_str());
                    text.push_str(": ");
                }
                text
            };
            let prefixes: Vec<String> =
                self.instructions().map(|(id, _)| labels_of(Some(id))).collect();
            let width = prefixes.iter().map(String::len).max().unwrap_or(0);
            for ((id, _), labels) in self.instructions().zip(&prefixes) {
                writeln!(f, "{labels:width$}{}", self.display_instruction(id))?;
            }
            let trailing = labels_of(None);
            if !trailing.is_empty() {
                writeln!(f, "{}", trailing.trim_end())?;
            }
            Ok(())
        })
    }
}

impl Index<InstructionId> for Body {
    type Output = Instruction;

    fn index(&self, id: InstructionId) -> &Instruction {
        &self.instructions[id]
    }
}

impl Index<LabelId> for Body {
    type Output = Label;

    fn index(&self, id: LabelId) -> &Label {
        &self.labels[id]
    }
}
