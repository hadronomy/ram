//! AST to HIR lowering
//!
//! This module handles the conversion from AST to HIR.
//! It extracts semantic information from the AST and builds
//! the HIR representation.

use std::collections::HashMap;
use std::ops::Range;

use base_db::input::FileId;
use hir_def::item_tree::ItemTree;
use ram_syntax::TextRange;
use ram_syntax::ast::{self, AstNode, AstToken, HasName};
use tracing::{error, warn};

use crate::body::{
    AddressingMode, ArrayAccess, Body, Expr, ExprKind, Instruction, InstructionCall, Label,
    LabelRef, Literal, MemoryRef,
};
use crate::expr::ExprId;
use crate::ids::{DefId, LocalDefId};

/// Errors that can occur during HIR lowering.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HirError {
    #[error("this instruction has no opcode")]
    MissingOpcode(TextRange),
    #[error("this operand has no value")]
    MissingOperandValue(TextRange),
    #[error("this number does not fit in 64 bits")]
    InvalidNumber(TextRange),
    #[error("an index must be a number")]
    InvalidIndex(TextRange),
    #[error("label `{0}` is not in the item tree")]
    LabelNotFoundInItemTree(String, TextRange),
    #[error("label `{0}` ({1:?}) is not in the body")]
    LabelNotFoundInBody(String, LocalDefId),
}

impl HirError {
    /// Where the error is in the source, when it has a place.
    pub fn range(&self) -> Option<TextRange> {
        match self {
            Self::MissingOpcode(range)
            | Self::MissingOperandValue(range)
            | Self::InvalidNumber(range)
            | Self::InvalidIndex(range)
            | Self::LabelNotFoundInItemTree(_, range) => Some(*range),
            Self::LabelNotFoundInBody(..) => None,
        }
    }
}

/// A collector for lowering AST to HIR.
/// It builds the HIR Body by processing an ItemTree and an AST Program.
pub struct HirCollector {
    /// The body being built.
    body: Body,

    /// Map of label names to their definition IDs (global). Populated from ItemTree.
    label_defs: HashMap<String, DefId>,

    /// Map of label names to their local IDs within the current body. Populated from ItemTree.
    label_name_to_local_id: HashMap<String, LocalDefId>,

    /// Next available expression ID.
    next_expr_id: u32,

    /// Next available local definition ID (used for instructions).
    next_local_id: u32,
}

impl HirCollector {
    /// Create a new HIR collector, initializing labels from the ItemTree.
    pub fn new(owner: DefId, file_id: FileId, item_tree: &ItemTree) -> Self {
        let mut label_defs = HashMap::new();
        let mut label_name_to_local_id = HashMap::new();
        let mut labels = Vec::new();

        // Pre-populate labels from ItemTree
        for label_def in &item_tree.labels {
            // Assume ItemTreeId corresponds to the LocalDefId for labels within this file.
            let local_id = LocalDefId(label_def.id.0);
            let def_id = DefId { file_id, local_id };

            label_defs.insert(label_def.name.clone(), def_id);
            label_name_to_local_id.insert(label_def.name.clone(), local_id);

            // Use a default span for now
            let span = 0..0;

            labels.push(Label {
                id: local_id,
                name: label_def.name.clone(),
                instruction_id: None, // To be filled during AST lowering
                span,
            });
        }

        Self {
            body: Body { owner, exprs: Vec::new(), instructions: Vec::new(), labels },
            label_defs,
            label_name_to_local_id,
            next_expr_id: 0,
            // Start local IDs for instructions after the highest ID used by ItemTree items?
            // Or just start from 0? Let's start from 0 for simplicity, assuming no overlap needed.
            next_local_id: 0,
        }
    }

    /// Generate a new unique expression ID.
    fn next_expr_id(&mut self) -> ExprId {
        let id = ExprId(self.next_expr_id);
        self.next_expr_id += 1;
        id
    }

    /// Generate a new unique local definition ID for instructions.
    fn next_instruction_local_id(&mut self) -> LocalDefId {
        let id = LocalDefId(self.next_local_id);
        self.next_local_id += 1;
        id
    }

    /// Lowers the statements of a file and links each label to the
    /// instruction it names: the one on its line, or the next one below it.
    pub fn lower_program_body(&mut self, file: ast::SourceFile<'_>) -> Result<(), HirError> {
        let mut pending_labels: Vec<String> = Vec::new();
        let mut last_instruction_id: Option<LocalDefId> = None;

        for statement in file.statements() {
            if let Some(label_def) = statement.label_def() {
                let name = label_def.name().map_or("", |name| name.text()).to_owned();
                if !self.label_name_to_local_id.contains_key(&name) {
                    error!("Label '{}' found in AST but not in ItemTree", name);
                    return Err(HirError::LabelNotFoundInItemTree(
                        name,
                        label_def.syntax().text_range(),
                    ));
                }
                pending_labels.push(name);
            }

            if let Some(instruction) = statement.instruction() {
                let instr_local_id = self.next_instruction_local_id();
                let mut hir_instruction = self.lower_instruction(instruction, instr_local_id)?;
                hir_instruction.label_name = pending_labels.first().cloned();
                for label_name in pending_labels.drain(..) {
                    self.link_label_to_instruction(&label_name, instr_local_id)?;
                }
                self.body.instructions.push(hir_instruction);
                last_instruction_id = Some(instr_local_id);
            }
        }

        // Labels after the last instruction name that instruction.
        for label_name in pending_labels {
            if let Some(last_id) = last_instruction_id {
                self.link_label_to_instruction(&label_name, last_id)?;
            } else {
                warn!(
                    "Label '{}' found at the end of the file with no instructions to link to",
                    label_name
                );
            }
        }

        Ok(())
    }

    /// Links a label (identified by name) to the given instruction ID.
    fn link_label_to_instruction(
        &mut self,
        label_name: &str,
        instr_local_id: LocalDefId,
    ) -> Result<(), HirError> {
        let Some(label_local_id) = self.label_name_to_local_id.get(label_name).copied() else {
            // This case should be prevented by the check in lower_program_body,
            // but handle defensively.
            error!(
                "Internal error: Label name '{}' present but not found in local ID map.",
                label_name
            );
            // Or return a more specific internal error?
            return Err(HirError::LabelNotFoundInBody(
                label_name.to_string(),
                LocalDefId(u32::MAX),
            )); // Placeholder ID
        };

        let Some(label_in_body) = self.body.labels.iter_mut().find(|l| l.id == label_local_id)
        else {
            // This indicates an internal inconsistency.
            error!(
                "Label '{}' (ID {:?}) not found in body.labels during linking",
                label_name, label_local_id
            );
            return Err(HirError::LabelNotFoundInBody(label_name.to_string(), label_local_id));
        };

        // Link the label to this instruction's ID.
        label_in_body.instruction_id = Some(instr_local_id);
        Ok(())
    }

    /// Lower an AST Instruction to a HIR Instruction.
    fn lower_instruction(
        &mut self,
        instruction: ast::Instruction<'_>,
        instr_local_id: LocalDefId,
    ) -> Result<Instruction, HirError> {
        let opcode = instruction
            .mnemonic()
            .ok_or_else(|| HirError::MissingOpcode(instruction.syntax().text_range()))?
            .text()
            .to_uppercase();

        let mut operand_exprs = Vec::new();
        if let Some(operand) = instruction.operand() {
            match self.lower_operand(operand) {
                Ok(expr) => operand_exprs.push(expr),
                // The parser reports these, so the instruction lowers as if
                // it had no operand and the rest of the program still lowers.
                Err(HirError::MissingOperandValue(_) | HirError::InvalidNumber(_)) => {}
                Err(error) => return Err(error),
            }
        }

        // The HIR Instruction currently only stores the first operand's ExprId.
        let first_operand_expr_id = operand_exprs.first().copied();

        let call_expr_id = self.next_expr_id();
        let span = span(instruction);
        self.body.exprs.push(Expr {
            id: call_expr_id,
            kind: ExprKind::InstructionCall(InstructionCall {
                opcode: opcode.clone(),
                operands: operand_exprs,
            }),
            span: span.clone(),
        });

        Ok(Instruction {
            id: instr_local_id,
            opcode,
            operand: first_operand_expr_id,
            label_name: None, // Set by the caller.
            span,
        })
    }

    /// Lower an AST Operand to a HIR Expression, returning its ExprId.
    fn lower_operand(&mut self, operand: ast::Operand<'_>) -> Result<ExprId, HirError> {
        let (exprs, next_expr_id) = (self.body.exprs.len(), self.next_expr_id);
        let lowered = self.lower_operand_value(operand);
        if lowered.is_err() {
            self.body.exprs.truncate(exprs);
            self.next_expr_id = next_expr_id;
        }
        lowered
    }

    fn lower_operand_value(&mut self, operand: ast::Operand<'_>) -> Result<ExprId, HirError> {
        // Reserve the id first, so that it matches this expression's index in
        // `self.body.exprs` even though lowering the value pushes more.
        let expr_id = self.next_expr_id();
        let span = span(operand);
        self.body.exprs.push(Expr {
            id: expr_id,
            kind: ExprKind::Literal(Literal::Int(0)),
            span: span.clone(),
        });

        let mode = match operand {
            ast::Operand::Immediate(_) => AddressingMode::Immediate,
            ast::Operand::Direct(_) => AddressingMode::Direct,
            ast::Operand::Indirect(_) => AddressingMode::Indirect,
        };
        let value = operand
            .value()
            .ok_or_else(|| HirError::MissingOperandValue(operand.syntax().text_range()))?;
        let kind = match value {
            ast::Value::Literal(literal) => {
                let number = number(literal)?;
                match mode {
                    AddressingMode::Immediate => ExprKind::Literal(Literal::Int(number)),
                    AddressingMode::Direct | AddressingMode::Indirect => {
                        let address = self.create_literal_expr(Literal::Int(number));
                        ExprKind::MemoryRef(MemoryRef { mode, address })
                    }
                }
            }
            ast::Value::NameRef(name) => self.lower_identifier_operand(name.text(), mode),
            ast::Value::Indexed(indexed) => self.lower_indexed(indexed, mode)?,
        };

        self.body.exprs[expr_id.0 as usize] = Expr { id: expr_id, kind, span };
        Ok(expr_id)
    }

    /// Lowers a label used as an operand value.
    fn lower_identifier_operand(&mut self, ident: &str, mode: AddressingMode) -> ExprKind {
        if let Some(def_id) = self.label_defs.get(ident).copied() {
            return match mode {
                // `LOAD label` or `LOAD =label`
                AddressingMode::Direct | AddressingMode::Immediate => {
                    ExprKind::LabelRef(LabelRef { label_id: def_id })
                }
                // `LOAD *label`
                AddressingMode::Indirect => {
                    let address = self.create_label_ref_expr(def_id);
                    ExprKind::MemoryRef(MemoryRef { mode, address })
                }
            };
        }
        // An unknown name stays a name, so that later passes can report it.
        warn!("{:?} operand identifier '{}' not found in known labels.", mode, ident);
        match mode {
            AddressingMode::Direct | AddressingMode::Indirect => {
                ExprKind::Literal(Literal::Label(ident.to_owned()))
            }
            AddressingMode::Immediate => ExprKind::Literal(Literal::String(ident.to_owned())),
        }
    }

    /// Adds a literal expression that has no source of its own.
    fn create_literal_expr(&mut self, literal: Literal) -> ExprId {
        let id = self.next_expr_id();
        self.body.exprs.push(Expr { id, kind: ExprKind::Literal(literal), span: 0..0 });
        id
    }

    /// Adds a label reference expression that has no source of its own.
    fn create_label_ref_expr(&mut self, label_id: DefId) -> ExprId {
        let id = self.next_expr_id();
        self.body.exprs.push(Expr { id, kind: ExprKind::LabelRef(LabelRef { label_id }), span: 0..0 });
        id
    }

    /// Lowers `2[3]`: the heap cell at the base plus the value of the index
    /// register.
    fn lower_indexed(
        &mut self,
        indexed: ast::Indexed<'_>,
        mode: AddressingMode,
    ) -> Result<ExprKind, HirError> {
        let missing = || HirError::MissingOperandValue(indexed.syntax().text_range());
        let array = match indexed.base().ok_or_else(missing)? {
            ast::Atom::Literal(literal) => self.create_literal_expr(Literal::Int(number(literal)?)),
            ast::Atom::NameRef(name) => match self.label_defs.get(name.text()).copied() {
                Some(def_id) => self.create_label_ref_expr(def_id),
                None => self.create_literal_expr(Literal::Label(name.text().to_owned())),
            },
        };

        let index_node = indexed.index().ok_or_else(missing)?;
        let index = match index_node.atom() {
            Some(ast::Atom::Literal(literal)) => {
                self.create_literal_expr(Literal::Int(number(literal)?))
            }
            Some(ast::Atom::NameRef(_)) | None => {
                return Err(HirError::InvalidIndex(index_node.syntax().text_range()));
            }
        };

        let access = ArrayAccess { array, index };
        let address = self.next_expr_id();
        self.body.exprs.push(Expr {
            id: address,
            kind: ExprKind::ArrayAccess(access.clone()),
            span: span(index_node),
        });
        Ok(match mode {
            AddressingMode::Direct | AddressingMode::Indirect => {
                ExprKind::MemoryRef(MemoryRef { mode, address })
            }
            AddressingMode::Immediate => ExprKind::ArrayAccess(access),
        })
    }

    /// Finish building the body and return it.
    pub fn finish(self) -> Body {
        self.body
    }
}

fn number(literal: ast::Literal<'_>) -> Result<i64, HirError> {
    literal.value().ok_or_else(|| HirError::InvalidNumber(literal.syntax().text_range()))
}

fn span<'a>(node: impl AstNode<'a>) -> Range<usize> {
    node.syntax().text_range().into()
}

/// Lowers a source file to a HIR body, using the labels of its ItemTree.
pub fn lower_program(
    file: ast::SourceFile<'_>,
    owner: DefId,
    file_id: FileId,
    item_tree: &ItemTree,
) -> Result<Body, HirError> {
    let mut collector = HirCollector::new(owner, file_id, item_tree);
    collector.lower_program_body(file)?;
    Ok(collector.finish())
}
