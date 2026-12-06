//! Typed views over the syntax tree.
//!
//! There is a struct for every sequence rule of `ram.ungram`, an enum for
//! every choice, and a token type for the tokens whose text is worth reading.
//! Each is a `Copy` reference into the tree, eight bytes wide, so it borrows
//! the tree and cannot outlive it. To keep a position across parses, store an
//! [`AstPtr`](crate::AstPtr).
//!
//! ```
//! use ram_syntax::ast::{AstNode, Operand, Value};
//!
//! let parse = ram_syntax::parse("loop: LOAD =5\nJUMP loop\n");
//! let mut immediates = Vec::new();
//! for statement in parse.tree().statements() {
//!     if let Some(Operand::Immediate(it)) = statement.instruction().and_then(|it| it.operand())
//!         && let Some(Value::Literal(literal)) = it.value()
//!     {
//!         immediates.push(literal.value());
//!     }
//! }
//! assert_eq!(immediates, [Some(5)]);
//! ```

mod generated;
mod node_ext;

pub use self::generated::*;
use crate::{NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken};

mod sealed {
    pub trait Sealed {}
}

/// A typed view of a node.
///
/// Every implementation is generated from `ram.ungram`, which keeps the views
/// and the parser in step.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a typed syntax node",
    note = "typed nodes are generated into `ram_syntax::ast` from `ram.ungram`"
)]
pub trait AstNode<'a>: Copy + sealed::Sealed {
    fn can_cast(kind: SyntaxKind) -> bool;

    fn cast(node: &'a SyntaxNode) -> Option<Self>;

    fn syntax(self) -> &'a SyntaxNode;

    /// Every `N` inside this node, in source order. Includes this node if it
    /// is an `N`.
    fn descendants<N: AstNode<'a>>(self) -> impl Iterator<Item = N> {
        self.syntax().descendants().filter_map(N::cast)
    }

    /// The nearest `N` that holds this node, or this node if it is an `N`.
    fn ancestor<N: AstNode<'a>>(self) -> Option<N> {
        self.syntax().ancestors().find_map(N::cast)
    }
}

/// A typed view of a token.
pub trait AstToken<'a>: Copy + sealed::Sealed {
    fn can_cast(kind: SyntaxKind) -> bool;

    fn cast(token: &'a SyntaxToken) -> Option<Self>;

    fn syntax(self) -> &'a SyntaxToken;

    /// The token's text, borrowed from the tree.
    fn text(self) -> &'a str {
        self.syntax().text()
    }
}

/// The same typed node at any lifetime. [`AstPtr`](crate::AstPtr) uses it to
/// give back a view of the tree it is resolved against.
pub trait Rebind: sealed::Sealed {
    type At<'a>: AstNode<'a>;
}

/// A node that defines a name: `loop:`, `reg i` or `const N = 4`.
pub trait HasName<'a>: AstNode<'a> {
    fn name(self) -> Option<Name<'a>> {
        support::child(self.syntax())
    }
}

/// An item that `#*` comments can document.
pub trait HasDocComments<'a>: AstNode<'a> {
    /// The `#*` comments on the lines directly above this item, top to
    /// bottom. A blank line or any other comment ends them.
    fn doc_comments(self) -> impl Iterator<Item = Comment<'a>> {
        let mut comments = Vec::new();
        let mut newlines = 0;
        let mut element = self.syntax().prev_sibling_or_token();
        while let Some(NodeOrToken::Token(token)) = element {
            match token.kind() {
                SyntaxKind::WHITESPACE => {}
                SyntaxKind::NEWLINE if newlines == 0 => newlines += 1,
                SyntaxKind::COMMENT => match Comment::cast(token) {
                    Some(comment) if comment.is_doc() => {
                        comments.push(comment);
                        newlines = 0;
                    }
                    _ => break,
                },
                _ => break,
            }
            element = token.prev_sibling_or_token();
        }
        comments.into_iter().rev()
    }
}

impl<'a> HasDocComments<'a> for Statement<'a> {}
impl<'a> HasDocComments<'a> for UseDecl<'a> {}
impl<'a> HasDocComments<'a> for RegDecl<'a> {}
impl<'a> HasDocComments<'a> for ConstDecl<'a> {}
impl<'a> HasDocComments<'a> for Item<'a> {}

/// What the generated accessors are made of. Each scans the direct children of
/// one node once, so walking a tree through accessors is linear.
mod support {
    use super::{AstNode, AstToken};
    use crate::{NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken};

    pub(super) fn children<'a, N: AstNode<'a>>(
        parent: &'a SyntaxNode,
    ) -> impl Iterator<Item = N> + use<'a, N> {
        parent.children().filter_map(N::cast)
    }

    pub(super) fn child<'a, N: AstNode<'a>>(parent: &'a SyntaxNode) -> Option<N> {
        children(parent).next()
    }

    pub(super) fn token<'a, T: AstToken<'a>>(parent: &'a SyntaxNode) -> Option<T> {
        parent.children_with_tokens().filter_map(NodeOrToken::into_token).find_map(T::cast)
    }

    pub(super) fn token_of_kind(parent: &SyntaxNode, kind: SyntaxKind) -> Option<&SyntaxToken> {
        parent
            .children_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .find(|it| it.kind() == kind)
    }
}
