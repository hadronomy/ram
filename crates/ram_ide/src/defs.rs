//! What a name in the source refers to, across the modules of a package.
//!
//! A name resolves in one of three ways. Where it is defined, it is that
//! item. In an operand, the module's scope says what it is. In a `use` path,
//! a part names a module when a module has the path up to it; the last part
//! can also be a name in the scope of the module before it.
//!
//! Navigation, hover and rename all start here, so they agree on what a
//! name means.

use base_db::{Db, File, ModulePath, Package};
use hir::{Def, DefMap, ItemKind};
use ram_syntax::ast::{self, AstNode as _, HasDocComments as _};
use ram_syntax::{NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken, TextRange, TextSize};

use crate::navigation::{NavigationTarget, Reference, ReferenceKind};
use crate::prelude::*;
use crate::{FilePosition, module_of};

/// A name at a position, and what it refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NameAt {
    pub(crate) module: Module,
    pub(crate) def: Def,
    /// The name's own text.
    pub(crate) range: TextRange,
}

pub(crate) fn name_at(db: &dyn Db, position: FilePosition) -> Option<NameAt> {
    let module = module_of(db, position.file)?;
    let parse = position.file.parse(db);
    let token = parse.syntax().token_at_offset(position.offset).find(is_name)?;
    let def = resolve(db, module, &token)?;
    Some(NameAt { module, def, range: token.text_range() })
}

/// Whether `token` is a name, where it is defined or used.
fn is_name(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::IDENT
        && matches!(token.parent().kind(), SyntaxKind::NAME | SyntaxKind::NAME_REF)
}

/// What `token`, a name in `module`'s file, refers to.
fn resolve(db: &dyn Db, module: Module, token: &SyntaxToken) -> Option<Def> {
    let def_map = module.package.def_map(db);
    let id = def_map.module_of(module.file)?;
    let parent = token.parent();
    if parent.kind() == SyntaxKind::NAME {
        // A name defined twice is its first definition, as in the scope.
        let tree = module.file.item_tree(db);
        let (item, _) = tree.items().find(|(_, item)| item.name.as_str() == token.text())?;
        return Some(Def::Item(id, item));
    }
    if parent.parent().is_some_and(|it| it.kind() == SyntaxKind::PATH) {
        return resolve_use_path(def_map, &use_path(token));
    }
    def_map[id].scope.get(token.text()).map(|binding| binding.def)
}

/// What a `use` path up to one of its parts refers to. A private name still
/// resolves: going to it helps fix the import.
fn resolve_use_path(def_map: &DefMap, path: &[&str]) -> Option<Def> {
    let module_path = |parts: &[&str]| parts.iter().map(|&it| it.into()).collect::<ModulePath>();
    if let Some(module) = def_map.module(&module_path(path)) {
        return Some(Def::Module(module));
    }
    let (name, parent) = path.split_last()?;
    let parent = def_map.module(&module_path(parent))?;
    def_map[parent].scope.get(name).map(|binding| binding.def)
}

/// The parts of the `use` path that `token` is in, up to and including it.
/// In `use io::{print, sort::*}`, the `sort` gives `io::sort`: each use tree
/// in braces goes on from the path before them.
fn use_path(token: &SyntaxToken) -> Vec<&str> {
    let name_ref = token.parent();
    let path = name_ref.parent().expect("a name in a path");
    let mut parts: Vec<&str> = Vec::new();
    for outer in path.ancestors().filter(|it| it.kind() == SyntaxKind::USE_TREE).skip(1) {
        if let Some(outer_path) = outer.children().find(|it| it.kind() == SyntaxKind::PATH) {
            let outer_parts: Vec<&str> = path_names(outer_path).map(SyntaxToken::text).collect();
            parts.splice(0..0, outer_parts);
        }
    }
    for part in path_names(path) {
        parts.push(part.text());
        if part == token {
            break;
        }
    }
    parts
}

/// The identifier of each part of a `Path` node.
fn path_names(path: &SyntaxNode) -> impl Iterator<Item = &SyntaxToken> {
    path.children()
        .filter(|it| it.kind() == SyntaxKind::NAME_REF)
        .filter_map(|it| it.children_with_tokens().find_map(NodeOrToken::into_token))
}

/// The name of `def`, as its module defines it, or the module's path.
pub(crate) fn def_name(db: &dyn Db, def_map: &DefMap, def: Def) -> String {
    match def {
        Def::Item(module, item) => def_map[module].file.item_tree(db)[item].name.to_string(),
        Def::Module(module) => def_map[module].path.to_string(),
    }
}

/// What kind of item `def` is. `None` for a module.
pub(crate) fn item_kind(db: &dyn Db, def_map: &DefMap, def: Def) -> Option<ItemKind> {
    let Def::Item(module, item) = def else { return None };
    Some(def_map[module].file.item_tree(db)[item].kind)
}

/// Where `def` is defined: an item's line with its name, or a module's
/// whole file.
pub(crate) fn target(db: &dyn Db, package: Package, def: Def) -> NavigationTarget {
    let def_map = package.def_map(db);
    let name = def_name(db, def_map, def);
    match def {
        Def::Item(module, item) => {
            let file = def_map[module].file;
            let ptr = file.item_source_map(db)[item];
            let root = file.parse(db).syntax();
            // The label, `reg` spec or `const` line the name is in, without
            // the newline the line owns.
            let full_range = ptr
                .to_node(root)
                .and_then(|name| name.syntax().parent())
                .and_then(without_trivia)
                .unwrap_or(ptr.range());
            NavigationTarget { file, name, full_range, focus_range: ptr.range() }
        }
        Def::Module(module) => {
            let file = def_map[module].file;
            let full_range = TextRange::up_to(TextSize::of(file.text(db)));
            NavigationTarget { file, name, full_range, focus_range: TextRange::empty(0.into()) }
        }
    }
}

/// The `#*` comments above the line that defines `def`, one line each, or
/// `None` when it has none. A module has none.
pub(crate) fn docs(db: &dyn Db, def_map: &DefMap, def: Def) -> Option<String> {
    let Def::Item(module, item) = def else { return None };
    let file = def_map[module].file;
    let root = file.parse(db).syntax();
    let name = file.item_source_map(db)[item].to_node(root)?;
    let line = name.syntax().ancestors().find_map(ast::Item::cast)?;
    let lines: Vec<&str> = line.doc_comments().map(|it| it.content().trim()).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The range from the first to the last token of `node` that is not
/// whitespace or a comment.
fn without_trivia(node: &SyntaxNode) -> Option<TextRange> {
    let mut tokens = node
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|token| !token.kind().is_trivia());
    let first = tokens.next()?.text_range();
    Some(tokens.last().map_or(first, |last| first.cover(last.text_range())))
}

/// Every name in the package that refers to `def`: the definition first,
/// then the uses, module by module in path order, each in source order.
pub(crate) fn references(db: &dyn Db, package: Package, def: Def) -> Vec<Reference> {
    let def_map = package.def_map(db);
    let name = def_name(db, def_map, def);
    // A module is named by the last part of its path.
    let name = name.rsplit("::").next().unwrap_or_default();
    let mut references = Vec::new();
    for (_, data) in def_map.modules() {
        let module = Module { package, file: data.file };
        let root = data.file.parse(db).syntax();
        let tokens = root
            .descendants_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .filter(|token| is_name(token) && token.text() == name);
        for token in tokens {
            if resolve(db, module, token) != Some(def) {
                continue;
            }
            let kind = if token.parent().kind() == SyntaxKind::NAME {
                ReferenceKind::Definition
            } else {
                ReferenceKind::Use
            };
            references.push(Reference { file: data.file, range: token.text_range(), kind });
        }
    }
    // Stable, so the uses keep their order.
    references.sort_by_key(|it| it.kind != ReferenceKind::Definition);
    references
}

/// The file of `def`.
pub(crate) fn def_file(def_map: &DefMap, def: Def) -> File {
    match def {
        Def::Item(module, _) | Def::Module(module) => def_map[module].file,
    }
}
