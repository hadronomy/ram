//! Module for running RAM programs

use std::io::Write;
use std::ops::Range;
use std::path::Path;

use hir::{BodySourceMap, InstructionId};
use miette::{IntoDiagnostic, LabeledSpan, MietteDiagnostic, NamedSource, Report, Result, miette};
use ram_ide::RootDatabase;
use ram_ide::prelude::*;
use ram_vm::{Machine, Tape};

use crate::error::convert_errors;

/// Run a RAM program from a file path
pub fn run_program(
    program_path: &Path,
    input_values: Option<Vec<i64>>,
    _memory_path: Option<&Path>,
) -> Result<()> {
    // Read the program file
    let program_text = std::fs::read_to_string(program_path).into_diagnostic()?;

    let db = RootDatabase::default();
    let file = File::new(&db, program_path.to_owned(), program_text.clone());

    // A program runs only when nothing is wrong with it.
    let diagnostics = file.diagnostics(&db);
    if !diagnostics.is_empty() {
        let report = convert_errors(&program_text, diagnostics.to_vec());
        eprintln!("{:?}", miette::Error::new(report));
        return Err(miette!("Program validation failed with {} errors", diagnostics.len()));
    }

    // Determine input values: use provided CLI args or prompt interactively
    let values = if let Some(vals) = input_values {
        vals
    } else {
        print!("Input: ");
        std::io::stdout().flush().into_diagnostic()?;
        let mut buffer = String::new();
        std::io::stdin().read_line(&mut buffer).into_diagnostic()?;

        // Replace commas with spaces to allow comma-separated input (e.g. "1, 2, 3")
        buffer
            .replace(',', " ")
            .split_whitespace()
            .map(|token| {
                token.parse::<i64>().map_err(|e| miette!("Invalid number '{}': {}", token, e))
            })
            .collect::<Result<Vec<i64>>>()?
    };

    let source = || NamedSource::new(program_path.display().to_string(), program_text.clone());
    let source_map = file.source_map(&db);
    let program = match file.program(&db) {
        Ok(program) => program,
        Err(error) => {
            let report = at_instruction(
                Problem {
                    message: error.to_string(),
                    code: error.kind.code(),
                    help: error.kind.help(),
                },
                source_map,
                Some(error.instruction),
                source(),
            );
            eprintln!("{report:?}");
            return Err(miette!("the program does not compile"));
        }
    };

    let mut tape = Tape::new(values);
    let outcome = Machine::new(program).run(&mut tape);
    println!("Output: {:?}", tape.output);

    if let Err(fault) = outcome {
        // The op at `pc` is the body's instruction at the same index.
        let instruction = file.body(&db).instructions().nth(fault.pc.index()).map(|(id, _)| id);
        let problem = Problem {
            message: fault.to_string(),
            code: fault.kind.code(),
            help: fault.kind.help(),
        };
        eprintln!("{:?}", at_instruction(problem, source_map, instruction, source()));
        return Err(miette!("the program stopped with a fault"));
    }
    Ok(())
}

/// A compile error or a fault, as the report shows it.
struct Problem {
    message: String,
    code: &'static str,
    help: Option<&'static str>,
}

/// Reports `problem` with the source line of the instruction it is about.
fn at_instruction(
    problem: Problem,
    source_map: &BodySourceMap,
    instruction: Option<InstructionId>,
    source: NamedSource<String>,
) -> Report {
    let mut diagnostic = MietteDiagnostic::new(problem.message).with_code(problem.code);
    if let Some(help) = problem.help {
        diagnostic = diagnostic.with_help(help);
    }
    if let Some(instruction) = instruction {
        let span: Range<usize> = source_map[instruction].range().into();
        diagnostic = diagnostic.with_label(LabeledSpan::at(span, "this instruction"));
    }
    Report::new(diagnostic).with_source_code(source)
}
