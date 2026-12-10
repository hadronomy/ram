//! From a module's syntax tree to its body, with names resolved through the
//! module's scope.

use std::collections::HashMap;

use base_db::{Db, File, Package};
use ram_core::{Operand, Register};
use ram_syntax::AstPtr;
use ram_syntax::ast::{self, AstToken, HasName};

use crate::FileExt as _;
use crate::body::{
    Broken, Instruction, Label, LabelRef, ModuleBody, ModuleLabelId, Name, RegisterRef,
};
use crate::def_map::{Def, DefMap, ModuleId};
use crate::item_tree::ItemKind;
use crate::source_map::{BodyDiagnostic, ModuleSourceMap};

/// A file of a package, as a module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Module {
    pub package: Package,
    pub file: File,
}

type ModuleOperand = Operand<LabelRef, RegisterRef>;

/// What a name in an operand refers to.
enum Resolved {
    Label(LabelRef),
    Register(RegisterRef),
    Const(Option<i64>),
    Module,
}

impl Resolved {
    fn what(&self) -> &'static str {
        match self {
            Self::Label(_) => "label",
            Self::Register(_) => "register",
            Self::Const(_) => "constant",
            Self::Module => "module",
        }
    }
}

/// Lowers module `module` of `def_map`. Lowering never fails: a part that has
/// no meaning lowers to [`Broken`], and the source map says why.
pub(crate) fn lower_module(
    db: &dyn Db,
    def_map: &DefMap,
    module: ModuleId,
    file: ast::SourceFile<'_>,
) -> (ModuleBody, ModuleSourceMap) {
    let mut lowerer = Lowerer {
        db,
        def_map,
        module,
        body: ModuleBody::default(),
        source_map: ModuleSourceMap::default(),
        labels: HashMap::new(),
    };
    lowerer.collect_labels(file);
    lowerer.lower_statements(file);
    (lowerer.body, lowerer.source_map)
}

struct Lowerer<'a, 'db> {
    db: &'db dyn Db,
    def_map: &'db DefMap,
    module: ModuleId,
    body: ModuleBody,
    source_map: ModuleSourceMap,
    /// The first label of each name. The def map reports the others.
    labels: HashMap<&'a str, ModuleLabelId>,
}

impl<'a> Lowerer<'a, '_> {
    /// Labels may be used above the line that defines them, so all of them
    /// are known before any operand lowers.
    fn collect_labels(&mut self, file: ast::SourceFile<'a>) {
        for statement in file.statements() {
            let Some(label) = statement.label_def() else { continue };
            let Some(name) = label.name() else { continue };
            if self.labels.contains_key(name.text()) {
                continue;
            }
            let id = self.body.labels.alloc(Label { name: Name::new(name.text()), target: None });
            self.source_map.labels.insert(id, AstPtr::new(label));
            self.labels.insert(name.text(), id);
        }
    }

    /// Each label names the instruction on its line, or the next one below.
    fn lower_statements(&mut self, file: ast::SourceFile<'a>) {
        let mut pending: Vec<ModuleLabelId> = Vec::new();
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

    fn lower_operand(&mut self, operand: ast::Operand<'a>) -> Result<ModuleOperand, Broken> {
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
            (_, ast::Value::NameRef(name)) => {
                let resolved = self.resolve(name, at)?;
                match (operand, resolved) {
                    (
                        ast::Operand::Immediate(_) | ast::Operand::Direct(_),
                        Resolved::Label(label),
                    ) => Ok(Operand::Label(label)),
                    (ast::Operand::Immediate(_), Resolved::Const(value)) => {
                        value.map(Operand::Immediate).ok_or(Broken)
                    }
                    (ast::Operand::Direct(_), Resolved::Register(register)) => {
                        Ok(Operand::Direct(register))
                    }
                    (ast::Operand::Indirect(_), Resolved::Register(register)) => {
                        Ok(Operand::Indirect(register))
                    }
                    (ast::Operand::Immediate(_), resolved) => {
                        Err(self.wrong(name, "number", &resolved, at))
                    }
                    (_, resolved) => Err(self.wrong(name, "register", &resolved, at)),
                }
            }
            (ast::Operand::Direct(_), ast::Value::Indexed(indexed)) => {
                self.lower_indexed(indexed, at)
            }
            _ => Err(self.diagnose(BodyDiagnostic::Unsupported { at })),
        }
    }

    /// `2[3]`, `ARRAY[i]`: the heap cell at the base plus the value in the
    /// index register.
    fn lower_indexed(
        &mut self,
        indexed: ast::Indexed<'a>,
        at: AstPtr<ast::Operand<'static>>,
    ) -> Result<ModuleOperand, Broken> {
        let base = match indexed.base().ok_or(Broken)? {
            ast::Atom::Literal(literal) => number(literal)?,
            ast::Atom::NameRef(name) => match self.resolve(name, at)? {
                Resolved::Const(value) => value.ok_or(Broken)?,
                resolved => return Err(self.wrong(name, "number", &resolved, at)),
            },
        };
        let index = indexed.index().ok_or(Broken)?;
        let index = match index.atom().ok_or(Broken)? {
            ast::Atom::Literal(literal) => self.register(number(literal)?, at)?,
            ast::Atom::NameRef(name) => match self.resolve(name, at)? {
                Resolved::Register(register) => register,
                resolved => return Err(self.wrong(name, "register", &resolved, at)),
            },
        };
        Ok(Operand::Indexed { base, index })
    }

    /// Looks `name` up in the module's scope.
    fn resolve(
        &mut self,
        name: ast::NameRef<'a>,
        at: AstPtr<ast::Operand<'static>>,
    ) -> Result<Resolved, Broken> {
        let module = &self.def_map[self.module];
        let Some(binding) = module.scope.get(name.text()) else {
            // A name that a failed `use` line names already has its error at
            // the import. A second one at each use only adds noise.
            let tree = module.file.item_tree(self.db);
            if tree
                .imports()
                .any(|(_, import)| import.name().is_some_and(|it| it.as_str() == name.text()))
            {
                return Err(Broken);
            }
            let name = Name::new(name.text());
            return Err(self.diagnose(BodyDiagnostic::UndefinedName { name, at }));
        };
        let (target, item) = match binding.def {
            Def::Module(_) => return Ok(Resolved::Module),
            Def::Item(target, item) => (target, item),
        };
        let file = self.def_map[target].file;
        let item = &file.item_tree(self.db)[item];
        Ok(match item.kind {
            // The scope and the label map come from the same tree, so the
            // first label of every name is in both.
            ItemKind::Label if target == self.module => Resolved::Label(LabelRef::Local(
                *self.labels.get(item.name.as_str()).ok_or(Broken)?,
            )),
            ItemKind::Label => Resolved::Label(LabelRef::Foreign { file, name: item.name.clone() }),
            ItemKind::Register { .. } => {
                Resolved::Register(RegisterRef::Named { file, name: item.name.clone() })
            }
            ItemKind::Const { value } => Resolved::Const(value),
        })
    }

    fn wrong(
        &mut self,
        name: ast::NameRef<'_>,
        expected: &'static str,
        found: &Resolved,
        at: AstPtr<ast::Operand<'static>>,
    ) -> Broken {
        let name = Name::new(name.text());
        self.diagnose(BodyDiagnostic::WrongKind { name, expected, found: found.what(), at })
    }

    fn register(
        &mut self,
        number: i64,
        at: AstPtr<ast::Operand<'static>>,
    ) -> Result<RegisterRef, Broken> {
        Register::try_from(number)
            .map(RegisterRef::Number)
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
