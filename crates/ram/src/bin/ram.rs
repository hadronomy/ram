use std::process::ExitCode;

use miette::*;

fn main() -> Result<ExitCode> {
    ramlang::main(std::env::args_os())
}
