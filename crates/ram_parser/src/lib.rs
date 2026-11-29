//! This code is heavily based on [rust-analyzer](https://github.com/rust-analyzer/rust-analyzer)
//! implementation

pub mod diagnostic;
mod event;
mod grammar;
mod lexer;
pub mod parser;
mod tree_builder;

pub use diagnostic::{Diagnostic, DiagnosticBuilder, DiagnosticKind};
pub use parser::{Parse, convert_errors, parse};
pub use ram_syntax::*;
