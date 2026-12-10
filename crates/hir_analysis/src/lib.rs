//! The checks that run on a body after lowering.
//!
//! Four salsa queries on a [`Package`](base_db::Package), each built on the
//! one before. They read the package's linked body, so a package of many
//! modules is checked as the one program it runs as.
//!
//! * [`ops`](PackageExt::ops): each instruction resolved against the
//!   database's instruction set, into an [`Op`](ops::Op).
//! * [`cfg`](PackageExt::cfg): the basic blocks and the edges between them.
//! * [`flow`](PackageExt::flow): what can run, from conditional constant
//!   propagation.
//! * [`lints`](PackageExt::lints): what the checks found, with instruction
//!   ids. Two more analyses run inside it: which registers a run may have
//!   written, and which ones a later instruction may still read.
//!
//! All four read only the linked body and the instruction set, so an edit
//! that only moves code reuses every one of them. Lints get their ranges at
//! the last step, in `ram_ide`.
//!
//! The analyses share one solver: an [`Analysis`](dataflow::Analysis) says
//! what state it tracks and what one instruction does to it, and
//! [`solve`](dataflow::solve) finds the fixpoint.
//!
//! ```
//! use hir_analysis::cfg::Cfg;
//! use hir_analysis::flow::Flow;
//! use hir_analysis::lints::{LintKind, lints};
//! use hir_analysis::ops::Ops;
//!
//! use hir::PackageExt as _;
//!
//! let mut db = test_fixture::TestDb::default();
//! let package = test_fixture::package(&mut db, "//- a.ram\nLOAD =1\nJGTZ out\nWRITE =1\nout: HALT\n");
//! let body = package.linked_body(&db);
//! let ops = Ops::new(body, &ram_core::InstructionSet::standard());
//! let cfg = Cfg::new(&ops);
//! let flow = Flow::new(&cfg, &ops);
//! let kinds: Vec<LintKind> = lints(body, &ops, &cfg, &flow).into_iter().map(|lint| lint.kind).collect();
//! assert_eq!(kinds[0].to_string(), "this JGTZ always jumps");
//! assert_eq!(kinds[1].to_string(), "unreachable code");
//! ```

pub mod cfg;
pub mod dataflow;
pub mod flow;
pub mod lattice;
pub mod lints;
pub mod ops;
pub mod registers;

use base_db::{Db, Package};
use hir::PackageExt as _;

use crate::cfg::Cfg;
use crate::flow::Flow;
use crate::lints::Lint;
use crate::ops::Ops;

mod sealed {
    pub trait Sealed {}
    impl Sealed for base_db::Package {}
}

/// The analysis queries of a package.
pub trait PackageExt: sealed::Sealed {
    /// Each instruction resolved against the database's instruction set.
    fn ops(self, db: &dyn Db) -> &Ops;
    /// The basic blocks of the linked body and the edges between them.
    fn cfg(self, db: &dyn Db) -> &Cfg;
    /// Which blocks, edges and jumps can run, and which instructions always
    /// fault.
    fn flow(self, db: &dyn Db) -> &Flow;
    /// What the checks found, in the order of the linked body.
    fn lints(self, db: &dyn Db) -> &[Lint];
}

#[salsa::tracked]
impl PackageExt for Package {
    #[salsa::tracked(returns(ref))]
    fn ops(self, db: &dyn Db) -> Ops {
        Ops::new(self.linked_body(db), db.instruction_set())
    }

    #[salsa::tracked(returns(ref))]
    fn cfg(self, db: &dyn Db) -> Cfg {
        Cfg::new(self.ops(db))
    }

    #[salsa::tracked(returns(ref))]
    fn flow(self, db: &dyn Db) -> Flow {
        Flow::new(self.cfg(db), self.ops(db))
    }

    #[salsa::tracked(returns(deref))]
    fn lints(self, db: &dyn Db) -> Vec<Lint> {
        lints::lints(self.linked_body(db), self.ops(db), self.cfg(db), self.flow(db))
    }
}

#[cfg(test)]
mod tests;
