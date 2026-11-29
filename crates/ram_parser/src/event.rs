//! The parser's output: a flat list of events that the tree builder replays.
//!
//! Keeping the parser apart from the tree lets each change without the other.
//! Events name token kinds only; the builder takes each token's text from the
//! lexer, so parsing copies no text.

use ram_syntax::SyntaxKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Event {
    /// Opens a node. Every `Start` has a matching `Finish`.
    Start { kind: SyntaxKind },
    /// Adds the next token of the input to the open node.
    Token,
    /// Closes the open node.
    Finish,
    /// A node that was started and then abandoned. Its children belong to its
    /// parent.
    Tombstone,
}
