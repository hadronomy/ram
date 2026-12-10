//! The HIR of a file as salsa queries.

use std::sync::Arc;

use base_db::{Db, File, Package};

use crate::body::Body;
use crate::def_map::DefMap;
use crate::item_tree::{ItemSourceMap, ItemTree};
use crate::source_map::BodySourceMap;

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
}

#[salsa::tracked]
impl PackageExt for Package {
    #[salsa::tracked(returns(ref))]
    fn def_map(self, db: &dyn Db) -> DefMap {
        crate::def_map::def_map(db, self)
    }
}
