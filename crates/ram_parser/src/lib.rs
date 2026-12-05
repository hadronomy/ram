//! The parser of the RAM language: from tokens to a flat list of events.
//!
//! The parser knows nothing about trees. `ram_syntax` lexes the text with
//! [`Lexed`], runs [`parse`] over the tokens, and replays the events into a
//! tree. Tokens and events carry no text, so parsing copies none.

mod event;
mod grammar;
mod lexed;
mod parser;
mod syntax_kind;

pub use crate::event::Event;
pub use crate::lexed::Lexed;
pub use crate::syntax_kind::SyntaxKind;

/// Parses the tokens of a whole source file.
///
/// The parser calls `checkpoint` every so many items. A checkpoint that
/// unwinds stops the parse, and that is how a caller cancels it.
pub fn parse(lexed: &Lexed<'_>, checkpoint: &mut dyn FnMut()) -> Vec<Event> {
    let mut p = parser::Parser::new(lexed);
    grammar::source_file(&mut p, checkpoint);
    p.finish()
}
