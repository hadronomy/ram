//! Renaming a label everywhere it appears.

use base_db::{Db, File};
use hir::PackageExt as _;
use ram_syntax::TextRange;

use crate::FilePosition;
use crate::navigation::{label_at, references};

/// One replacement in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub range: TextRange,
    pub new_text: String,
}

/// Edits to apply to one file, in source order. They do not overlap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceChange {
    pub file: File,
    pub edits: Vec<TextEdit>,
}

/// Why a rename cannot happen.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenameError {
    #[error("only a label can be renamed")]
    NotALabel,

    #[error("`{0}` is not a valid label name")]
    InvalidName(String),

    #[error("`{0}` already names something in this module")]
    AlreadyDefined(String),
}

/// The name at `position`, if a rename can start there.
pub(crate) fn prepare_rename(
    db: &dyn Db,
    position: FilePosition,
) -> Result<TextRange, RenameError> {
    label_at(db, position).ok_or(RenameError::NotALabel)?;
    references(db, position)
        .into_iter()
        .map(|reference| reference.range)
        .find(|range| range.contains_inclusive(position.offset))
        .ok_or(RenameError::NotALabel)
}

/// Renames the label at `position` to `new_name`, at its definition and at
/// every jump that names it.
pub(crate) fn rename(
    db: &dyn Db,
    position: FilePosition,
    new_name: &str,
) -> Result<SourceChange, RenameError> {
    let (module, label) = label_at(db, position).ok_or(RenameError::NotALabel)?;
    if !ram_syntax::is_name(new_name) {
        return Err(RenameError::InvalidName(new_name.to_owned()));
    }
    // Labels, registers and constants share one namespace, and imports
    // take names in it too.
    let def_map = module.package.def_map(db);
    let taken =
        def_map.module_of(module.file).is_some_and(|id| def_map[id].scope.get(new_name).is_some());
    if taken && module.body(db)[label].name.as_str() != new_name {
        return Err(RenameError::AlreadyDefined(new_name.to_owned()));
    }
    let edits = references(db, position)
        .into_iter()
        .map(|reference| TextEdit { range: reference.range, new_text: new_name.to_owned() })
        .collect();
    Ok(SourceChange { file: position.file, edits })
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
        for edit in change.edits.iter().rev() {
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
    fn only_labels_can_be_renamed() {
        assert_eq!(renamed("LO$0AD 1\n", "x"), Err(RenameError::NotALabel));
        let (db, position, _) = setup("JUMP lo$0op\nloop: HALT\n");
        assert_eq!(prepare_rename(&db, position), Ok(TextRange::new(5.into(), 9.into())));
        let (db, position, _) = setup("$0HALT\n");
        assert_eq!(prepare_rename(&db, position), Err(RenameError::NotALabel));
    }
}
