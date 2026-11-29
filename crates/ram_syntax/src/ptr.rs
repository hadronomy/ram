//! Positions that outlive the tree.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use crate::ast::{AstNode, Rebind};
use crate::{SyntaxKind, SyntaxNode, TextRange};

/// A typed node, remembered by its kind and range.
///
/// A pointer borrows nothing, so it can be stored, compared and hashed, and it
/// resolves against any tree parsed from the same text. That is what lets a
/// result computed from one parse stay valid for the next. Name the type at
/// `'static`, as in `AstPtr<ast::LabelDef<'static>>`; [`to_node`](Self::to_node)
/// gives back a view that borrows the tree you pass in.
pub struct AstPtr<N> {
    kind: SyntaxKind,
    range: TextRange,
    node: PhantomData<fn() -> N>,
}

impl<N: Rebind> AstPtr<N> {
    pub fn new(node: N::At<'_>) -> Self {
        let syntax = node.syntax();
        Self { kind: syntax.kind(), range: syntax.text_range(), node: PhantomData }
    }

    /// The node in `root` with this kind and range, found by walking down from
    /// the root along the range. `None` when `root` has no such node, as when
    /// it was parsed from different text.
    pub fn to_node<'a>(self, root: &'a SyntaxNode) -> Option<N::At<'a>> {
        let mut node = root;
        while node.text_range() != self.range || node.kind() != self.kind {
            node = node.children().find(|child| child.text_range().contains_range(self.range))?;
        }
        <N::At<'a>>::cast(node)
    }
}

impl<N> AstPtr<N> {
    pub fn kind(self) -> SyntaxKind {
        self.kind
    }

    pub fn range(self) -> TextRange {
        self.range
    }
}

// Implemented by hand: deriving would require `N` to implement each trait,
// though a pointer never holds an `N`.

impl<N> Clone for AstPtr<N> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<N> Copy for AstPtr<N> {}

impl<N> PartialEq for AstPtr<N> {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && self.range == other.range
    }
}

impl<N> Eq for AstPtr<N> {}

impl<N> Hash for AstPtr<N> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.kind.hash(state);
        self.range.hash(state);
    }
}

impl<N> fmt::Debug for AstPtr<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AstPtr({:?}@{:?})", self.kind, self.range)
    }
}

#[cfg(test)]
mod tests {
    use super::AstPtr;
    use crate::ast::{self, AstNode};

    #[test]
    fn a_pointer_resolves_against_a_fresh_parse_of_the_same_text() {
        let text = "LOAD 1\nloop: JUMP loop\n";
        let first = crate::parse(text);
        let label = first.tree().descendants::<ast::LabelDef>().next().unwrap();
        let ptr: AstPtr<ast::LabelDef<'static>> = AstPtr::new(label);

        let second = crate::parse(text);
        let again = ptr.to_node(second.syntax()).unwrap();
        assert_eq!(again.to_string(), "loop:");
        assert_ne!(again.syntax(), label.syntax(), "a different tree");
        assert_eq!(ptr, AstPtr::new(again));

        let other = crate::parse("loop:\n");
        assert!(ptr.to_node(other.syntax()).is_none());
    }
}
