mod flow;
mod lints;
mod oracle;

use base_db::Package;
use hir::{Body, PackageExt as _};
use test_fixture::TestDb;

/// `text` as a lone file, with the database that holds it.
fn lone(text: &str) -> (TestDb, Package) {
    let mut db = TestDb::default();
    let package = test_fixture::package(&mut db, &format!("//- a.ram\n{text}"));
    (db, package)
}

/// The linked body of `text` as a lone file.
fn body(text: &str) -> Body {
    let (db, package) = lone(text);
    package.linked_body(&db).clone()
}
