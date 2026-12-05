//! Where each part of a body is in the text.

use std::ops::Index;

use la_arena::ArenaMap;
use ram_syntax::{AstPtr, TextRange, ast};

use crate::body::{InstructionId, LabelId, Name};

/// Where each part of a [`Body`](crate::Body) is in the text, and what was
/// wrong with the parts that did not lower.
///
/// Positions change on almost every edit, so they live here and not in the
/// body.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BodySourceMap {
    pub(crate) instructions: ArenaMap<InstructionId, AstPtr<ast::Instruction<'static>>>,
    pub(crate) labels: ArenaMap<LabelId, AstPtr<ast::LabelDef<'static>>>,
    pub(crate) diagnostics: Vec<BodyDiagnostic>,
}

impl BodySourceMap {
    /// The problems lowering found, in source order.
    pub fn diagnostics(&self) -> &[BodyDiagnostic] {
        &self.diagnostics
    }
}

impl Index<InstructionId> for BodySourceMap {
    type Output = AstPtr<ast::Instruction<'static>>;

    fn index(&self, id: InstructionId) -> &Self::Output {
        &self.instructions[id]
    }
}

impl Index<LabelId> for BodySourceMap {
    type Output = AstPtr<ast::LabelDef<'static>>;

    fn index(&self, id: LabelId) -> &Self::Output {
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
            Self::NotANumber { .. } | Self::IndexNotANumber { .. } => None,
        }
    }

    /// Where the problem is in the text.
    pub fn range(&self) -> TextRange {
        match self {
            Self::NotARegister { at, .. }
            | Self::NotANumber { at, .. }
            | Self::Unsupported { at }
            | Self::UndefinedLabel { at, .. } => at.range(),
            Self::DuplicateLabel { at, .. } => at.range(),
            Self::IndexNotANumber { at } => at.range(),
        }
    }
}
