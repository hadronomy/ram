//! The parser's output.

use std::num::NonZeroU32;

use crate::SyntaxKind;

/// One step of building the tree.
///
/// The events of a parse are balanced: each `Start` has a matching `Finish`,
/// and the first `Start` opens the root that holds everything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Opens a node.
    ///
    /// The parser sometimes decides that a finished node belongs inside a new
    /// one, as when `2` turns out to be the base of `2[3]`. The new node's
    /// `Start` then comes later in the list, and `forward_parent` is the
    /// distance to it. The builder opens that node first.
    Start { kind: SyntaxKind, forward_parent: Option<NonZeroU32> },
    /// Adds the next token the parser saw. Trivia before it goes in first.
    Token,
    /// Closes the open node.
    Finish,
    /// Reports an error at the next token the parser sees.
    Error { message: &'static str },
    /// A node that was started and then abandoned, or a forward parent the
    /// builder already opened. Its children belong to the node around it.
    Tombstone,
}
