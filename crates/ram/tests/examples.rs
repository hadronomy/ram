//! What `ram validate` reports and `ram run` prints for every example in
//! `inputs/`, one test per example. Run with `UPDATE_EXPECT=1` to accept a
//! change.

#![expect(
    clippy::unnecessary_wraps,
    reason = "datatest-stable wants a `Result` back from each test"
)]

use std::fmt::Write;
use std::path::Path;

use datatest_stable::Utf8Path;
use expect_test::expect_file;
use miette::{GraphicalReportHandler, GraphicalTheme};
use ram_ide::RootDatabase;
use ram_ide::prelude::*;
use ram_vm::{Machine, Tape};

/// Enough values for every example: a size of 5, then the elements.
const INPUT: [i64; 10] = [5, 9, 3, 7, 1, 4, 8, 2, 6, 0];

/// Stops examples that loop forever.
const MAX_STEPS: u64 = 100_000;

/// One example from the repository's `inputs/`, against its report in
/// `tests/examples/`.
fn example(path: &Utf8Path, text: String) -> datatest_stable::Result<()> {
    let name = path.file_stem().expect("a file name");
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/examples/{name}.txt"));
    expect_file![expected].assert_eq(&report(path.as_std_path(), text));
    Ok(())
}

datatest_stable::harness! {
    { test = example, root = "../../inputs", pattern = r"\.ram$" },
}

fn report(path: &Path, text: String) -> String {
    let mut out = String::new();
    let mut db = RootDatabase::default();
    let file = db.add_lone_file(path.to_owned(), text);
    let package = file.package(&db).expect("a lone file is its own package");
    let diagnostics = file.diagnostics(&db);
    if !diagnostics.is_empty() {
        let report = ramlang::error::convert_errors(
            &path.file_name().unwrap().to_string_lossy(),
            file.text(&db),
            diagnostics.to_vec(),
        );
        let handler =
            GraphicalReportHandler::new_themed(GraphicalTheme::unicode_nocolor()).with_width(100);
        handler.render_report(&mut out, &report).unwrap();
        return out;
    }

    match package.program(&db) {
        Err(error) => writeln!(out, "compile error: {error}").unwrap(),
        Ok(program) => {
            let mut tape = Tape::new(INPUT.to_vec());
            let outcome = Machine::new(program).run_for(&mut tape, MAX_STEPS);
            writeln!(out, "output: {:?}", tape.output).unwrap();
            match outcome {
                Ok(halted) => writeln!(out, "halted after {} steps", halted.steps).unwrap(),
                Err(fault) => {
                    writeln!(out, "fault at pc {}: {}", fault.pc.index(), fault.kind).unwrap();
                }
            }
        }
    }
    out
}
