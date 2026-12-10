//! What the user can type at a position.

use std::collections::BTreeSet;

use base_db::{Db, File, ModulePath};
use hir::{BindingSource, Def, ItemKind, Visibility};
use ram_core::OperandKind;

use crate::defs::{self, def_name};
use crate::prelude::*;
use crate::{FilePosition, module_of};

/// What a completion inserts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompletionKind {
    Instruction,
    Label,
    Register,
    Constant,
    Module,
}

/// One thing to insert, with a line that says what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    pub label: String,
    pub detail: String,
    pub kind: CompletionKind,
}

/// The instructions where a mnemonic goes, the labels after an instruction
/// that takes one, and modules and names in a `use` path. Nothing in a
/// comment or in other operands.
///
/// This reads the line's text before the cursor, not the tree, because the
/// line being typed is rarely complete enough to parse the way it will end.
pub(crate) fn completions(db: &dyn Db, position: FilePosition) -> Vec<CompletionItem> {
    let text = position.file.text(db);
    let offset = usize::from(position.offset);
    let line = &text[text[..offset].rfind('\n').map_or(0, |newline| newline + 1)..offset];
    if line.contains('#') {
        return Vec::new();
    }
    let start = line.trim_start();
    let start = start.strip_prefix("pub ").map_or(start, str::trim_start);
    if let Some(path) = start.strip_prefix("use ") {
        return use_path(db, position.file, path);
    }
    // A label definition may start the line.
    let rest = line.split_once(':').map_or(line, |(_, rest)| rest).trim_start();
    match rest.split_once(char::is_whitespace) {
        // Still typing the mnemonic.
        None => instructions(db),
        Some((mnemonic, operand)) if !operand.contains(char::is_whitespace) => {
            let takes_label = db
                .instruction_set()
                .opcode(mnemonic)
                .is_some_and(|opcode| opcode.operands().contains(&OperandKind::Label));
            if takes_label { labels(db, position.file) } else { Vec::new() }
        }
        Some(_) => Vec::new(),
    }
}

/// Every instruction of the database's set, plugins included.
fn instructions(db: &dyn Db) -> Vec<CompletionItem> {
    db.instruction_set()
        .opcodes()
        .map(|opcode| CompletionItem {
            label: opcode.name().to_owned(),
            detail: opcode.doc().to_owned(),
            kind: CompletionKind::Instruction,
        })
        .collect()
}

/// The module's own labels in source order, then the labels it imports.
fn labels(db: &dyn Db, file: File) -> Vec<CompletionItem> {
    let Some(module) = module_of(db, file) else { return Vec::new() };
    let def_map = module.package.def_map(db);
    let Some(id) = def_map.module_of(file) else { return Vec::new() };
    let own = file.item_tree(db).items().filter(|(_, item)| item.kind == ItemKind::Label).map(
        |(_, item)| CompletionItem {
            label: item.name.to_string(),
            detail: "label".to_owned(),
            kind: CompletionKind::Label,
        },
    );
    let imported = def_map[id]
        .scope
        .iter()
        .filter(|(_, binding)| !matches!(binding.source, BindingSource::Item))
        .filter(|(_, binding)| defs::item_kind(db, def_map, binding.def) == Some(ItemKind::Label))
        .map(|(name, binding)| {
            let from = defs::def_file(def_map, binding.def);
            let path = def_map.module_of(from).map(|it| def_map[it].path.to_string());
            CompletionItem {
                label: name.to_string(),
                detail: format!("label from `{}`", path.unwrap_or_default()),
                kind: CompletionKind::Label,
            }
        });
    own.chain(imported).collect()
}

/// What can come next in a `use` path: the modules below the path typed so
/// far, then the names that module exports.
fn use_path(db: &dyn Db, file: File, typed: &str) -> Vec<CompletionItem> {
    let Some(module) = module_of(db, file) else { return Vec::new() };
    let def_map = module.package.def_map(db);
    let own = def_map.module_of(file);
    // In `io::{print, co`, the braces go on from `io::`.
    let (outer, inner) = typed.rsplit_once('{').unwrap_or(("", typed));
    let inner = inner.rsplit_once(',').map_or(inner, |(_, it)| it).trim_start();
    let path = format!("{outer}{inner}");
    let mut parts: Vec<&str> = path.split("::").map(str::trim).collect();
    parts.pop();
    if parts.iter().any(|part| !ram_syntax::is_name(part)) {
        return Vec::new();
    }
    let parent: ModulePath = parts.iter().map(|&it| it.into()).collect();

    let mut modules = BTreeSet::new();
    for (id, data) in def_map.modules() {
        let segments = data.path.segments();
        if Some(id) != own
            && segments.len() > parts.len()
            && segments.starts_with(parent.segments())
        {
            modules.insert(segments[parts.len()].to_string());
        }
    }
    let mut items: Vec<CompletionItem> = modules
        .into_iter()
        .map(|label| CompletionItem {
            label,
            detail: "module".to_owned(),
            kind: CompletionKind::Module,
        })
        .collect();

    let exporter = def_map.module(&parent).filter(|&it| !parent.is_root() && Some(it) != own);
    if let Some(exporter) = exporter {
        let exported = def_map[exporter]
            .scope
            .iter()
            .filter(|(_, binding)| binding.visibility == Visibility::Public)
            .map(|(name, binding)| {
                let (detail, kind) = match defs::item_kind(db, def_map, binding.def) {
                    Some(ItemKind::Label) => ("label".to_owned(), CompletionKind::Label),
                    Some(ItemKind::Register { .. }) => {
                        ("register".to_owned(), CompletionKind::Register)
                    }
                    Some(ItemKind::Const { value }) => (
                        value
                            .map_or_else(|| "constant".to_owned(), |it| format!("constant = {it}")),
                        CompletionKind::Constant,
                    ),
                    None => match binding.def {
                        Def::Module(_) => (
                            format!("module `{}`", def_name(db, def_map, binding.def)),
                            CompletionKind::Module,
                        ),
                        Def::Item(..) => unreachable!("an item has a kind"),
                    },
                };
                CompletionItem { label: name.to_string(), detail, kind }
            });
        items.extend(exported);
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RootDatabase;

    /// The labels of the completions at `$0`.
    fn complete(text: &str) -> Vec<String> {
        let offset = text.find("$0").expect("a `$0` cursor");
        let text = text.replacen("$0", "", 1);
        let mut db = RootDatabase::default();
        let file = db.add_lone_file("a.ram".into(), text);
        let position = FilePosition { file, offset: u32::try_from(offset).unwrap().into() };
        completions(&db, position).into_iter().map(|item| item.label).collect()
    }

    #[test]
    fn a_mnemonic_completes_to_instructions() {
        for text in ["$0", "  LO$0", "loop: $0", "loop:LO$0\nHALT\n"] {
            assert_eq!(complete(text).len(), 12, "{text:?}");
        }
    }

    #[test]
    fn a_jump_completes_to_labels() {
        let text = "loop: LOAD 1\nend: HALT\n  JGTZ $0";
        assert_eq!(complete(text), ["loop", "end"]);
        assert_eq!(complete("loop: JMP lo$0\n"), ["loop"]);
    }

    #[test]
    fn a_use_path_completes_to_modules_then_to_what_they_export() {
        let package = |cursor: &str| {
            format!(
                "//- ram.toml\n[package]\nname = \"p\"\n\
                 //- src/main.ram\n{cursor}\n\
                 //- src/io.ram\npub reg count\nreg hidden\npub print: HALT\npub const N = 4\n\
                 //- src/sort/insertion.ram\npub sort: HALT\n"
            )
        };
        let labels = |cursor: &str| -> Vec<String> {
            let (db, position) = crate::tests::package_fixture(&package(cursor));
            completions(&db, position)
                .into_iter()
                .map(|it| format!("{} ({})", it.label, it.detail))
                .collect()
        };
        assert_eq!(labels("use $0"), ["io (module)", "sort (module)"]);
        assert_eq!(labels("use so$0"), ["io (module)", "sort (module)"]);
        assert_eq!(labels("use sort::$0"), ["insertion (module)"]);
        assert_eq!(
            labels("pub use io::$0"),
            ["N (constant = 4)", "count (register)", "print (label)"]
        );
        assert_eq!(
            labels("use io::{count, pr$0"),
            ["N (constant = 4)", "count (register)", "print (label)"]
        );
        assert_eq!(labels("use sort::insertion::$0"), ["sort (label)"]);
        assert_eq!(labels("use io::print\nJUMP $0"), ["print (label from `io`)"]);
    }

    #[test]
    fn other_places_complete_to_nothing() {
        assert_eq!(complete("loop: LOAD $0\n"), [""; 0]);
        assert_eq!(complete("HALT # LO$0\n"), [""; 0]);
        assert_eq!(complete("JUMP loop $0\n"), [""; 0]);
    }
}
