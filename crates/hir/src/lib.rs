//! What a RAM program means, without where it is written.
//!
//! [`lower`] turns a syntax tree into a [`Body`] and a [`BodySourceMap`]. The
//! body holds instructions and labels in typed arenas, with every label
//! resolved and no text positions. The source map holds the positions, and
//! the diagnostics for the parts that did not lower.
//!
//! The split is what makes the body durable: an edit that moves code without
//! changing it gives an equal body, so whatever reads only the body can keep
//! its result.
//!
//! [`FileExt`] gives a [`File`](base_db::File) the same two results as salsa
//! queries.
//!
//! ```
//! let parse = ram_syntax::parse("loop: LOAD =1\nJUMP loop\n");
//! let (body, source_map) = hir::lower(parse.tree());
//! assert_eq!(body.display().to_string(), "loop: LOAD =1\n      JUMP loop\n");
//! assert!(source_map.diagnostics().is_empty());
//! ```

mod body;
mod def_map;
mod item_tree;
mod linker;
mod lower;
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
pub use crate::lower::lower;
pub use crate::module_body::Module;
pub use crate::queries::{FileExt, PackageExt};
pub use crate::source_map::{BodyDiagnostic, BodySourceMap, ModuleSourceMap};

#[cfg(test)]
mod tests;
