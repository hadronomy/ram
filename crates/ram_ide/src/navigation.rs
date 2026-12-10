//! Labels: where each one is defined, and where it is used.
//!
//! Every feature here starts the same way. The token at the cursor is a
//! label's name, where it is defined or used. The module's body says which
//! label has that name, and its source map says where that label and its
//! uses are.

use base_db::{Db, File};
use hir::{LabelRef, ModuleLabelId};
use ram_core::Operand;
use ram_syntax::ast::{self, AstNode as _};
use ram_syntax::{AstPtr, NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken, TextRange};

use crate::prelude::*;
use crate::{FilePosition, module_of};

/// A place to go to, such as a label's definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationTarget {
    pub file: File,
    pub name: String,
    /// The whole definition, such as `loop:`.
    pub full_range: TextRange,
    /// The name alone, which an editor selects.
    pub focus_range: TextRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReferenceKind {
    /// Where the label is defined.
    Definition,
    /// A jump that names the label.
    Use,
}

/// One place that names a label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reference {
    pub range: TextRange,
    pub kind: ReferenceKind,
}

/// The label whose name is at `position`. When a name is defined twice, the
/// first definition is the label, as in the body.
pub(crate) fn label_at(db: &dyn Db, position: FilePosition) -> Option<(Module, ModuleLabelId)> {
    let module = module_of(db, position.file)?;
    let parse = position.file.parse(db);
    let token = parse.syntax().token_at_offset(position.offset).find(is_label_name)?;
    let body = module.body(db);
    let (label, _) = body.labels().find(|(_, label)| label.name.as_str() == token.text())?;
    Some((module, label))
}

/// Whether `token` is a label's name: at its definition, or in an operand.
/// Names in `use` paths, `reg` and `const` are not labels of this file.
fn is_label_name(token: &SyntaxToken) -> bool {
    let parent = token.parent();
    token.kind() == SyntaxKind::IDENT
        && matches!(parent.kind(), SyntaxKind::NAME | SyntaxKind::NAME_REF)
        && parent.parent().is_some_and(|it| {
            !matches!(it.kind(), SyntaxKind::PATH | SyntaxKind::REG_SPEC | SyntaxKind::CONST_DECL)
        })
}

pub(crate) fn definition(db: &dyn Db, position: FilePosition) -> Option<NavigationTarget> {
    let (module, label) = label_at(db, position)?;
    let file = position.file;
    let definition = module.source_map(db)[label];
    let focus_range = name_range(file.parse(db).syntax(), definition);
    Some(NavigationTarget {
        file,
        name: module.body(db)[label].name.to_string(),
        full_range: definition.range(),
        focus_range,
    })
}

/// The definition of the label at `position`, then every use, in source
/// order.
pub(crate) fn references(db: &dyn Db, position: FilePosition) -> Vec<Reference> {
    let Some((module, label)) = label_at(db, position) else { return Vec::new() };
    let file = position.file;
    let (body, source_map) = (module.body(db), module.source_map(db));
    let root = file.parse(db).syntax();

    let definition = name_range(root, source_map[label]);
    let uses = body
        .instructions()
        .filter(|(_, instruction)| {
            instruction.operand == Some(Ok(Operand::Label(LabelRef::Local(label))))
        })
        .filter_map(|(id, _)| {
            first_name(source_map[id].to_node(root)?.syntax(), SyntaxKind::NAME_REF)
        });
    std::iter::once(Reference { range: definition, kind: ReferenceKind::Definition })
        .chain(uses.map(|range| Reference { range, kind: ReferenceKind::Use }))
        .collect()
}

/// The range of a label definition's name, or of the whole definition if
/// the tree no longer has it.
pub(crate) fn name_range(
    root: &SyntaxNode,
    definition: AstPtr<ast::LabelDef<'static>>,
) -> TextRange {
    definition
        .to_node(root)
        .and_then(|node| first_name(node.syntax(), SyntaxKind::NAME))
        .unwrap_or(definition.range())
}

/// The range of the first identifier under a node of `kind` in `node`.
fn first_name(node: &SyntaxNode, kind: SyntaxKind) -> Option<TextRange> {
    node.descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| token.kind() == SyntaxKind::IDENT && token.parent().kind() == kind)
        .map(|token| token.text_range())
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
        check_definition("use ma$0th::x\n", &expect![""]);
        check_definition("reg i$0\n", &expect![""]);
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
