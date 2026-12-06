//! The syntax tree of the RAM language.
//!
//! [`parse`] turns text into a [`Parse`]: a lossless tree plus the errors
//! found while building it. [`ast`] has a typed view for every rule of
//! `ram.ungram`, and [`AstPtr`] keeps a position that outlives the tree.
//!
//! This is the only crate that names `cstree`. The types below are all the
//! rest of the workspace needs.

pub mod ast;
mod deferred;
mod parse;
mod ptr;

pub use cstree::text::{TextRange, TextSize};
pub use cstree::util::NodeOrToken;
pub use ram_parser::{SyntaxKind, T, is_name};

pub use crate::parse::{Parse, SyntaxError, parse, parse_with};
pub use crate::ptr::AstPtr;

pub type SyntaxNode = cstree::syntax::ResolvedNode<SyntaxKind>;
pub type SyntaxToken = cstree::syntax::ResolvedToken<SyntaxKind>;
pub type SyntaxElementRef<'a> = cstree::syntax::ResolvedElementRef<'a, SyntaxKind>;
