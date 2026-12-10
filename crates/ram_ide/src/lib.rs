//! The database the CLI and the language server share, and the queries they
//! call.
//!
//! ```
//! use ram_ide::RootDatabase;
//! use ram_ide::prelude::*;
//!
//! let mut db = RootDatabase::default();
//! let file = db.add_lone_file("count.ram".into(), "LOAD =3\nWRITE 0\nHALT\n".into());
//! let package = file.package(&db).unwrap();
//! assert!(file.diagnostics(&db).is_empty());
//! assert_eq!(package.program(&db).unwrap().len(), 3);
//!
//! file.set_text(&mut db).to("STORE =3\n".into());
//! assert_eq!(file.diagnostics(&db)[0].message, "STORE does not take immediate operands");
//! ```

use std::path::PathBuf;
use std::sync::Arc;

use base_db::{Db, File, Package, Workspace};
use hir::{Module, Origin, PackageExt as _};
use hir_analysis::PackageExt as _;
use hir_analysis::lints::{Level, Lint};
use la_arena::{Idx, RawIdx};
use line_index::LineIndex;
use project_model::PackageFiles;
use ram_core::{InstructionSet, Operand};
use ram_diagnostics::Diagnostic;

mod analysis;
mod completion;
mod defs;
mod highlight;
mod hover;
mod navigation;
mod rename;
mod symbols;

pub use line_index::{TextRange, TextSize};

pub use crate::analysis::{Analysis, Cancellable, FilePosition};
pub use crate::completion::{CompletionItem, CompletionKind};
pub use crate::highlight::{Highlight, HighlightTag};
pub use crate::hover::HoverResult;
pub use crate::navigation::{NavigationTarget, Reference, ReferenceKind};
pub use crate::rename::{RenameError, SourceChange, TextEdit};

/// Every query the tools call, in one import.
///
/// The query traits come in unnamed, so their methods resolve and their
/// names, all `FileExt` or `PackageExt`, never clash.
pub mod prelude {
    pub use base_db::{Db, File, Package};
    pub use hir::{FileExt as _, Module, PackageExt as _};
    pub use hir_analysis::PackageExt as _;
    pub use ram_vm::PackageExt as _;
    pub use salsa::Setter as _;

    pub use crate::FileExt as _;
}

/// The database behind every tool.
///
/// Cloning it is cheap and gives a second handle on the same storage.
#[salsa::db]
#[derive(Clone)]
pub struct RootDatabase {
    storage: salsa::Storage<Self>,
    instruction_set: Arc<InstructionSet>,
}

impl RootDatabase {
    /// A database whose programs may use the instructions in `instruction_set`.
    pub fn new(instruction_set: InstructionSet) -> Self {
        Self::with_storage(salsa::Storage::default(), instruction_set)
    }

    /// A database on `storage`, with an empty workspace.
    pub(crate) fn with_storage(
        storage: salsa::Storage<Self>,
        instruction_set: InstructionSet,
    ) -> Self {
        let db = Self { storage, instruction_set: Arc::new(instruction_set) };
        Workspace::new(&db, Vec::new());
        db
    }

    /// Adds `package` to the workspace.
    pub fn add_package(&mut self, package: Package) {
        let workspace = Workspace::get(self);
        let mut packages = workspace.packages(self).to_vec();
        packages.push(package);
        workspace.replace_packages(self, packages);
    }

    /// Makes `packages` the workspace. Nothing changes when they already
    /// are, so no query runs again.
    pub fn set_packages(&mut self, packages: Vec<Package>) {
        let workspace = Workspace::get(self);
        if workspace.packages(self) != packages {
            workspace.replace_packages(self, packages);
        }
    }

    /// Adds a file that belongs to no package, as a package of its own.
    pub fn add_lone_file(&mut self, path: PathBuf, text: String) -> File {
        let file = File::new(self, path, text);
        let package = Package::lone(self, file);
        self.add_package(package);
        file
    }

    /// Adds a package that [`project_model::load_package`] read.
    pub fn add_package_files(&mut self, files: PackageFiles) -> Package {
        let (manifest_path, manifest_text) = files.manifest;
        let manifest = File::new(self, manifest_path, manifest_text);
        let sources =
            files.sources.into_iter().map(|(path, text)| File::new(self, path, text)).collect();
        let package = Package::with_files(self, files.root, Some(manifest), sources);
        self.add_package(package);
        package
    }
}

/// A database with the standard instructions and no plugins.
impl Default for RootDatabase {
    fn default() -> Self {
        Self::new(InstructionSet::standard())
    }
}

#[salsa::db]
impl salsa::Database for RootDatabase {}

#[salsa::db]
impl Db for RootDatabase {
    fn instruction_set(&self) -> &InstructionSet {
        &self.instruction_set
    }
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for base_db::File {}
}

/// The file and range of an instruction of `package`'s linked body. `None`
/// for a `HALT` the linker added, which no file holds.
pub fn locate(db: &dyn Db, package: Package, id: hir::InstructionId) -> Option<(File, TextRange)> {
    match package.link_map(db).origin(id) {
        Origin::Module { file, instruction } => {
            Some((file, Module { package, file }.source_map(db)[instruction].range()))
        }
        Origin::End { .. } => None,
    }
}

/// The module that `file` is, when a package of the workspace has it.
pub(crate) fn module_of(db: &dyn Db, file: File) -> Option<Module> {
    file.package(db).map(|package| Module { package, file })
}

/// The queries of a file that the tools report from.
pub trait FileExt: sealed::Sealed {
    /// Everything wrong with the file: syntax errors, import errors, the
    /// parts that did not lower, then what the checks of its package found
    /// in it, each group in source order.
    fn diagnostics(self, db: &dyn Db) -> &[Diagnostic];

    /// Where each line of the text starts. Equal after an edit that keeps
    /// every line start, so what reads only this keeps its result.
    fn line_index(self, db: &dyn Db) -> &LineIndex;
}

#[salsa::tracked]
impl FileExt for File {
    // After an edit that only moves code, the lints are equal and this only
    // looks up their new ranges.
    #[salsa::tracked(returns(deref))]
    fn diagnostics(self, db: &dyn Db) -> Vec<Diagnostic> {
        if let Some(package) = package_of_manifest(db, self) {
            return manifest_diagnostics(db, package, self);
        }
        let mut diagnostics: Vec<Diagnostic> =
            self.parse(db).errors().iter().map(Diagnostic::from).collect();
        let Some(module) = module_of(db, self) else { return diagnostics };
        let package = module.package;
        let def_map = package.def_map(db);
        for diagnostic in def_map.diagnostics().iter().filter(|it| it.file == self) {
            let help = diagnostic.help().unwrap_or_default();
            let range = diagnostic.range(db).into();
            diagnostics.push(Diagnostic::error(diagnostic.kind.to_string(), help, range));
        }
        let source_map = module.source_map(db);
        diagnostics.extend(source_map.diagnostics().iter().map(Diagnostic::from));

        let map = package.link_map(db);
        let Some(segment) = map.segments().iter().find(|it| it.file == self) else {
            if def_map.entry().is_some()
                && let Some(id) = def_map.module_of(self)
            {
                let message = format!(
                    "nothing the entry imports reaches module `{}`, so it is not linked or checked",
                    def_map[id].path
                );
                let help = "import something from it, or delete the file";
                diagnostics.push(Diagnostic::advice(message, help, 0..0));
            }
            return diagnostics;
        };
        for diagnostic in map.diagnostics() {
            let (hir::LinkDiagnostic::BadPin { file, .. }
            | hir::LinkDiagnostic::OutOfRegisters { file, .. }) = diagnostic;
            if *file == self {
                diagnostics.push(Diagnostic::error(diagnostic.to_string(), String::new(), 0..0));
            }
        }

        // The lints of the linked body that fall in this file's segment.
        let range_of = |id: hir::InstructionId| match map.origin(id) {
            Origin::Module { file, instruction } if file == self => {
                Some(source_map[instruction].range())
            }
            _ => None,
        };
        let in_segment = |id: hir::InstructionId| {
            let index = id.into_raw().into_u32();
            index >= segment.start && index < segment.start + segment.len
        };
        for lint in package.lints(db) {
            let (first, last) = lint.at.ends();
            let (first, last) = (first.into_raw().into_u32(), last.into_raw().into_u32());
            let range = (first..=last)
                .map(|index| Idx::from_raw(RawIdx::from_u32(index)))
                .filter(|&id| in_segment(id))
                .filter_map(range_of)
                .reduce(TextRange::cover);
            if let Some(range) = range {
                diagnostics.push(lint_diagnostic(lint, range));
            }
        }

        // A jump into another module never comes back by itself.
        let body = package.linked_body(db);
        for (id, instruction) in body.instructions().filter(|&(id, _)| in_segment(id)) {
            let Some(Ok(Operand::Label(label))) = instruction.operand else { continue };
            let (target, _) = map.label(label);
            let Some(range) = range_of(id) else { continue };
            if target != self
                && let Some(module) = def_map.module_of(target)
            {
                let message = format!("this jump goes on in module `{}`", def_map[module].path);
                let help = "nothing jumps back unless the code there does";
                diagnostics.push(Diagnostic::advice(message, help, range.into()));
            }
        }
        diagnostics
    }

    #[salsa::tracked(returns(ref))]
    fn line_index(self, db: &dyn Db) -> LineIndex {
        LineIndex::new(self.text(db))
    }
}

/// The package whose `ram.toml` is `file`.
fn package_of_manifest(db: &dyn Db, file: File) -> Option<Package> {
    let workspace = Workspace::try_get(db)?;
    workspace.packages(db).iter().copied().find(|it| *it.manifest(db) == Some(file))
}

fn manifest_diagnostics(db: &dyn Db, package: Package, file: File) -> Vec<Diagnostic> {
    let manifest = match file.manifest(db) {
        Ok(manifest) => manifest,
        Err(error) => return vec![Diagnostic::error(&error.message, "", error.range.into())],
    };
    if package.entry(db).is_some() {
        return Vec::new();
    }
    let message =
        format!("the entry `{}` is not a module of the package", manifest.entry.display());
    let (help, range) = match manifest.entry_range {
        Some(range) => ("create the file, or name a file under `src`", range),
        None => ("create `src/main.ram`, or set `entry` under `[package]`", manifest.name_range),
    };
    vec![Diagnostic::error(message, help, range.into())]
}

fn lint_diagnostic(lint: &Lint, range: TextRange) -> Diagnostic {
    let (message, help) = (lint.kind.to_string(), lint.kind.help());
    let span = range.into();
    match lint.kind.level() {
        Level::Error => Diagnostic::error(message, help, span),
        Level::Warning => Diagnostic::warning(message, help, span),
        Level::Advice => Diagnostic::advice(message, help, span),
    }
}

#[cfg(test)]
mod tests;
