//! AST to ItemTree lowering logic.
//!
//! This module handles the conversion from the AST (`ram_syntax::ast`)
//! to the ItemTree (`crate::item_tree::ItemTree`). It extracts definitions
//! of top-level items like modules and labels, ignoring details within
//! function bodies or complex expressions.

use base_db::input::FileId;
use ram_syntax::ast::{self, AstNode, HasDocComments, HasName};
use tracing::warn;

use crate::item_tree::{DocComment, ItemSource, ItemTree, ItemTreeId, LabelDef, ModuleDef};

/// Lowers a source file into its `ItemTree`.
pub(crate) fn lower_program(file: ast::SourceFile<'_>, file_id: FileId) -> ItemTree {
    let mut lowerer = ItemTreeLowerer { tree: ItemTree::new(), file_id, next_id: 0 };
    for item in file.items() {
        match item {
            ast::Item::Statement(statement) => {
                if let Some(label) = statement.label_def() {
                    lowerer.lower_label(label, statement.doc_comments());
                }
            }
            ast::Item::ModDecl(module) => lowerer.lower_module(module),
            ast::Item::UseDecl(_) => {}
        }
    }
    lowerer.tree
}

struct ItemTreeLowerer {
    tree: ItemTree,
    file_id: FileId,
    next_id: u32,
}

impl ItemTreeLowerer {
    fn next_item_id(&mut self) -> ItemTreeId {
        let id = ItemTreeId(self.next_id);
        self.next_id += 1;
        id
    }

    fn lower_module(&mut self, module: ast::ModDecl<'_>) {
        let Some(name) = module.name() else {
            warn!("module declaration without a name at {:?}", module.syntax().text_range());
            return;
        };
        let id = self.next_item_id();
        let source = ItemSource { file_id: self.file_id, syntax_node: module.syntax().clone() };
        self.tree.modules.push(ModuleDef { name: name.text().to_owned(), id, source });
        self.attach_doc_comments(id, module.doc_comments());
    }

    fn lower_label<'a>(
        &mut self,
        label: ast::LabelDef<'a>,
        doc_comments: impl Iterator<Item = ast::Comment<'a>>,
    ) {
        let Some(name) = label.name() else {
            warn!("label without a name at {:?}", label.syntax().text_range());
            return;
        };
        let id = self.next_item_id();
        let source = ItemSource { file_id: self.file_id, syntax_node: label.syntax().clone() };
        self.tree.labels.push(LabelDef { name: name.text().to_owned(), id, source });
        self.attach_doc_comments(id, doc_comments);
    }

    fn attach_doc_comments<'a>(
        &mut self,
        item_id: ItemTreeId,
        comments: impl Iterator<Item = ast::Comment<'a>>,
    ) {
        for comment in comments {
            self.tree.doc_comments.push(DocComment { text: comment.content().to_owned(), item_id });
        }
    }
}
