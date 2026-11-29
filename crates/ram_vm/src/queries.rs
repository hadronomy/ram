//! The compiled program of a file as a salsa query.

use base_db::{Db, File};
use hir::FileExt as _;

use crate::program::{CompileError, Program};

mod sealed {
    pub trait Sealed {}
    impl Sealed for base_db::File {}
}

/// The VM queries of a file.
pub trait FileExt: sealed::Sealed {
    /// The file's body compiled against the database's instruction set.
    /// It reads only the body, so an edit that moves code reuses it.
    fn program(self, db: &dyn Db) -> Result<&Program, &CompileError>;
}

#[salsa::tracked]
impl FileExt for File {
    // Ops hold plugin function pointers, which have no reliable equality, so
    // the result is never compared.
    #[salsa::tracked(returns(as_ref), no_eq)]
    fn program(self, db: &dyn Db) -> Result<Program, CompileError> {
        Program::compile(self.body(db), db.instruction_set())
    }
}
