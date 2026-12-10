//! The compiled program of a package as a salsa query.

use base_db::{Db, Package};
use hir::PackageExt as _;

use crate::program::{CompileError, Program};

mod sealed {
    pub trait Sealed {}
    impl Sealed for base_db::Package {}
}

/// The VM queries of a package.
pub trait PackageExt: sealed::Sealed {
    /// The package's linked body compiled against the database's
    /// instruction set. It reads only the linked body, so an edit that moves
    /// code reuses it.
    fn program(self, db: &dyn Db) -> Result<&Program, &CompileError>;
}

#[salsa::tracked]
impl PackageExt for Package {
    // Ops hold plugin function pointers, which have no reliable equality, so
    // the result is never compared.
    #[salsa::tracked(returns(as_ref), no_eq)]
    fn program(self, db: &dyn Db) -> Result<Program, CompileError> {
        Program::compile(self.linked_body(db), db.instruction_set())
    }
}
