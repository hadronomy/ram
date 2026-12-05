//! The database the CLI and the language server share, and the queries they
//! call.
//!
//! ```
//! use ram_ide::RootDatabase;
//! use ram_ide::prelude::*;
//!
//! let mut db = RootDatabase::default();
//! let file = File::new(&db, "count.ram".into(), "LOAD =3\nWRITE 0\nHALT\n".into());
//! assert!(file.diagnostics(&db).is_empty());
//! assert_eq!(file.program(&db).unwrap().len(), 3);
//!
//! file.set_text(&mut db).to("STORE =3\n".into());
//! assert_eq!(file.diagnostics(&db)[0].message, "STORE does not take immediate operands");
//! ```

use std::iter;
use std::sync::Arc;

use base_db::{Db, File};
use hir::FileExt as _;
use hir_analysis::FileExt as _;
use hir_analysis::lints::Level;
use line_index::LineIndex;
use ram_core::InstructionSet;
use ram_diagnostics::Diagnostic;

mod analysis;
mod completion;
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
/// names, all `FileExt`, never clash.
pub mod prelude {
    pub use base_db::{Db, File};
    pub use hir::FileExt as _;
    pub use hir_analysis::FileExt as _;
    pub use ram_vm::FileExt as _;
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
        Self { storage: salsa::Storage::default(), instruction_set: Arc::new(instruction_set) }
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

/// The queries of a file that the tools report from.
pub trait FileExt: sealed::Sealed {
    /// Everything wrong with the file: syntax errors, then the parts that did
    /// not lower, then what the checks found, each group in source order.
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
        let source_map = self.source_map(db);
        iter::chain(
            self.parse(db).errors().iter().map(Diagnostic::from),
            source_map.diagnostics().iter().map(Diagnostic::from),
        )
        .chain(self.lints(db).iter().map(|lint| {
            let (message, help) = (lint.kind.to_string(), lint.kind.help());
            let span = lint.range(source_map).into();
            match lint.kind.level() {
                Level::Error => Diagnostic::error(message, help, span),
                Level::Warning => Diagnostic::warning(message, help, span),
                Level::Advice => Diagnostic::advice(message, help, span),
            }
        }))
        .collect()
    }

    #[salsa::tracked(returns(ref))]
    fn line_index(self, db: &dyn Db) -> LineIndex {
        LineIndex::new(self.text(db))
    }
}

#[cfg(test)]
mod tests;
