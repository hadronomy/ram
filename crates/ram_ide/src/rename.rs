//! Renaming a label, register or constant everywhere its package names it.

use base_db::{Db, File};
use hir::{Def, PackageExt as _};
use ram_syntax::TextRange;

use crate::FilePosition;
use crate::defs::{self, name_at};

/// One replacement in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub range: TextRange,
    pub new_text: String,
}

/// Edits to apply to one file, in source order. They do not overlap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEdit {
    pub file: File,
    pub edits: Vec<TextEdit>,
}

/// The edits of a rename, one entry per file, in module order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceChange {
    pub files: Vec<FileEdit>,
}

/// Why a rename cannot happen.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenameError {
    #[error("only a label, register or constant can be renamed")]
    NotAnItem,

    #[error("`{0}` is not a valid name")]
    InvalidName(String),

    #[error("`{0}` already names something in this module")]
    AlreadyDefined(String),

    #[error("`{name}` already names something in module `{module}`")]
    AlreadyDefinedIn { name: String, module: String },
}

/// The name at `position`, if a rename can start there. A module's name is
/// its file's path, which a rename cannot change.
pub(crate) fn prepare_rename(
    db: &dyn Db,
    position: FilePosition,
) -> Result<TextRange, RenameError> {
    match name_at(db, position) {
        Some(at) if matches!(at.def, Def::Item(..)) => Ok(at.range),
        _ => Err(RenameError::NotAnItem),
    }
}

/// Renames the item at `position` to `new_name` where it is defined, in
/// every `use` path that names it and in every operand.
pub(crate) fn rename(
    db: &dyn Db,
    position: FilePosition,
    new_name: &str,
) -> Result<SourceChange, RenameError> {
    let at = name_at(db, position).ok_or(RenameError::NotAnItem)?;
    let Def::Item(..) = at.def else { return Err(RenameError::NotAnItem) };
    if !ram_syntax::is_name(new_name) {
        return Err(RenameError::InvalidName(new_name.to_owned()));
    }
    let package = at.module.package;
    let def_map = package.def_map(db);
    let old_name = defs::def_name(db, def_map, at.def);
    // Labels, registers and constants share one namespace per module, and
    // imports take names in it too. Every module where the old name means
    // the item gets the new name, so it must be free there.
    if old_name != new_name {
        let home = defs::def_file(def_map, at.def);
        for (_, module) in def_map.modules() {
            let has_item = module.file == home
                || module.scope.get(&old_name).is_some_and(|it| it.def == at.def);
            if has_item && module.scope.get(new_name).is_some() {
                return Err(if module.file == position.file {
                    RenameError::AlreadyDefined(new_name.to_owned())
                } else {
                    RenameError::AlreadyDefinedIn {
                        name: new_name.to_owned(),
                        module: module.path.to_string(),
                    }
                });
            }
        }
    }
    let mut files: Vec<FileEdit> = Vec::new();
    let mut references = defs::references(db, package, at.def);
    // Grouped by file, each file's edits in source order.
    let order = |file: File| def_map.module_of(file);
    references.sort_by_key(|it| (order(it.file), it.range.start()));
    for reference in references {
        let edit = TextEdit { range: reference.range, new_text: new_name.to_owned() };
        match files.last_mut() {
            Some(last) if last.file == reference.file => last.edits.push(edit),
            _ => files.push(FileEdit { file: reference.file, edits: vec![edit] }),
        }
    }
    Ok(SourceChange { files })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RootDatabase;

    fn setup(text: &str) -> (RootDatabase, FilePosition, String) {
        let offset = text.find("$0").expect("a `$0` cursor");
        let text = text.replacen("$0", "", 1);
        let mut db = RootDatabase::default();
        let file = db.add_lone_file("a.ram".into(), text.clone());
        (db, FilePosition { file, offset: u32::try_from(offset).unwrap().into() }, text)
    }

    /// The text after applying the rename, or the error.
    fn renamed(text: &str, new_name: &str) -> Result<String, RenameError> {
        let (db, position, mut text) = setup(text);
        let change = rename(&db, position, new_name)?;
        let [file] = &change.files[..] else { panic!("a lone file changes alone") };
        for edit in file.edits.iter().rev() {
            text.replace_range(std::ops::Range::<usize>::from(edit.range), &edit.new_text);
        }
        Ok(text)
    }

    #[test]
    fn renames_the_definition_and_every_jump() {
        assert_eq!(
            renamed("loop: LOAD 1\n  JGTZ loop\n  JUMP lo$0op\nother: JUMP other\n", "again"),
            Ok("again: LOAD 1\n  JGTZ again\n  JUMP again\nother: JUMP other\n".to_owned())
        );
    }

    #[test]
    fn renames_a_register_and_a_constant_where_they_are_used() {
        assert_eq!(
            renamed("reg i$0\nconst N = 3\nLOAD =N\nSTORE i\n", "count"),
            Ok("reg count\nconst N = 3\nLOAD =N\nSTORE count\n".to_owned())
        );
        assert_eq!(
            renamed("const N$0 = 3\nLOAD =N\n", "SIZE"),
            Ok("const SIZE = 3\nLOAD =SIZE\n".to_owned())
        );
    }

    #[test]
    fn refuses_names_the_parser_would_not_read_as_one_label() {
        for bad in ["", "two words", "1st", "pub", "reg", "a:b", "x\ny"] {
            assert_eq!(
                renamed("lo$0op: HALT\n", bad),
                Err(RenameError::InvalidName(bad.to_owned()))
            );
        }
        assert_eq!(renamed("lo$0op: HALT\n", "LOAD"), Ok("LOAD: HALT\n".to_owned()));
    }

    #[test]
    fn refuses_a_name_another_label_has() {
        assert_eq!(
            renamed("lo$0op: HALT\nend: HALT\n", "end"),
            Err(RenameError::AlreadyDefined("end".to_owned()))
        );
        // Renaming a label to its own name changes nothing.
        assert_eq!(renamed("lo$0op: HALT\n", "loop"), Ok("loop: HALT\n".to_owned()));
    }

    #[test]
    fn only_items_can_be_renamed() {
        assert_eq!(renamed("LO$0AD 1\n", "x"), Err(RenameError::NotAnItem));
        let (db, position, _) = setup("JUMP lo$0op\nloop: HALT\n");
        assert_eq!(prepare_rename(&db, position), Ok(TextRange::new(5.into(), 9.into())));
        let (db, position, _) = setup("$0HALT\n");
        assert_eq!(prepare_rename(&db, position), Err(RenameError::NotAnItem));
    }
}
