//! What the user can type at a position.

use base_db::Db;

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

/// Every instruction of the database's set, plugins included.
pub(crate) fn completions(db: &dyn Db, _position: FilePosition) -> Vec<CompletionItem> {
    db.instruction_set()
        .opcodes()
        .map(|opcode| CompletionItem {
            label: opcode.name().to_owned(),
            detail: opcode.doc().to_owned(),
            kind: CompletionKind::Instruction,
        })
        .collect()
}
