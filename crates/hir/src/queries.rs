//! The HIR of a file as salsa queries.

use std::sync::Arc;

use base_db::{Db, File, Package};

use crate::body::{Body, ModuleBody};
use crate::def_map::DefMap;
use crate::item_tree::{ItemSourceMap, ItemTree};
use crate::linker::LinkMap;
use crate::module_body::Module;
use crate::source_map::{BodySourceMap, ModuleSourceMap};

mod sealed {
    pub trait Sealed {}
    impl Sealed for base_db::File {}
    impl Sealed for base_db::Package {}
}

/// The HIR queries of a file.
pub trait FileExt: sealed::Sealed {
    /// What the file does. Equal across edits that only move code, so queries
    /// that read only the body keep their results after such an edit.
    fn body(self, db: &dyn Db) -> &Body;

    /// Where each part of the body is in the text, and what did not lower.
    fn source_map(self, db: &dyn Db) -> &BodySourceMap;

    /// What the file declares. Equal across edits inside the code, so the
    /// def map, which reads only item trees, keeps its result after them.
    fn item_tree(self, db: &dyn Db) -> &ItemTree;

    /// Where each item and import of the item tree is in the text.
    fn item_source_map(self, db: &dyn Db) -> &ItemSourceMap;
}

#[salsa::tracked]
impl FileExt for File {
    #[salsa::tracked(returns(deref))]
    fn body(self, db: &dyn Db) -> Arc<Body> {
        Arc::clone(&body_with_source_map(db, self).0)
    }

    #[salsa::tracked(returns(deref))]
    fn source_map(self, db: &dyn Db) -> Arc<BodySourceMap> {
        Arc::clone(&body_with_source_map(db, self).1)
    }

    #[salsa::tracked(returns(deref))]
    fn item_tree(self, db: &dyn Db) -> Arc<ItemTree> {
        Arc::clone(&item_tree_with_source_map(db, self).0)
    }

    #[salsa::tracked(returns(deref))]
    fn item_source_map(self, db: &dyn Db) -> Arc<ItemSourceMap> {
        Arc::clone(&item_tree_with_source_map(db, self).1)
    }
}

/// Lowers the file once for both queries above. Each of them compares only
/// its own half, which is what lets the body stop an edit that moves code.
/// The halves are shared, so neither query copies its half out.
#[salsa::tracked(returns(ref))]
fn body_with_source_map(db: &dyn Db, file: File) -> (Arc<Body>, Arc<BodySourceMap>) {
    let (body, source_map) = crate::lower(file.parse(db).tree());
    (Arc::new(body), Arc::new(source_map))
}

/// Collects the item tree once for both queries above, split the same way
/// as [`body_with_source_map`].
#[salsa::tracked(returns(ref))]
fn item_tree_with_source_map(db: &dyn Db, file: File) -> (Arc<ItemTree>, Arc<ItemSourceMap>) {
    let (tree, source_map) = crate::item_tree(file.parse(db).tree());
    (Arc::new(tree), Arc::new(source_map))
}

/// The HIR queries of a package.
pub trait PackageExt: sealed::Sealed {
    /// Every module and every name in scope in each one. It reads only item
    /// trees, so an edit inside the code of a module does not build it again.
    fn def_map(self, db: &dyn Db) -> &DefMap;

    /// The modules joined into one program, which the analyses and the VM
    /// read. Equal across edits that only move code.
    fn linked_body(self, db: &dyn Db) -> &Body;

    /// Where each part of the linked body came from.
    fn link_map(self, db: &dyn Db) -> &LinkMap;
}

#[salsa::tracked]
impl PackageExt for Package {
    #[salsa::tracked(returns(ref))]
    fn def_map(self, db: &dyn Db) -> DefMap {
        crate::def_map::def_map(db, self)
    }

    #[salsa::tracked(returns(deref))]
    fn linked_body(self, db: &dyn Db) -> Arc<Body> {
        Arc::clone(&link(db, self).0)
    }

    #[salsa::tracked(returns(deref))]
    fn link_map(self, db: &dyn Db) -> Arc<LinkMap> {
        Arc::clone(&link(db, self).1)
    }
}

/// Links the package once for both queries above, split as
/// [`body_with_source_map`] is.
#[salsa::tracked(returns(ref))]
fn link(db: &dyn Db, package: Package) -> (Arc<Body>, Arc<LinkMap>) {
    let (body, map) = crate::linker::link(db, package);
    (Arc::new(body), Arc::new(map))
}

impl Module {
    /// What the module does, with names from other modules left for the
    /// linker. Equal across edits that only move code.
    pub fn body(self, db: &dyn Db) -> &ModuleBody {
        module_body(db, self.package, self.file)
    }

    /// Where each part of the body is in the text, and what did not lower.
    pub fn source_map(self, db: &dyn Db) -> &ModuleSourceMap {
        module_source_map(db, self.package, self.file)
    }
}

#[salsa::tracked(returns(deref))]
fn module_body(db: &dyn Db, package: Package, file: File) -> Arc<ModuleBody> {
    Arc::clone(&module_body_with_source_map(db, package, file).0)
}

#[salsa::tracked(returns(deref))]
fn module_source_map(db: &dyn Db, package: Package, file: File) -> Arc<ModuleSourceMap> {
    Arc::clone(&module_body_with_source_map(db, package, file).1)
}

/// Lowers the module once for both queries above, split as
/// [`body_with_source_map`] is. A file that is not a module of the package
/// has an empty body; the def map reports why.
#[salsa::tracked(returns(ref))]
fn module_body_with_source_map(
    db: &dyn Db,
    package: Package,
    file: File,
) -> (Arc<ModuleBody>, Arc<ModuleSourceMap>) {
    let def_map = package.def_map(db);
    let Some(module) = def_map.module_of(file) else { return Default::default() };
    let (body, source_map) =
        crate::module_body::lower_module(db, def_map, module, file.parse(db).tree());
    (Arc::new(body), Arc::new(source_map))
}
