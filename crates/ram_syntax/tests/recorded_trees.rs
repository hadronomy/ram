//! Every example program and parser case parses to the tree recorded for it
//! in `test_data/`. Each file is its own test, so one that changed does not
//! hide the files after it, and `-E 'test(labels)'` runs one alone.
//!
//! Run with `UPDATE_EXPECT=1` to rewrite the recorded trees after a change
//! that is meant to alter them.

#![expect(
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps,
    reason = "datatest-stable calls each test with an owned text and wants a `Result` back"
)]

use std::path::Path;

use datatest_stable::Utf8Path;
use expect_test::expect_file;

/// A parser case, with its tree beside it: `cases/x.ram` and `cases/x.rast`.
fn parser_case(path: &Utf8Path, text: String) -> datatest_stable::Result<()> {
    check(&text, &crate_dir().join(path.with_extension("rast")));
    Ok(())
}

/// An example program from the repository's `inputs/`, with its tree in
/// `test_data/inputs/`.
fn example_program(path: &Utf8Path, text: String) -> datatest_stable::Result<()> {
    let name = path.with_extension("rast");
    let tree = crate_dir().join("test_data/inputs").join(name.file_name().expect("a file name"));
    check(&text, &tree);
    Ok(())
}

fn check(text: &str, tree: &Path) {
    expect_file![tree].assert_eq(&ram_syntax::parse(text).debug_tree());
}

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

datatest_stable::harness! {
    { test = parser_case, root = "test_data/cases", pattern = r"\.ram$" },
    { test = example_program, root = "../../inputs", pattern = r"\.ram$" },
}
