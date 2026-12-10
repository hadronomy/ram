//! Linking: every package in `test_data/packages` links to the body and map
//! recorded in `x.link`, and every program in the repository's `inputs/`
//! links, as a lone file, to exactly its module body. `link_properties.rs`
//! checks the same for generated programs.

#![expect(
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps,
    reason = "datatest-stable calls each test with an owned text and wants a `Result` back"
)]

use std::fmt::Write as _;
use std::path::Path;

use base_db::{File, Package};
use datatest_stable::Utf8Path;
use expect_test::expect_file;
use hir::{Module, Origin, PackageExt as _};
use test_fixture::TestDb;

fn package_link(path: &Utf8Path, text: String) -> datatest_stable::Result<()> {
    let mut db = TestDb::default();
    let package = test_fixture::package(&mut db, &text);
    let (body, map) = (package.linked_body(&db), package.link_map(&db));
    let mut out = body.display().to_string();
    let relative = |file| test_fixture::relative(&db, file);
    for segment in map.segments() {
        let path = if segment.path.is_root() {
            "(lone file)".to_owned()
        } else {
            segment.path.to_string()
        };
        writeln!(out, "segment {path} at {} len {}", segment.start, segment.len).unwrap();
    }
    for register in map.registers() {
        let pinned = if register.pinned { " (pinned)" } else { "" };
        let file = relative(register.file);
        writeln!(out, "reg {file} {} = {}{pinned}", register.name, register.register.index())
            .unwrap();
    }
    for (id, _) in body.instructions() {
        if let Origin::End { file } = map.origin(id) {
            writeln!(out, "halt {} added for {}", id.into_raw(), relative(file)).unwrap();
        }
    }
    for diagnostic in map.diagnostics() {
        writeln!(out, "error {diagnostic}").unwrap();
    }
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join(path.with_extension("link"));
    expect_file![expected].assert_eq(&out);
    Ok(())
}

datatest_stable::harness! {
    { test = package_link, root = "test_data/packages", pattern = r"\.txt$" },
    { test = lone_inputs, root = "../../inputs", pattern = r"\.ram$" },
}

fn lone_inputs(_: &Utf8Path, text: String) -> datatest_stable::Result<()> {
    links_like_lowering(&text);
    Ok(())
}

/// A lone file has no names to link, so linking it changes nothing.
fn links_like_lowering(text: &str) {
    let db = TestDb::default();
    let file = File::new(&db, "program.ram".into(), text.to_owned());
    let package = Package::lone(&db, file);
    let module = Module { package, file }.body(&db).display(&db).to_string();
    assert_eq!(package.linked_body(&db).display().to_string(), module, "{text}");
}
