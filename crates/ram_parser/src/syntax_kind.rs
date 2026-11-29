//! The kinds of tokens and nodes.

mod generated;

pub use generated::SyntaxKind;

impl SyntaxKind {
    /// Whitespace and comments. The parser never sees them; the tree keeps
    /// them, attached to the node around them.
    pub fn is_trivia(self) -> bool {
        matches!(self, Self::WHITESPACE | Self::COMMENT)
    }
}
