//! The HIR of a file as salsa queries.

use std::sync::Arc;

use base_db::{Db, File};

use crate::body::Body;
use crate::source_map::BodySourceMap;

mod sealed {
    pub trait Sealed {}
    impl Sealed for base_db::File {}
}

/// The HIR queries of a file.
///
/// Both results are shared, so a caller can keep one past the database
/// borrow without copying it.
pub trait FileExt: sealed::Sealed {
    /// What the file does. Equal across edits that only move code, so queries
    /// that read only the body keep their results after such an edit.
    fn body(self, db: &dyn Db) -> &Arc<Body>;

    /// Where each part of the body is in the text, and what did not lower.
    fn source_map(self, db: &dyn Db) -> &Arc<BodySourceMap>;
}

#[salsa::tracked]
impl FileExt for File {
    #[salsa::tracked(returns(ref))]
    fn body(self, db: &dyn Db) -> Arc<Body> {
        Arc::clone(&body_with_source_map(db, self).0)
    }

    #[salsa::tracked(returns(ref))]
    fn source_map(self, db: &dyn Db) -> Arc<BodySourceMap> {
        Arc::clone(&body_with_source_map(db, self).1)
    }
}

/// Lowers the file once for both queries above. Each of them compares only
/// its own half, which is what lets the body stop an edit that moves code.
#[salsa::tracked(returns(ref))]
fn body_with_source_map(db: &dyn Db, file: File) -> (Arc<Body>, Arc<BodySourceMap>) {
    let (body, source_map) = crate::lower(file.parse(db).tree());
    (Arc::new(body), Arc::new(source_map))
}
