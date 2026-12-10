//! Every package in `test_data/packages` resolves to the def map recorded
//! beside it: `x.txt` is the package as a fixture, `x.defmap` the result.
//!
//! Run with `UPDATE_EXPECT=1` to rewrite the recorded def maps after a
//! change that is meant to alter them.

#![expect(
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps,
    reason = "datatest-stable calls each test with an owned text and wants a `Result` back"
)]

use std::path::Path;

use datatest_stable::Utf8Path;
use expect_test::expect_file;
use hir::PackageExt as _;
use test_fixture::TestDb;

fn def_map(path: &Utf8Path, text: String) -> datatest_stable::Result<()> {
    let mut db = TestDb::default();
    let package = test_fixture::package(&mut db, &text);
    let actual =
        package.def_map(&db).debug(&db, |file| test_fixture::relative(&db, file)).to_string();
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join(path.with_extension("defmap"));
    expect_file![expected].assert_eq(&actual);
    Ok(())
}

datatest_stable::harness! {
    { test = def_map, root = "test_data/packages", pattern = r"\.txt$" },
}
