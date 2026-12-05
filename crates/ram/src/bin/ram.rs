use std::process::ExitCode;

use miette::Result;

fn main() -> Result<ExitCode> {
    ramlang::main(std::env::args_os())
}
