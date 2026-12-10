//! Where each part of a body is in the text.

use std::ops::Index;

use la_arena::{ArenaMap, Idx};
use ram_syntax::{AstPtr, TextRange, ast};

use crate::body::{Instruction, Label, Linked, Name, Stage, Unlinked};

/// Where each part of a [`Body`](crate::Body) is in the text, and what was
/// wrong with the parts that did not lower.
///
/// Positions change on almost every edit, so they live here and not in the
/// body.
#[derive(Debug, PartialEq, Eq)]
pub struct BodySourceMap<S: Stage = Linked> {
    pub(crate) instructions: ArenaMap<Idx<Instruction<S>>, AstPtr<ast::Instruction<'static>>>,
    pub(crate) labels: ArenaMap<Idx<Label<S>>, AstPtr<ast::LabelDef<'static>>>,
    pub(crate) diagnostics: Vec<BodyDiagnostic>,
}

/// The source map of one module's body.
pub type ModuleSourceMap = BodySourceMap<Unlinked>;

impl<S: Stage> Default for BodySourceMap<S> {
    fn default() -> Self {
        Self { instructions: ArenaMap::new(), labels: ArenaMap::new(), diagnostics: Vec::new() }
    }
}

impl<S: Stage> BodySourceMap<S> {
    /// The problems lowering found, in source order.
    pub fn diagnostics(&self) -> &[BodyDiagnostic] {
        &self.diagnostics
    }
}

impl<S: Stage> Index<Idx<Instruction<S>>> for BodySourceMap<S> {
    type Output = AstPtr<ast::Instruction<'static>>;

    fn index(&self, id: Idx<Instruction<S>>) -> &Self::Output {
        &self.instructions[id]
    }
}

impl<S: Stage> Index<Idx<Label<S>>> for BodySourceMap<S> {
    type Output = AstPtr<ast::LabelDef<'static>>;

    fn index(&self, id: Idx<Label<S>>) -> &Self::Output {
        &self.labels[id]
    }
}

/// A part of the program that lowering could not give a meaning.
///
/// Syntax errors are not here: the parse reports them, and the parts they
/// break lower to [`Broken`](crate::Broken) without a second report.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BodyDiagnostic {
    #[error("register {number} does not exist")]
    NotARegister { number: i64, at: AstPtr<ast::Operand<'static>> },

    #[error("`{name}` is not a number")]
    NotANumber { name: Name, at: AstPtr<ast::Operand<'static>> },

    #[error("this operand form is not supported")]
    Unsupported { at: AstPtr<ast::Operand<'static>> },

    #[error("undefined label `{name}`")]
    UndefinedLabel { name: Name, at: AstPtr<ast::Operand<'static>> },

    #[error("label `{name}` is already defined")]
    DuplicateLabel { name: Name, at: AstPtr<ast::LabelDef<'static>> },

    #[error("`{name}` is not defined")]
    UndefinedName { name: Name, at: AstPtr<ast::Operand<'static>> },

    #[error("`{name}` is a {found}, but a {expected} goes here")]
    WrongKind {
        name: Name,
        expected: &'static str,
        found: &'static str,
        at: AstPtr<ast::Operand<'static>>,
    },

    #[error("an index must be a number")]
    IndexNotANumber { at: AstPtr<ast::Index<'static>> },
}

impl BodyDiagnostic {
    /// A stable name for the problem, such as `ram::label::undefined`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotARegister { .. } => "ram::operand::no_such_register",
            Self::NotANumber { .. } => "ram::operand::not_a_number",
            Self::Unsupported { .. } => "ram::operand::unsupported",
            Self::UndefinedLabel { .. } => "ram::label::undefined",
            Self::UndefinedName { .. } => "ram::name::undefined",
            Self::WrongKind { .. } => "ram::name::wrong_kind",
            Self::DuplicateLabel { .. } => "ram::label::duplicate",
            Self::IndexNotANumber { .. } => "ram::operand::index_not_a_number",
        }
    }

    /// What to do about the problem, if there is a usual fix.
    pub fn help(&self) -> Option<String> {
        match self {
            Self::NotARegister { .. } => Some("registers run from 0 to 65535".to_owned()),
            Self::Unsupported { .. } => Some("write `=5`, `5`, `*5`, `2[3]` or a label".to_owned()),
            Self::UndefinedLabel { name, .. } => {
                Some(format!("define it with `{name}:` before an instruction"))
            }
            Self::DuplicateLabel { .. } => Some("rename one of the two labels".to_owned()),
            Self::UndefinedName { name, .. } => Some(format!(
                "define it with `{name}:`, `reg {name}` or `const {name} = 1`, or import it with `use`"
            )),
            Self::WrongKind { name, found: "constant", .. } => {
                Some(format!("write `={name}` for the constant's value"))
            }
            Self::WrongKind { .. } | Self::NotANumber { .. } | Self::IndexNotANumber { .. } => None,
        }
    }

    /// Where the problem is in the text.
    pub fn range(&self) -> TextRange {
        match self {
            Self::NotARegister { at, .. }
            | Self::NotANumber { at, .. }
            | Self::Unsupported { at }
            | Self::UndefinedLabel { at, .. }
            | Self::UndefinedName { at, .. }
            | Self::WrongKind { at, .. } => at.range(),
            Self::DuplicateLabel { at, .. } => at.range(),
            Self::IndexNotANumber { at } => at.range(),
        }
    }
}
