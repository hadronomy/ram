//! What a RAM package means, without where it is written.
//!
//! A package goes through four stages, each a salsa query:
//!
//! 1. [`FileExt::item_tree`]: what each file declares, from its text alone.
//! 2. [`PackageExt::def_map`]: every module of the package, and every name in
//!    scope in each one.
//! 3. [`Module::body`]: each module's instructions, with names from other
//!    modules still symbolic.
//! 4. [`PackageExt::linked_body`]: the modules joined into one [`Body`] that
//!    the analyses and the VM read, with a [`LinkMap`] that says where each
//!    part came from.
//!
//! Each stage leaves text positions out of its result and keeps them in a
//! source map beside it. So an edit that moves code gives equal results, and
//! whatever reads only those results keeps its own.
//!
//! ```
//! use hir::PackageExt as _;
//!
//! let mut db = test_fixture::TestDb::default();
//! let package = test_fixture::package(&mut db, "//- a.ram\nloop: LOAD =1\nJUMP loop\n");
//! let body = package.linked_body(&db);
//! assert_eq!(body.display().to_string(), "loop: LOAD =1\n      JUMP loop\n");
//! ```

mod body;
mod def_map;
mod item_tree;
mod linker;
mod module_body;
mod queries;
mod source_map;

pub use crate::body::{
    Body, Broken, Instruction, InstructionId, Label, LabelId, LabelRef, Linked, ModuleBody,
    ModuleInstructionId, ModuleLabelId, Name, RegisterRef, Stage, Unlinked,
};
pub use crate::def_map::{
    Binding, BindingSource, Def, DefDiagnostic, DefDiagnosticKind, DefMap, ModuleData, ModuleId,
    Scope, Site,
};
pub use crate::item_tree::{
    Import, ImportId, Item, ItemId, ItemKind, ItemSourceMap, ItemTree, Visibility, item_tree,
};
pub use crate::linker::{LinkDiagnostic, LinkMap, Origin, RegisterAssignment, Segment};
pub use crate::module_body::Module;
pub use crate::queries::{FileExt, PackageExt};
pub use crate::source_map::{BodyDiagnostic, BodySourceMap, ModuleSourceMap};

#[cfg(test)]
mod tests;
