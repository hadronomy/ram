//! Running a package in the virtual machine.

use std::io::Write;
use std::ops::Range;
use std::process::ExitCode;

use miette::{IntoDiagnostic, LabeledSpan, MietteDiagnostic, NamedSource, Report, Result, miette};
use ram_diagnostics::DiagnosticKind;
use ram_ide::prelude::*;
use ram_vm::{Machine, Tape};

use crate::package::{self, Loaded};

/// Runs the package with `input`. When `input` is `None`, a program that
/// reads asks for numbers on stdin.
///
/// Errors stop the run, and the report shows them with the warnings.
/// Advice is left for `ram validate`, so a working program runs quietly.
/// A program that has errors, does not compile, or stops with a fault is
/// reported on stderr and gives [`ExitCode::FAILURE`]: the report is the
/// whole story, and a wrapper around it would only repeat it.
///
/// # Errors
///
/// If the input on stdin cannot be read or is not numbers.
pub fn run_package(loaded: &Loaded, input: Option<Vec<i64>>) -> Result<ExitCode> {
    let Loaded { db, package } = loaded;
    let (db, package) = (db as &dyn Db, *package);
    let errors = package::report(db, package, |it| it.kind != DiagnosticKind::Advice);
    if errors > 0 {
        eprintln!("could not run the program: {}", package::errors(errors));
        return Ok(ExitCode::FAILURE);
    }

    let located = |id| {
        let (file, range) = ram_ide::locate(db, package, id)?;
        let name = package::display(file.path(db));
        Some((NamedSource::new(name, file.text(db).to_owned()), range.into()))
    };
    let program = match package.program(db) {
        Ok(program) => program,
        Err(error) => {
            let problem = Problem {
                message: error.to_string(),
                code: error.kind.code(),
                help: error.kind.help(),
            };
            eprintln!("{:?}", at_instruction(problem, located(error.instruction)));
            return Ok(ExitCode::FAILURE);
        }
    };

    // A program without `READ` takes no input, so it never waits for any.
    let values = match input {
        Some(values) => values,
        None if program.reads_input() => read_input()?,
        None => Vec::new(),
    };
    let mut tape = Tape::new(values);
    let outcome = Machine::new(program).run(&mut tape);
    println!("Output: {:?}", tape.output);

    if let Err(fault) = outcome {
        // The op at `pc` is the linked body's instruction at the same index.
        let body = package.linked_body(db);
        let instruction = body.instructions().nth(fault.pc.index()).and_then(|(id, _)| located(id));
        let problem = Problem {
            message: fault.to_string(),
            code: fault.kind.code(),
            help: fault.kind.help(),
        };
        eprintln!("{:?}", at_instruction(problem, instruction));
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

/// Numbers typed on one line, split by spaces or commas.
fn read_input() -> Result<Vec<i64>> {
    print!("Input: ");
    std::io::stdout().flush().into_diagnostic()?;
    let mut buffer = String::new();
    std::io::stdin().read_line(&mut buffer).into_diagnostic()?;
    buffer
        .replace(',', " ")
        .split_whitespace()
        .map(|token| token.parse::<i64>().map_err(|e| miette!("Invalid number '{token}': {e}")))
        .collect()
}

/// A compile error or a fault, as the report shows it.
struct Problem {
    message: String,
    code: &'static str,
    help: Option<&'static str>,
}

/// Reports `problem` with the source line of the instruction it is about,
/// when the instruction has one. A HALT the linker added has none.
fn at_instruction(problem: Problem, at: Option<(NamedSource<String>, Range<usize>)>) -> Report {
    let mut diagnostic = MietteDiagnostic::new(problem.message).with_code(problem.code);
    if let Some(help) = problem.help {
        diagnostic = diagnostic.with_help(help);
    }
    let Some((source, span)) = at else { return Report::new(diagnostic) };
    diagnostic = diagnostic.with_label(LabeledSpan::at(span, "this instruction"));
    Report::new(diagnostic).with_source_code(source)
}
