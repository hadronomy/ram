//! What the user can type at a position.

use base_db::{Db, File};
use ram_core::OperandKind;

use crate::FilePosition;

/// What a completion inserts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompletionKind {
    Instruction,
    Label,
}

/// One thing to insert, with a line that says what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    pub label: String,
    pub detail: String,
    pub kind: CompletionKind,
}

/// The instructions where a mnemonic goes, and the labels after an
/// instruction that takes one. Nothing in a comment or in other operands.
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

fn labels(db: &dyn Db, file: File) -> Vec<CompletionItem> {
    let Some(module) = crate::module_of(db, file) else { return Vec::new() };
    module
        .body(db)
        .labels()
        .map(|(_, label)| CompletionItem {
            label: label.name.to_string(),
            detail: "label".to_owned(),
            kind: CompletionKind::Label,
        })
        .collect()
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
    fn other_places_complete_to_nothing() {
        assert_eq!(complete("loop: LOAD $0\n"), [""; 0]);
        assert_eq!(complete("HALT # LO$0\n"), [""; 0]);
        assert_eq!(complete("JUMP loop $0\n"), [""; 0]);
    }
}
