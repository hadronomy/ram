//! Every module of each package in `test_data/packages` lowers to the body
//! recorded in `x.bodies`.

#![expect(
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps,
    reason = "datatest-stable calls each test with an owned text and wants a `Result` back"
)]

use std::fmt::Write as _;
use std::path::Path;

use datatest_stable::Utf8Path;
use expect_test::expect_file;
use hir::{Module, PackageExt as _};
use test_fixture::TestDb;

fn package_bodies(path: &Utf8Path, text: String) -> datatest_stable::Result<()> {
    let mut db = TestDb::default();
    let package = test_fixture::package(&mut db, &text);
    let mut out = String::new();
    for (_, module) in package.def_map(&db).modules() {
        let module = Module { package, file: module.file };
        let file = test_fixture::relative(&db, module.file);
        writeln!(out, "//- {file}").unwrap();
        let body = module.body(&db).display(&db).to_string();
        out.push_str(&body.replace(test_fixture::ROOT, ""));
        for diagnostic in module.source_map(&db).diagnostics() {
            let at = &module.file.text(&db)[diagnostic.range()];
            writeln!(out, "error {at:?}: {diagnostic}").unwrap();
        }
    }
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join(path.with_extension("bodies"));
    expect_file![expected].assert_eq(&out);
    Ok(())
}

datatest_stable::harness! {
    { test = package_bodies, root = "test_data/packages", pattern = r"\.txt$" },
}
