//! What `ram validate` reports and `ram run` prints for every example in
//! `inputs/`. Run with `UPDATE_EXPECT=1` to accept a change.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use expect_test::expect_file;
use miette::{GraphicalReportHandler, GraphicalTheme};
use ram_ide::RootDatabase;
use ram_ide::prelude::*;
use ram_vm::{Machine, Tape};

/// Enough values for every example: a size of 5, then the elements.
const INPUT: [i64; 10] = [5, 9, 3, 7, 1, 4, 8, 2, 6, 0];

/// Stops examples that loop forever.
const MAX_STEPS: u64 = 100_000;

#[test]
fn examples() {
    let inputs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../inputs");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&inputs)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|it| it == "ram"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no examples in {}", inputs.display());

    for path in paths {
        let text = std::fs::read_to_string(&path).unwrap();
        let name = path.file_stem().unwrap().to_str().unwrap();
        expect_file![format!("examples/{name}.txt")].assert_eq(&report(&path, text));
    }
}

fn report(path: &Path, text: String) -> String {
    let mut out = String::new();
    let db = RootDatabase::default();
    let file = File::new(&db, path.to_owned(), text);
    let diagnostics = file.diagnostics(&db);
    if !diagnostics.is_empty() {
        let report = ram_diagnostics::convert_errors(file.text(&db), diagnostics.to_vec());
        let handler =
            GraphicalReportHandler::new_themed(GraphicalTheme::unicode_nocolor()).with_width(100);
        handler.render_report(&mut out, &report).unwrap();
        return out;
    }

    match file.program(&db) {
        Err(error) => writeln!(out, "compile error: {error}").unwrap(),
        Ok(program) => {
            let mut tape = Tape::new(INPUT.to_vec());
            let outcome = Machine::new(program).run_for(&mut tape, MAX_STEPS);
            writeln!(out, "output: {:?}", tape.output).unwrap();
            match outcome {
                Ok(halted) => writeln!(out, "halted after {} steps", halted.steps).unwrap(),
                Err(fault) => {
                    writeln!(out, "fault at pc {}: {}", fault.pc.index(), fault.kind).unwrap()
                }
            }
        }
    }
    out
}
