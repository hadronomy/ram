//! What a file declares, from its text alone.
//!
//! The def map of a package reads every file's item tree and nothing else of
//! the file. An item tree holds names, not instructions or positions, so an
//! edit inside the code gives an equal tree and the def map keeps its result.
//! Positions live in an [`ItemSourceMap`] beside it.

use std::ops::Index;

use la_arena::{Arena, ArenaMap, Idx};
use ram_syntax::AstPtr;
use ram_syntax::ast::{self, HasName};

use crate::body::Name;

pub type ItemId = Idx<Item>;
pub type ImportId = Idx<Import>;

/// Whether other modules can see a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Visibility {
    Private,
    /// Written with `pub`.
    Public,
}

impl Visibility {
    fn of(visibility: Option<ast::Visibility<'_>>) -> Self {
        if visibility.is_some() { Self::Public } else { Self::Private }
    }
}

/// A name a module defines: a label, a register or a constant. All three
/// share one namespace per module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: Name,
    pub kind: ItemKind,
    pub visibility: Visibility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemKind {
    /// `loop:`.
    Label,
    /// `reg i`, or `reg io = 7` with the number it is pinned to. A pin that
    /// is not a number is a syntax error, so the register is left unpinned.
    Register { pinned: Option<i64> },
    /// `const N = 4`. `None` when the value is broken, which the parse
    /// already reports.
    Const { value: Option<i64> },
}

/// One name or glob that a `use` line brings in. `use io::{count, print::*}`
/// gives two imports: `io::count`, and a glob of `io::print`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    /// From the package root. For a glob, the module whose names it imports.
    pub path: Box<[Name]>,
    pub glob: bool,
    pub visibility: Visibility,
}

impl Import {
    /// The name the import binds in its module: the last part of its path.
    /// `None` for a glob.
    pub fn name(&self) -> Option<&Name> {
        if self.glob { None } else { self.path.last() }
    }
}

/// The items and imports of a file, in source order.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ItemTree {
    items: Arena<Item>,
    imports: Arena<Import>,
}

impl ItemTree {
    pub fn items(&self) -> impl ExactSizeIterator<Item = (ItemId, &Item)> + DoubleEndedIterator {
        self.items.iter()
    }

    pub fn imports(
        &self,
    ) -> impl ExactSizeIterator<Item = (ImportId, &Import)> + DoubleEndedIterator {
        self.imports.iter()
    }
}

impl Index<ItemId> for ItemTree {
    type Output = Item;

    fn index(&self, id: ItemId) -> &Item {
        &self.items[id]
    }
}

impl Index<ImportId> for ItemTree {
    type Output = Import;

    fn index(&self, id: ImportId) -> &Import {
        &self.imports[id]
    }
}

/// Where each item and import of an [`ItemTree`] is in the text. An item is
/// at its name; the name's parent is the label, `reg` spec or `const` line.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ItemSourceMap {
    items: ArenaMap<ItemId, AstPtr<ast::Name<'static>>>,
    imports: ArenaMap<ImportId, AstPtr<ast::UseTree<'static>>>,
}

impl Index<ItemId> for ItemSourceMap {
    type Output = AstPtr<ast::Name<'static>>;

    fn index(&self, id: ItemId) -> &Self::Output {
        &self.items[id]
    }
}

impl Index<ImportId> for ItemSourceMap {
    type Output = AstPtr<ast::UseTree<'static>>;

    fn index(&self, id: ImportId) -> &Self::Output {
        &self.imports[id]
    }
}

/// Collects what `file` declares. A declaration without a name is left out:
/// the parse already reports it.
pub fn item_tree(file: ast::SourceFile<'_>) -> (ItemTree, ItemSourceMap) {
    let mut collector = Collector::default();
    for item in file.items() {
        match item {
            ast::Item::Statement(statement) => {
                if let Some(label) = statement.label_def() {
                    let visibility = Visibility::of(label.visibility());
                    collector.item(label, ItemKind::Label, visibility);
                }
            }
            ast::Item::RegDecl(decl) => {
                let visibility = Visibility::of(decl.visibility());
                for spec in decl.reg_specs() {
                    let pinned = spec.literal().and_then(ast::Literal::value);
                    collector.item(spec, ItemKind::Register { pinned }, visibility);
                }
            }
            ast::Item::ConstDecl(decl) => {
                let value = decl.literal().and_then(ast::Literal::value);
                let visibility = Visibility::of(decl.visibility());
                collector.item(decl, ItemKind::Const { value }, visibility);
            }
            ast::Item::UseDecl(decl) => {
                if let Some(tree) = decl.use_tree() {
                    collector.use_tree(&[], tree, Visibility::of(decl.visibility()));
                }
            }
        }
    }
    (collector.tree, collector.source_map)
}

#[derive(Default)]
struct Collector {
    tree: ItemTree,
    source_map: ItemSourceMap,
}

impl Collector {
    fn item<'a>(&mut self, node: impl HasName<'a>, kind: ItemKind, visibility: Visibility) {
        let Some(name) = node.name() else { return };
        let id = self.tree.items.alloc(Item { name: Name::new(name.text()), kind, visibility });
        self.source_map.items.insert(id, AstPtr::new(name));
    }

    /// `prefix` is the path of the use trees around `tree`.
    fn use_tree(&mut self, prefix: &[Name], tree: ast::UseTree<'_>, visibility: Visibility) {
        let Some(path) = tree.path() else { return };
        let mut full = prefix.to_vec();
        full.extend(path.name_refs().map(|name| Name::new(name.text())));
        if let Some(list) = tree.use_tree_list() {
            for inner in list.use_trees() {
                self.use_tree(&full, inner, visibility);
            }
            return;
        }
        // `use io::` with nothing after it is a syntax error; the path alone
        // is still worth resolving.
        let glob = tree.star_token().is_some();
        let id = self.tree.imports.alloc(Import { path: full.into(), glob, visibility });
        self.source_map.imports.insert(id, AstPtr::new(tree));
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use expect_test::{Expect, expect};

    use super::*;

    fn tree(text: &str) -> ItemTree {
        item_tree(ram_syntax::parse(text).tree()).0
    }

    #[track_caller]
    #[expect(clippy::needless_pass_by_value, reason = "each call site builds its own `expect!`")]
    fn check(text: &str, expect: Expect) {
        let parse = ram_syntax::parse(text);
        let (tree, source_map) = item_tree(parse.tree());
        let mut out = String::new();
        for (id, import) in tree.imports() {
            let path: Vec<&str> = import.path.iter().map(Name::as_str).collect();
            let glob = if import.glob { "::*" } else { "" };
            let at = &text[source_map[id].range()];
            writeln!(out, "{:?} use {}{glob} at {at:?}", import.visibility, path.join("::"))
                .unwrap();
        }
        for (id, item) in tree.items() {
            let at = &text[source_map[id].range()];
            writeln!(out, "{:?} {:?} {} at {at:?}", item.visibility, item.kind, item.name).unwrap();
        }
        expect.assert_eq(&out);
    }

    #[test]
    fn every_declaration() {
        check(
            "use io::{count, print::*}\npub use layout::ARRAY\nreg i, io = 7\npub const N = 4\npub start: LOAD =N\nloop: JUMP start\n",
            expect![[r#"
                Private use io::count at "count"
                Private use io::print::* at "print::*"
                Public use layout::ARRAY at "layout::ARRAY"
                Private Register { pinned: None } i at "i"
                Private Register { pinned: Some(7) } io at "io"
                Public Const { value: Some(4) } N at "N"
                Public Label start at "start"
                Private Label loop at "loop"
            "#]],
        );
    }

    #[test]
    fn broken_declarations_keep_what_they_name() {
        check(
            "reg\nreg x =\nconst\nconst M =\nuse\nuse a::\n: HALT\n",
            expect![[r#"
                Private use a at "a::"
                Private Register { pinned: None } x at "x"
                Private Const { value: None } M at "M"
            "#]],
        );
    }

    #[test]
    fn an_edit_inside_the_code_gives_an_equal_tree() {
        let before = "use io::count\nreg i\nloop: LOAD i\n      JUMP loop\n";
        let after = "use io::count\n\nreg i # moved\nloop: LOAD 7\n  ADD =1\n      JUMP loop\n";
        assert_eq!(tree(before), tree(after));
        assert_ne!(tree(before), tree("use io::count\nreg i\nagain: LOAD i\n"));
    }
}
