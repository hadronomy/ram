//! Every module of a package, and every name in scope in each one.
//!
//! Resolution takes one pass. Globs are never re-exported, so a glob can
//! never bring in a name that another glob needs, and nothing has to run
//! again until it stops changing, as rust-analyzer's collector must. Only a
//! chain of `pub use` lines needs care: it is followed to its end, and a
//! chain that comes back to itself is an error.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use base_db::{Db, File, ModulePath, ModulePathError, Package};
use la_arena::{Arena, ArenaMap, Idx};
use ram_syntax::TextRange;

use crate::FileExt as _;
use crate::body::Name;
use crate::item_tree::{ImportId, ItemId, ItemKind, ItemTree, Visibility};

pub type ModuleId = Idx<ModuleData>;

/// The modules of a package and their scopes.
#[derive(Debug, PartialEq, Eq)]
pub struct DefMap {
    modules: Arena<ModuleData>,
    by_path: HashMap<ModulePath, ModuleId>,
    entry: Option<ModuleId>,
    diagnostics: Vec<DefDiagnostic>,
}

/// One file of the package that has a module path.
#[derive(Debug, PartialEq, Eq)]
pub struct ModuleData {
    pub path: ModulePath,
    pub file: File,
    pub scope: Scope,
}

/// The names a module can use, and what each one is.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Scope {
    names: BTreeMap<Name, Binding>,
}

impl Scope {
    pub fn get(&self, name: &str) -> Option<&Binding> {
        self.names.get(name)
    }

    /// Every name, sorted.
    pub fn iter(&self) -> impl Iterator<Item = (&Name, &Binding)> {
        self.names.iter()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub def: Def,
    /// Whether the name is part of what the module exports. A name a glob
    /// brought in is never exported, whatever the glob's visibility.
    pub visibility: Visibility,
    pub source: BindingSource,
}

/// How a name came into a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingSource {
    /// The module defines it.
    Item,
    /// `use a::x`.
    Import(ImportId),
    /// `use a::*`.
    Glob(ImportId),
}

/// What a name refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Def {
    /// A label, register or constant of a module.
    Item(ModuleId, ItemId),
    /// A whole module, from `use sort::insertion`.
    Module(ModuleId),
}

impl DefMap {
    pub fn modules(&self) -> impl ExactSizeIterator<Item = (ModuleId, &ModuleData)> {
        self.modules.iter()
    }

    pub fn module(&self, path: &ModulePath) -> Option<ModuleId> {
        self.by_path.get(path).copied()
    }

    pub fn module_of(&self, file: File) -> Option<ModuleId> {
        self.modules.iter().find(|(_, module)| module.file == file).map(|(id, _)| id)
    }

    /// The module where the program starts. `None` when the entry file is
    /// missing or has no module path.
    pub fn entry(&self) -> Option<ModuleId> {
        self.entry
    }

    /// Problems with module paths and imports, in module order.
    pub fn diagnostics(&self) -> &[DefDiagnostic] {
        &self.diagnostics
    }
}

impl std::ops::Index<ModuleId> for DefMap {
    type Output = ModuleData;

    fn index(&self, id: ModuleId) -> &ModuleData {
        &self.modules[id]
    }
}

/// A problem the def map found, in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefDiagnostic {
    pub file: File,
    pub kind: DefDiagnosticKind,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DefDiagnosticKind {
    #[error("this file is not a module: {0}")]
    NoModulePath(ModulePathError),

    #[error("`{name}` is defined more than once in this module")]
    Duplicate { name: Name, at: Site },

    #[error("`{path}` does not exist")]
    Unresolved { path: String, import: ImportId },

    #[error("`{name}` is private to `{module}`")]
    Private { name: Name, module: ModulePath, import: ImportId },

    #[error("this import re-exports itself through a chain of `pub use`")]
    Cycle { import: ImportId },

    #[error("`{name}` comes from two globs, which name different things")]
    GlobConflict { name: Name, import: ImportId },

    #[error("a glob is never re-exported, so `pub` does nothing here")]
    PublicGlob { import: ImportId },
}

/// Where in a file a diagnostic is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Site {
    Item(ItemId),
    Import(ImportId),
}

impl DefDiagnostic {
    /// A stable name for the problem, such as `ram::import::unresolved`.
    pub fn code(&self) -> &'static str {
        match self.kind {
            DefDiagnosticKind::NoModulePath(_) => "ram::module::no_path",
            DefDiagnosticKind::Duplicate { .. } => "ram::name::duplicate",
            DefDiagnosticKind::Unresolved { .. } => "ram::import::unresolved",
            DefDiagnosticKind::Private { .. } => "ram::import::private",
            DefDiagnosticKind::Cycle { .. } => "ram::import::cycle",
            DefDiagnosticKind::GlobConflict { .. } => "ram::import::glob_conflict",
            DefDiagnosticKind::PublicGlob { .. } => "ram::import::public_glob",
        }
    }

    /// What to do about the problem, if there is a usual fix.
    pub fn help(&self) -> Option<String> {
        match &self.kind {
            DefDiagnosticKind::NoModulePath(_) => Some(
                "name each directory and the file with a letter, then letters, digits or `_`"
                    .to_owned(),
            ),
            DefDiagnosticKind::Duplicate { .. } => Some("rename one of them".to_owned()),
            DefDiagnosticKind::Private { name, .. } => {
                Some(format!("write `pub` before the definition of `{name}`"))
            }
            DefDiagnosticKind::Unresolved { .. } => {
                Some("paths start at the package root, as in `use sort::insertion`".to_owned())
            }
            DefDiagnosticKind::PublicGlob { .. } => {
                Some("re-export each name with its own `pub use`".to_owned())
            }
            DefDiagnosticKind::Cycle { .. } | DefDiagnosticKind::GlobConflict { .. } => None,
        }
    }

    /// Where the problem is in its file. A file that is not a module has no
    /// better place than its start.
    pub fn range(&self, db: &dyn Db) -> TextRange {
        let source_map = self.file.item_source_map(db);
        let site = match self.kind {
            DefDiagnosticKind::NoModulePath(_) => return TextRange::default(),
            DefDiagnosticKind::Duplicate { at, .. } => at,
            DefDiagnosticKind::Unresolved { import, .. }
            | DefDiagnosticKind::Private { import, .. }
            | DefDiagnosticKind::Cycle { import }
            | DefDiagnosticKind::GlobConflict { import, .. }
            | DefDiagnosticKind::PublicGlob { import } => Site::Import(import),
        };
        match site {
            Site::Item(item) => source_map[item].range(),
            Site::Import(import) => source_map[import].range(),
        }
    }
}

/// Builds the def map of `package`. It reads each file's item tree and no
/// other part of the file.
pub(crate) fn def_map(db: &dyn Db, package: Package) -> DefMap {
    let mut collector = Collector {
        modules: Arena::new(),
        by_path: HashMap::new(),
        trees: ArenaMap::new(),
        imports: HashMap::new(),
        diagnostics: Vec::new(),
    };
    for (file, path) in package.module_paths(db) {
        match path {
            Ok(path) => {
                let id = collector.modules.alloc(ModuleData {
                    path: path.clone(),
                    file: *file,
                    scope: Scope::default(),
                });
                collector.by_path.insert(path.clone(), id);
                collector.trees.insert(id, file.item_tree(db));
            }
            Err(error) => collector.diagnostics.push(DefDiagnostic {
                file: *file,
                kind: DefDiagnosticKind::NoModulePath(error.clone()),
            }),
        }
    }
    let ids: Vec<ModuleId> = collector.modules.iter().map(|(id, _)| id).collect();
    for &module in &ids {
        collector.collect_items(module);
    }
    for &module in &ids {
        collector.collect_imports(module);
    }
    for &module in &ids {
        collector.collect_globs(module);
    }
    let entry = package.entry(db).and_then(|file| {
        collector.modules.iter().find(|(_, module)| module.file == file).map(|(id, _)| id)
    });
    DefMap {
        modules: collector.modules,
        by_path: collector.by_path,
        entry,
        diagnostics: collector.diagnostics,
    }
}

/// The state of a single import while the def map resolves it.
#[derive(Clone, Copy)]
enum ImportState {
    /// On the chain of imports being followed right now.
    Active,
    /// Resolved, or `None` when it failed and its error is reported.
    Done(Option<Def>),
}

/// Why a module does not export a name.
enum NotExported {
    Missing,
    Private,
    /// The name comes from an import that failed, which has its own error.
    Broken,
}

struct Collector<'db> {
    modules: Arena<ModuleData>,
    by_path: HashMap<ModulePath, ModuleId>,
    trees: ArenaMap<ModuleId, &'db ItemTree>,
    imports: HashMap<(ModuleId, ImportId), ImportState>,
    diagnostics: Vec<DefDiagnostic>,
}

impl<'db> Collector<'db> {
    fn tree(&self, module: ModuleId) -> &'db ItemTree {
        self.trees[module]
    }

    fn diagnose(&mut self, module: ModuleId, kind: DefDiagnosticKind) {
        self.diagnostics.push(DefDiagnostic { file: self.modules[module].file, kind });
    }

    /// The module's own items. The first definition of a name wins.
    fn collect_items(&mut self, module: ModuleId) {
        for (item, data) in self.tree(module).items() {
            let binding = Binding {
                def: Def::Item(module, item),
                visibility: data.visibility,
                source: BindingSource::Item,
            };
            if !self.bind(module, &data.name, binding) {
                let kind =
                    DefDiagnosticKind::Duplicate { name: data.name.clone(), at: Site::Item(item) };
                self.diagnose(module, kind);
            }
        }
    }

    /// `use a::x` lines. A name an item already has is a duplicate.
    fn collect_imports(&mut self, module: ModuleId) {
        for (import, data) in self.tree(module).imports() {
            let Some(name) = data.name() else { continue };
            let Some(def) = self.resolve(module, import) else { continue };
            let binding =
                Binding { def, visibility: data.visibility, source: BindingSource::Import(import) };
            if !self.bind(module, name, binding) {
                let kind =
                    DefDiagnosticKind::Duplicate { name: name.clone(), at: Site::Import(import) };
                self.diagnose(module, kind);
            }
        }
    }

    /// `use a::*` lines. Items and named imports win over globs, so a glob
    /// only fills names that are still free.
    fn collect_globs(&mut self, module: ModuleId) {
        for (import, data) in self.tree(module).imports() {
            if !data.glob {
                continue;
            }
            if data.visibility == Visibility::Public {
                self.diagnose(module, DefDiagnosticKind::PublicGlob { import });
            }
            let path: ModulePath = data.path.iter().map(|name| name.as_str().into()).collect();
            let Some(&target) = self.by_path.get(&path) else {
                let kind = DefDiagnosticKind::Unresolved { path: path.to_string(), import };
                self.diagnose(module, kind);
                continue;
            };
            for (name, def) in self.exports(target) {
                let binding = Binding {
                    def,
                    visibility: Visibility::Private,
                    source: BindingSource::Glob(import),
                };
                match self.modules[module].scope.names.get(&name) {
                    None => {
                        self.modules[module].scope.names.insert(name, binding);
                    }
                    Some(other)
                        if matches!(other.source, BindingSource::Glob(_)) && other.def != def =>
                    {
                        self.diagnose(module, DefDiagnosticKind::GlobConflict { name, import });
                    }
                    Some(_) => {}
                }
            }
        }
    }

    /// Adds `binding` unless the name is taken. `false` when it was.
    fn bind(&mut self, module: ModuleId, name: &Name, binding: Binding) -> bool {
        let names = &mut self.modules[module].scope.names;
        if names.contains_key(name) {
            return false;
        }
        names.insert(name.clone(), binding);
        true
    }

    /// What a glob of `module` brings in: its public items, and what its
    /// public single imports resolve to.
    fn exports(&mut self, module: ModuleId) -> Vec<(Name, Def)> {
        let tree = self.tree(module);
        let mut exports: Vec<(Name, Def)> = tree
            .items()
            .filter(|(_, item)| item.visibility == Visibility::Public)
            .map(|(id, item)| (item.name.clone(), Def::Item(module, id)))
            .collect();
        for (import, data) in tree.imports() {
            if data.visibility != Visibility::Public {
                continue;
            }
            if let Some(name) = data.name()
                && let Some(def) = self.resolve(module, import)
            {
                exports.push((name.clone(), def));
            }
        }
        exports
    }

    /// Resolves a single import, following `pub use` chains. Reports the
    /// error of a failed import once, at the import itself.
    fn resolve(&mut self, module: ModuleId, import: ImportId) -> Option<Def> {
        let key = (module, import);
        match self.imports.get(&key) {
            Some(&ImportState::Done(def)) => return def,
            Some(ImportState::Active) => {
                self.diagnose(module, DefDiagnosticKind::Cycle { import });
                self.imports.insert(key, ImportState::Done(None));
                return None;
            }
            None => {
                self.imports.insert(key, ImportState::Active);
            }
        }
        let def = self.resolve_path(module, import);
        match self.imports[&key] {
            // A cycle through this import already marked it done, with its
            // error, and that result stands.
            ImportState::Done(def) => def,
            ImportState::Active => {
                self.imports.insert(key, ImportState::Done(def));
                def
            }
        }
    }

    fn resolve_path(&mut self, module: ModuleId, import: ImportId) -> Option<Def> {
        let path = &self.tree(module)[import].path;
        let full: ModulePath = path.iter().map(|name| name.as_str().into()).collect();
        let (last, prefix) = path.split_last()?;
        let prefix: ModulePath = prefix.iter().map(|name| name.as_str().into()).collect();
        let found = match self.by_path.get(&prefix) {
            Some(&target) if !prefix.is_root() => self.export(target, module, last),
            _ => Err(NotExported::Missing),
        };
        match found {
            Ok(def) => Some(def),
            Err(NotExported::Broken) => None,
            Err(_) if let Some(&target) = self.by_path.get(&full) => Some(Def::Module(target)),
            Err(NotExported::Missing) => {
                let kind = DefDiagnosticKind::Unresolved { path: full.to_string(), import };
                self.diagnose(module, kind);
                None
            }
            Err(NotExported::Private) => {
                let kind =
                    DefDiagnosticKind::Private { name: last.clone(), module: prefix, import };
                self.diagnose(module, kind);
                None
            }
        }
    }

    /// The thing `target` exports as `name`, as seen from `from`. A module
    /// sees its own private names.
    fn export(
        &mut self,
        target: ModuleId,
        from: ModuleId,
        name: &Name,
    ) -> Result<Def, NotExported> {
        let tree = self.tree(target);
        let visible = |visibility| visibility == Visibility::Public || target == from;
        if let Some((id, item)) = tree.items().find(|(_, item)| item.name == *name) {
            return if visible(item.visibility) {
                Ok(Def::Item(target, id))
            } else {
                Err(NotExported::Private)
            };
        }
        let Some((import, data)) = tree.imports().find(|(_, data)| data.name() == Some(name))
        else {
            return Err(NotExported::Missing);
        };
        if !visible(data.visibility) {
            return Err(NotExported::Private);
        }
        self.resolve(target, import).ok_or(NotExported::Broken)
    }
}

impl DefMap {
    /// Prints every module with its scope, then the diagnostics, for tests.
    pub fn debug(&self, db: &dyn Db, relative: impl Fn(File) -> String) -> impl fmt::Display {
        fmt::from_fn(move |f| {
            for (id, module) in self.modules() {
                let entry = if self.entry == Some(id) { " (entry)" } else { "" };
                let path = if module.path.is_root() {
                    "(lone file)".to_owned()
                } else {
                    module.path.to_string()
                };
                writeln!(f, "{} = {path}{entry}", relative(module.file))?;
                for (name, binding) in module.scope.iter() {
                    let visibility = match binding.visibility {
                        Visibility::Public => "pub ",
                        Visibility::Private => "",
                    };
                    let how = match binding.source {
                        BindingSource::Item => "",
                        BindingSource::Import(_) => " (use)",
                        BindingSource::Glob(_) => " (glob)",
                    };
                    write!(f, "  {visibility}{name}: ")?;
                    match binding.def {
                        Def::Module(target) => write!(f, "module {}", self[target].path)?,
                        Def::Item(target, item) => {
                            let tree = self[target].file.item_tree(db);
                            let kind = match tree[item].kind {
                                ItemKind::Label => "label",
                                ItemKind::Register { .. } => "reg",
                                ItemKind::Const { .. } => "const",
                            };
                            let module = &self[target].path;
                            let prefix = if module.is_root() {
                                String::new()
                            } else {
                                format!("{module}::")
                            };
                            write!(f, "{kind} {prefix}{}", tree[item].name)?;
                        }
                    }
                    writeln!(f, "{how}")?;
                }
            }
            for diagnostic in &self.diagnostics {
                let range = diagnostic.range(db);
                let text = diagnostic.file.text(db);
                writeln!(
                    f,
                    "error {} {:?}: {}",
                    relative(diagnostic.file),
                    &text[range],
                    diagnostic.kind
                )?;
            }
            Ok(())
        })
    }
}
