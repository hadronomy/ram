//! From a syntax tree to a body and its source map.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use ram_core::{Operand, Register};
use ram_syntax::AstPtr;
use ram_syntax::ast::{self, AstToken, HasName};

use crate::body::{Body, Broken, Instruction, Label, LabelId, Name};
use crate::source_map::{BodyDiagnostic, BodySourceMap};

/// Lowers a file. Lowering never fails: a part that has no meaning lowers to
/// [`Broken`], and the source map says why.
pub fn lower(file: ast::SourceFile<'_>) -> (Body, BodySourceMap) {
    let mut lowerer = Lowerer::default();
    lowerer.collect_labels(file);
    lowerer.lower_statements(file);
    (lowerer.body, lowerer.source_map)
}

#[derive(Default)]
struct Lowerer<'a> {
    body: Body,
    source_map: BodySourceMap,
    labels: HashMap<&'a str, LabelId>,
}

impl<'a> Lowerer<'a> {
    /// Labels may be used above the line that defines them, so all of them
    /// are known before any operand lowers.
    fn collect_labels(&mut self, file: ast::SourceFile<'a>) {
        for statement in file.statements() {
            let Some(label) = statement.label_def() else { continue };
            let Some(name) = label.name() else { continue };
            let ptr = AstPtr::new(label);
            match self.labels.entry(name.text()) {
                Entry::Occupied(_) => {
                    let name = Name::new(name.text());
                    self.diagnose(BodyDiagnostic::DuplicateLabel { name, at: ptr });
                }
                Entry::Vacant(entry) => {
                    let label = Label { name: Name::new(name.text()), target: None };
                    let id = self.body.labels.alloc(label);
                    self.source_map.labels.insert(id, ptr);
                    entry.insert(id);
                }
            }
        }
    }

    /// Each label names the instruction on its line, or the next one below.
    fn lower_statements(&mut self, file: ast::SourceFile<'a>) {
        let mut pending: Vec<LabelId> = Vec::new();
        for (i, statement) in file.statements().enumerate() {
            if i.is_multiple_of(1024) {
                base_db::checkpoint();
            }
            if let Some(label) = statement.label_def()
                && let Some(name) = label.name()
                && let Some(&id) = self.labels.get(name.text())
                && self.source_map.labels[id] == AstPtr::new(label)
            {
                pending.push(id);
            }
            let Some(instruction) = statement.instruction() else { continue };
            let operand = instruction.operand().map(|operand| self.lower_operand(operand));
            let mnemonic = instruction.mnemonic().map_or_default(AstToken::text);
            let id = self
                .body
                .instructions
                .alloc(Instruction { mnemonic: Name::uppercase(mnemonic), operand });
            self.source_map.instructions.insert(id, AstPtr::new(instruction));
            for label in pending.drain(..) {
                self.body.labels[label].target = Some(id);
            }
        }
    }

    fn lower_operand(&mut self, operand: ast::Operand<'a>) -> Result<Operand<LabelId>, Broken> {
        let at = AstPtr::new(operand);
        // A missing value or a number too large for 64 bits is a syntax
        // error, which the parse already reports.
        let value = operand.value().ok_or(Broken)?;
        match (operand, value) {
            (ast::Operand::Immediate(_), ast::Value::Literal(literal)) => {
                Ok(Operand::Immediate(number(literal)?))
            }
            (ast::Operand::Direct(_), ast::Value::Literal(literal)) => {
                self.register(number(literal)?, at).map(Operand::Direct)
            }
            (ast::Operand::Indirect(_), ast::Value::Literal(literal)) => {
                self.register(number(literal)?, at).map(Operand::Indirect)
            }
            (ast::Operand::Immediate(_) | ast::Operand::Direct(_), ast::Value::NameRef(name))
                if let Some(&label) = self.labels.get(name.text()) =>
            {
                Ok(Operand::Label(label))
            }
            (ast::Operand::Immediate(_), ast::Value::NameRef(name)) => {
                Err(self.diagnose(BodyDiagnostic::NotANumber { name: Name::new(name.text()), at }))
            }
            (_, ast::Value::NameRef(name)) if !self.labels.contains_key(name.text()) => {
                let name = Name::new(name.text());
                Err(self.diagnose(BodyDiagnostic::UndefinedLabel { name, at }))
            }
            (ast::Operand::Direct(_), ast::Value::Indexed(indexed)) => {
                self.lower_indexed(indexed, at)
            }
            _ => Err(self.diagnose(BodyDiagnostic::Unsupported { at })),
        }
    }

    /// `2[3]`: the heap cell at 2 plus the value in register 3.
    fn lower_indexed(
        &mut self,
        indexed: ast::Indexed<'a>,
        at: AstPtr<ast::Operand<'static>>,
    ) -> Result<Operand<LabelId>, Broken> {
        let base = match indexed.base().ok_or(Broken)? {
            ast::Atom::Literal(literal) => number(literal)?,
            ast::Atom::NameRef(_) => return Err(self.diagnose(BodyDiagnostic::Unsupported { at })),
        };
        let index = indexed.index().ok_or(Broken)?;
        let Some(ast::Atom::Literal(literal)) = index.atom() else {
            let at = AstPtr::new(index);
            return Err(self.diagnose(BodyDiagnostic::IndexNotANumber { at }));
        };
        let index = self.register(number(literal)?, at)?;
        Ok(Operand::Indexed { base, index })
    }

    fn register(
        &mut self,
        number: i64,
        at: AstPtr<ast::Operand<'static>>,
    ) -> Result<Register, Broken> {
        Register::try_from(number)
            .map_err(|_| self.diagnose(BodyDiagnostic::NotARegister { number, at }))
    }

    /// Records `diagnostic` and gives back the `Broken` that the part lowers to.
    fn diagnose(&mut self, diagnostic: BodyDiagnostic) -> Broken {
        self.source_map.diagnostics.push(diagnostic);
        Broken
    }
}

/// A literal's value. A number too large for 64 bits is a syntax error, which
/// the parse already reports.
fn number(literal: ast::Literal<'_>) -> Result<i64, Broken> {
    literal.value().ok_or(Broken)
}
