//! The body of a file: its instructions and labels.

use std::borrow::Borrow;
use std::fmt;
use std::ops::Index;

use base_db::{Db, File};
use la_arena::{Arena, Idx};
use ram_core::{Operand, Register};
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

/// What labels and registers are in a body. A module body is [`Unlinked`]:
/// only the linker knows where another module's labels land and what number
/// a named register gets. The linked body of a package is [`Linked`], and the
/// analyses and the VM read that one.
pub trait Stage {
    type Label: fmt::Debug + Clone + PartialEq + Eq + std::hash::Hash;
    type Register: fmt::Debug + Clone + PartialEq + Eq + std::hash::Hash;
}

/// Labels are ids in the same body, and registers are numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Linked {}

impl Stage for Linked {
    type Label = LabelId;
    type Register = Register;
}

/// Labels and registers may still be names from other modules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unlinked {}

impl Stage for Unlinked {
    type Label = LabelRef;
    type Register = RegisterRef;
}

/// An operand with the labels and registers of stage `S`.
pub type StageOperand<S> = Operand<<S as Stage>::Label, <S as Stage>::Register>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction<S: Stage = Linked> {
    /// The mnemonic in upper case. It is not checked against an instruction
    /// set, because plugins decide which names exist.
    pub mnemonic: Name,
    pub operand: Option<Result<StageOperand<S>, Broken>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label<S: Stage = Linked> {
    pub name: Name,
    /// The instruction the label names: the one on its line, or the next one
    /// below it. `None` for a label after the last instruction, which names
    /// the end of the program.
    pub target: Option<Idx<Instruction<S>>>,
}

/// Instructions in source order, which is also the order they run in, and
/// labels.
///
/// `Default` is the body of an empty file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body<S: Stage = Linked> {
    pub(crate) instructions: Arena<Instruction<S>>,
    pub(crate) labels: Arena<Label<S>>,
}

/// The body of one module, before linking.
pub type ModuleBody = Body<Unlinked>;
pub type ModuleInstructionId = Idx<Instruction<Unlinked>>;
pub type ModuleLabelId = Idx<Label<Unlinked>>;

/// A label as a module body refers to it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LabelRef {
    /// A label of this module.
    Local(ModuleLabelId),
    /// A label of another module, found through an import.
    Foreign { file: File, name: Name },
}

/// A register as a module body refers to it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RegisterRef {
    /// `3`: a number the program wrote, which never changes.
    Number(Register),
    /// `i`: a register a `reg` line names, in this module or another one.
    Named { file: File, name: Name },
}

impl<S: Stage> Default for Body<S> {
    fn default() -> Self {
        Self { instructions: Arena::new(), labels: Arena::new() }
    }
}

impl<S: Stage> Body<S> {
    /// The instructions in source order, which is also the order they run in.
    pub fn instructions(
        &self,
    ) -> impl ExactSizeIterator<Item = (Idx<Instruction<S>>, &Instruction<S>)> + DoubleEndedIterator
    {
        self.instructions.iter()
    }

    /// The labels in source order.
    pub fn labels(
        &self,
    ) -> impl ExactSizeIterator<Item = (Idx<Label<S>>, &Label<S>)> + DoubleEndedIterator {
        self.labels.iter()
    }

    /// One line per instruction, after the labels that name it. Labels after
    /// the last instruction come last, on lines of their own. `operand`
    /// prints an operand.
    fn display_with<'a>(
        &'a self,
        operand: impl Fn(&mut fmt::Formatter<'_>, &Operand<S::Label, S::Register>) -> fmt::Result + 'a,
    ) -> impl fmt::Display + 'a {
        let instruction = move |f: &mut fmt::Formatter<'_>, id: Idx<Instruction<S>>| {
            let instruction = &self.instructions[id];
            f.write_str(instruction.mnemonic.as_str())?;
            match &instruction.operand {
                None => Ok(()),
                Some(Err(Broken)) => f.write_str(" ?"),
                Some(Ok(it)) => {
                    f.write_str(" ")?;
                    operand(f, it)
                }
            }
        };
        fmt::from_fn(move |f| {
            let labels_of = |target: Option<Idx<Instruction<S>>>| {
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
                write!(f, "{labels:width$}")?;
                instruction(f, id)?;
                writeln!(f)?;
            }
            let trailing = labels_of(None);
            if !trailing.is_empty() {
                writeln!(f, "{}", trailing.trim_end())?;
            }
            Ok(())
        })
    }
}

impl Body {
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

    /// The body as a program writes it.
    pub fn display(&self) -> impl fmt::Display {
        self.display_with(|f, operand| {
            write!(f, "{}", operand.map_label(|label| &self[label].name))
        })
    }
}

impl ModuleBody {
    /// The body as a program writes it. A label or register of another
    /// module prints as `name@file`, with the file's path.
    pub fn display<'a>(&'a self, db: &'a dyn Db) -> impl fmt::Display + 'a {
        self.display_with(move |f, operand| {
            let register = |f: &mut fmt::Formatter<'_>, register: &RegisterRef| match register {
                RegisterRef::Number(number) => write!(f, "{}", number.index()),
                RegisterRef::Named { file, name } => {
                    write!(f, "{name}@{}", file.path(db).display())
                }
            };
            match operand {
                Operand::Immediate(number) => write!(f, "={number}"),
                Operand::Direct(it) => register(f, it),
                Operand::Indirect(it) => {
                    f.write_str("*")?;
                    register(f, it)
                }
                Operand::Indexed { base, index } => {
                    write!(f, "{base}[")?;
                    register(f, index)?;
                    f.write_str("]")
                }
                Operand::Label(LabelRef::Local(label)) => write!(f, "{}", self[*label].name),
                Operand::Label(LabelRef::Foreign { file, name }) => {
                    write!(f, "{name}@{}", file.path(db).display())
                }
            }
        })
    }
}

impl<S: Stage> Index<Idx<Instruction<S>>> for Body<S> {
    type Output = Instruction<S>;

    fn index(&self, id: Idx<Instruction<S>>) -> &Instruction<S> {
        &self.instructions[id]
    }
}

impl<S: Stage> Index<Idx<Label<S>>> for Body<S> {
    type Output = Label<S>;

    fn index(&self, id: Idx<Label<S>>) -> &Label<S> {
        &self.labels[id]
    }
}
