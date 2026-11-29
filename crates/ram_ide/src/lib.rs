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
use hir_analysis::analyzers::{
    ConstantPropagationAnalysis, ControlFlowAnalysis, ControlFlowOptimizer, DataFlowAnalysis,
    InstructionValidationAnalysis,
};
use hir_analysis::{AnalysisContext, AnalysisError, AnalysisPipeline};
use ram_core::InstructionSet;
use ram_diagnostics::Diagnostic;

/// Every query the tools call, in one import.
///
/// The query traits come in unnamed, so their methods resolve and their
/// names, all `FileExt`, never clash.
pub mod prelude {
    pub use base_db::{Db, File};
    pub use hir::FileExt as _;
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
    /// not lower, then what the analysis passes found.
    fn diagnostics(self, db: &dyn Db) -> &[Diagnostic];
}

#[salsa::tracked]
impl FileExt for File {
    #[salsa::tracked(returns(deref))]
    fn diagnostics(self, db: &dyn Db) -> Vec<Diagnostic> {
        let parse = self.parse(db);
        let mut all: Vec<Diagnostic> = iter::chain(
            parse.errors().iter().map(Diagnostic::from),
            self.source_map(db).diagnostics().iter().map(Diagnostic::from),
        )
        .collect();
        match analysis(db, self) {
            Ok(context) => all.extend(context.diagnostics().iter().cloned()),
            Err(error) => all.push(Diagnostic::error(
                format!("Analysis failed: {error}"),
                "Check your program for semantic errors",
                parse.syntax().text_range().into(),
            )),
        }
        all
    }
}

/// The analysis passes every tool runs, in dependency order.
pub fn pipeline() -> AnalysisPipeline {
    let mut pipeline = AnalysisPipeline::new();
    let registered = [
        pipeline.register::<InstructionValidationAnalysis>(),
        pipeline.register::<ControlFlowAnalysis>(),
        pipeline.register::<DataFlowAnalysis>(),
        pipeline.register::<ConstantPropagationAnalysis>(),
        pipeline.register::<ControlFlowOptimizer>(),
    ];
    for result in registered {
        result.expect("each pass is registered once, after the passes it depends on");
    }
    pipeline
}

/// Runs [`pipeline`] on the file's body, for the tools that show what the
/// passes computed, such as the control flow graph.
pub fn analysis(db: &dyn Db, file: File) -> Result<AnalysisContext, AnalysisError> {
    pipeline().analyze(Arc::clone(file.body(db)), Arc::clone(file.source_map(db)))
}

#[cfg(test)]
mod tests;
