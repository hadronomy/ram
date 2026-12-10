//! Where a name is defined, and every place that names the same thing.

use base_db::{Db, File};
use ram_syntax::ast::{self, AstNode as _};
use ram_syntax::{AstPtr, NodeOrToken, SyntaxKind, SyntaxNode, TextRange};

use crate::FilePosition;
use crate::defs::{self, name_at};

/// A place to go to, such as a label's definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationTarget {
    pub file: File,
    pub name: String,
    /// The whole definition, such as `loop:`, or a module's whole file.
    pub full_range: TextRange,
    /// The name alone, which an editor selects.
    pub focus_range: TextRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReferenceKind {
    /// Where the name is defined.
    Definition,
    /// An operand or a `use` path that names it.
    Use,
}

/// One place that names a label, register, constant or module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reference {
    pub file: File,
    pub range: TextRange,
    pub kind: ReferenceKind,
}

pub(crate) fn definition(db: &dyn Db, position: FilePosition) -> Option<NavigationTarget> {
    let at = name_at(db, position)?;
    Some(defs::target(db, at.module.package, at.def))
}

/// The definition of the name at `position`, then every use in its
/// package.
pub(crate) fn references(db: &dyn Db, position: FilePosition) -> Vec<Reference> {
    let Some(at) = name_at(db, position) else { return Vec::new() };
    defs::references(db, at.module.package, at.def)
}

/// The range of a label definition's name, or of the whole definition if
/// the tree no longer has it.
pub(crate) fn name_range(
    root: &SyntaxNode,
    definition: AstPtr<ast::LabelDef<'static>>,
) -> TextRange {
    definition
        .to_node(root)
        .and_then(|node| {
            node.syntax()
                .descendants_with_tokens()
                .filter_map(NodeOrToken::into_token)
                .find(|token| {
                    token.kind() == SyntaxKind::IDENT && token.parent().kind() == SyntaxKind::NAME
                })
                .map(|token| token.text_range())
        })
        .unwrap_or(definition.range())
}

#[cfg(test)]
mod tests {
    use expect_test::{Expect, expect};

    use super::*;
    use crate::RootDatabase;

    /// `$0` marks the cursor.
    fn fixture(text: &str) -> (RootDatabase, FilePosition, String) {
        let offset = text.find("$0").expect("a `$0` cursor");
        let text = text.replacen("$0", "", 1);
        let mut db = RootDatabase::default();
        let file = db.add_lone_file("a.ram".into(), text.clone());
        let offset = u32::try_from(offset).unwrap().into();
        (db, FilePosition { file, offset }, text)
    }

    fn check_definition(text: &str, expect: &Expect) {
        let (db, position, text) = fixture(text);
        let found = definition(&db, position).map(|target| {
            format!(
                "{} {:?} {:?}",
                target.name, &text[target.full_range], &text[target.focus_range]
            )
        });
        expect.assert_eq(&found.unwrap_or_default());
    }

    fn check_references(text: &str, expect: &Expect) {
        let (db, position, text) = fixture(text);
        let found: Vec<String> = references(&db, position)
            .iter()
            .map(|it| {
                format!(
                    "{:?} {}..{} {:?}",
                    it.kind,
                    u32::from(it.range.start()),
                    u32::from(it.range.end()),
                    &text[it.range]
                )
            })
            .collect();
        expect.assert_eq(&found.join("\n"));
    }

    #[test]
    fn a_use_goes_to_its_definition() {
        check_definition("loop: LOAD 1\n  JUMP lo$0op\n", &expect![[r#"loop "loop:" "loop""#]]);
    }

    #[test]
    fn a_definition_goes_to_itself() {
        check_definition("lo$0op: LOAD 1\n  JUMP loop\n", &expect![[r#"loop "loop:" "loop""#]]);
    }

    #[test]
    fn the_end_of_a_name_still_counts() {
        check_definition("end:\nJUMP end$0\n", &expect![[r#"end "end:" "end""#]]);
    }

    #[test]
    fn mnemonics_numbers_and_undefined_names_go_nowhere() {
        check_definition("loop: LO$0AD 1\n", &expect![""]);
        check_definition("loop: LOAD 1$0\n", &expect![""]);
        check_definition("JUMP nowh$0ere\n", &expect![""]);
    }

    #[test]
    fn references_list_the_definition_then_each_use() {
        check_references(
            "loop: LOAD 1\n  JGTZ loop\n  JUMP lo$0op\nother: JUMP other\n",
            &expect![[r#"
                Definition 0..4 "loop"
                Use 20..24 "loop"
                Use 32..36 "loop""#]],
        );
    }

    #[test]
    fn a_label_nobody_jumps_to_has_its_definition_only() {
        check_references("$0start: HALT\n", &expect![[r#"Definition 0..5 "start""#]]);
    }
}
