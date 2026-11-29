//! The ItemTree intermediate representation
//!
//! This module defines the ItemTree, which acts as a condensed "summary"
//! of the top-level items in a source file. The ItemTree sits between
//! the AST and HIR, providing a stable representation that is less affected
//! by edits inside function bodies.

use ram_syntax::{AstPtr, ast};

/// A unique identifier for an item within an ItemTree
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ItemTreeId(pub u32); // Make pub for use in hir::lower

/// The ItemTree holds a summary of the top-level items in a source file.
/// It extracts the module structure and item signatures but ignores function bodies.
/// It does not know which file it came from; whoever lowers it does.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ItemTree {
    /// A list of modules declared in this file
    pub modules: Vec<ModuleDef>,

    /// A list of use statements in this file
    pub use_stmts: Vec<UseDef>, // Added field

    /// A list of labels declared in this file
    pub labels: Vec<LabelDef>,

    /// Documentation comments attached to items
    pub doc_comments: Vec<DocComment>,
}

/// A module declaration in the ItemTree
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleDef {
    /// The name of the module
    pub name: String,

    /// The ID of this module in the ItemTree
    pub id: ItemTreeId,

    /// The declaration in the source
    pub source: AstPtr<ast::ModDecl<'static>>,
}

/// A use statement in the ItemTree
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseDef {
    /// The path being imported
    pub path: ModulePath,

    /// The ID of this use statement in the ItemTree
    pub id: ItemTreeId,

    /// The declaration in the source
    pub source: AstPtr<ast::UseDecl<'static>>,
}

/// Represents the path in a `use` statement
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModulePath {
    /// A simple path like `module::symbol` or `module::*`
    Simple {
        /// The module name identifier
        module: String,
        /// The symbol or wildcard being imported
        symbol: Option<String>, // None represents '*'
    },
    /// A nested path like `module::submodule::symbol` (potentially longer)
    Nested {
        /// The segments of the path (e.g., `["module", "submodule", "symbol"]`)
        segments: Vec<String>,
        /// Indicates if the last segment is a wildcard '*'
        is_wildcard: bool,
    },
}

/// A label declaration in the ItemTree
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelDef {
    /// The name of the label
    pub name: String,

    /// The ID of this label in the ItemTree
    pub id: ItemTreeId,

    /// The definition in the source
    pub source: AstPtr<ast::LabelDef<'static>>,
}

/// Documentation comment attached to an item
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocComment {
    /// The text of the documentation comment
    pub text: String,

    /// The item ID this documentation is attached to
    pub item_id: ItemTreeId,
}

impl ItemTree {
    /// Creates a new empty ItemTree
    pub fn new() -> Self {
        Self::default()
    }

    /// Lowers a source file into an ItemTree.
    ///
    /// The tree holds names and [`AstPtr`]s, never syntax nodes, so two
    /// parses of the same text give equal trees.
    pub fn lower(file: ast::SourceFile<'_>) -> Self {
        crate::lower::lower_program(file)
    }
}

#[cfg(test)]
mod tests {
    use super::ItemTree;

    #[test]
    fn parses_of_the_same_text_give_equal_item_trees() {
        let text = "#* The loop.\nloop: LOAD 1\nmod math\n";
        let (first, second) = (ram_syntax::parse(text), ram_syntax::parse(text));
        let tree = ItemTree::lower(first.tree());
        assert_eq!(tree, ItemTree::lower(second.tree()));

        let label = tree.labels[0].source.to_node(second.syntax()).unwrap();
        assert_eq!(label.to_string(), "loop:");
        assert_eq!(tree.doc_comments[0].text, " The loop.");
    }
}
