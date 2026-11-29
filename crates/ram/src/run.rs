//! Module for running RAM programs

use std::io::Write;
use std::ops::Range;
use std::path::Path;

use hir::body::Body;
use hir::ids::LocalDefId;
use miette::{
    Diagnostic, IntoDiagnostic, LabeledSpan, MietteDiagnostic, NamedSource, Report, Result, miette,
};
use ram_core::InstructionSet;
use ram_vm::{Machine, Program, Tape};

use crate::language;

/// Run a RAM program from a file path
pub fn run_program(
    program_path: &Path,
    input_values: Option<Vec<i64>>,
    _memory_path: Option<&Path>,
) -> Result<()> {
    // Read the program file
    let program_text = std::fs::read_to_string(program_path).into_diagnostic()?;

    // Parse and Validate using the full language pipeline
    // This runs lexer -> parser -> hir lowering -> analysis pipeline
    let (_ast, body, _pipeline, _context, errors) = language::parse_program(&program_text);

    // Check for validation errors
    if !errors.is_empty() {
        // Print all errors
        for error in &errors {
            eprintln!("{:?}", error);
        }
        // Fail the run command
        return Err(miette!("Program validation failed with {} errors", errors.len()));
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
    let program = match Program::compile(&body, &InstructionSet::standard()) {
        Ok(program) => program,
        Err(error) => {
            eprintln!("{:?}", at_instruction(&error, &body, error.instruction, source()));
            return Err(miette!("the program does not compile"));
        }
    };

    let mut tape = Tape::new(values);
    let outcome = Machine::new(&program).run(&mut tape);
    println!("Output: {:?}", tape.output);

    if let Err(fault) = outcome {
        // The op at `pc` is the body's instruction at the same index.
        let instruction = body.instructions.get(fault.pc.index()).map(|instruction| instruction.id);
        eprintln!("{:?}", at_instruction(&fault, &body, instruction.unwrap_or_default(), source()));
        return Err(miette!("the program stopped with a fault"));
    }
    Ok(())
}

/// Reports `error` with the source line of the instruction it is about.
fn at_instruction(
    error: &dyn Diagnostic,
    body: &Body,
    instruction: LocalDefId,
    source: NamedSource<String>,
) -> Report {
    let mut diagnostic = MietteDiagnostic::new(error.to_string());
    if let Some(code) = error.code() {
        diagnostic = diagnostic.with_code(code.to_string());
    }
    if let Some(help) = error.help() {
        diagnostic = diagnostic.with_help(help.to_string());
    }
    if let Some(span) = instruction_span(body, instruction) {
        diagnostic = diagnostic.with_label(LabeledSpan::at(span, "this instruction"));
    }
    Report::new(diagnostic).with_source_code(source)
}

fn instruction_span(body: &Body, id: LocalDefId) -> Option<Range<usize>> {
    body.instructions.iter().find(|instruction| instruction.id == id).map(|i| i.span.clone())
}
