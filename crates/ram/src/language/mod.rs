//! # RAM Assembly Language
//!
//! This module provides the parser, data structures, and utility functions for the RAM
//! (Random Access Machine) assembly language. RAM is a simple, instruction-based language
//! designed for educational purposes to simulate a basic computer architecture.
//!
//! ## Language Syntax
//!
//! RAM assembly consists of:
//!
//! - **Instructions**: Operations like `LOAD`, `ADD`, etc. with optional operands
//! - **Labels**: Named positions in code (e.g., `loop:`)
//! - **Comments**: Starting with `#`
//!
//! ## Operand Types
//!
//! - **Direct**: A memory address (e.g., `5`)
//! - **Indirect**: Value at the memory address pointed by the operand (e.g., `*5`)
//! - **Immediate**: The literal value (e.g., `=5`)
//! - **Label**: Reference to a labeled position in code
//!
//! Operands can also include array-like accessors with the syntax `base[index]`.
//!
//! ## Example
//!
//! ```ignore
//! # Simple RAM program that adds two numbers
//! LOAD 1    # Load value from address 1
//! ADD 2     # Add value from address 2
//! STORE 3   # Store result in address 3
//! HALT      # Stop execution
//! ```
//!
//! ## Implementation
//!
//! Checking a program is a query on `ram_ide::RootDatabase`. This module
//! provides syntax [`highlighting`] definitions for integration with the
//! Syntect library.

pub use highlighting::*;

pub mod highlighting;
