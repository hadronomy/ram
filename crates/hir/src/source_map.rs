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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, miette::Diagnostic)]
pub enum BodyDiagnostic {
    #[error("register {number} does not exist")]
    #[diagnostic(code(ram::operand::no_such_register), help("registers run from 0 to 65535"))]
    NotARegister { number: i64, at: AstPtr<ast::Operand<'static>> },

    #[error("`{name}` is not a number")]
    #[diagnostic(code(ram::operand::not_a_number))]
    NotANumber { name: Name, at: AstPtr<ast::Operand<'static>> },

    #[error("this operand form is not supported")]
    #[diagnostic(code(ram::operand::unsupported), help("write `=5`, `5`, `*5`, `2[3]` or a label"))]
    Unsupported { at: AstPtr<ast::Operand<'static>> },

    #[error("undefined label `{name}`")]
    #[diagnostic(
        code(ram::label::undefined),
        help("define it with `{name}:` before an instruction")
    )]
    UndefinedLabel { name: Name, at: AstPtr<ast::Operand<'static>> },

    #[error("label `{name}` is already defined")]
    #[diagnostic(code(ram::label::duplicate), help("rename one of the two labels"))]
    DuplicateLabel { name: Name, at: AstPtr<ast::LabelDef<'static>> },

    #[error("an index must be a number")]
    #[diagnostic(code(ram::operand::index_not_a_number))]
    IndexNotANumber { at: AstPtr<ast::Index<'static>> },
}

impl BodyDiagnostic {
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
