//! What the editor shows when the pointer rests on something.

use std::fmt::Write as _;

use base_db::Db;
use hir::{Def, ItemKind, ModuleInstructionId};
use hir_analysis::ops::{ACC, Ops, Slot};
use ram_syntax::{SyntaxKind, TextRange};

use crate::defs::{self, name_at};
use crate::prelude::*;
use crate::{FilePosition, module_of};

/// Text to show, in Markdown, and the range it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoverResult {
    pub range: TextRange,
    pub markdown: String,
}

pub(crate) fn hover(db: &dyn Db, position: FilePosition) -> Option<HoverResult> {
    named(db, position).or_else(|| instruction(db, position))
}

/// A name: what it is, and what linking made of it. A name another module
/// defines says which one.
fn named(db: &dyn Db, position: FilePosition) -> Option<HoverResult> {
    let at = name_at(db, position)?;
    let package = at.module.package;
    let def_map = package.def_map(db);
    let name = defs::def_name(db, def_map, at.def);
    let file = defs::def_file(def_map, at.def);
    let from = match at.def {
        Def::Item(module, _) if file != position.file => {
            format!(" from `{}`", def_map[module].path)
        }
        _ => String::new(),
    };
    let map = package.link_map(db);
    let markdown = match defs::item_kind(db, def_map, at.def) {
        None => format!("module **{name}**"),
        Some(ItemKind::Label) => {
            let module = Module { package, file };
            let label = module.body(db).labels().find(|(_, it)| it.name.as_str() == name);
            // Where the label lands is known only after linking: a label
            // after a module's last line names the `HALT` the linker adds.
            match label.and_then(|(id, _)| map.linked_label(file, id)) {
                Some(linked) => {
                    let body = package.linked_body(db);
                    let target = match body[linked].target {
                        Some(id) => format!("`{}`", body.display_instruction(id)),
                        None => "the end of the program".to_owned(),
                    };
                    format!("label **{name}**{from}: a jump here goes to {target}")
                }
                None => format!("label **{name}**{from}"),
            }
        }
        Some(ItemKind::Register { .. }) => {
            let assignment =
                map.registers().iter().find(|it| it.file == file && it.name.as_str() == name);
            match assignment {
                Some(it) if it.pinned => {
                    format!("register **{name}**{from}: number `{}`, pinned", it.register.index())
                }
                Some(it) => format!(
                    "register **{name}**{from}: number `{}`, chosen by the linker",
                    it.register.index()
                ),
                None => format!("register **{name}**{from}: not linked, so it has no number"),
            }
        }
        Some(ItemKind::Const { value: Some(value) }) => {
            format!("constant **{name}**{from} = `{value}`")
        }
        Some(ItemKind::Const { value: None }) => format!("constant **{name}**{from}"),
    };
    let markdown = match defs::docs(db, def_map, at.def) {
        Some(docs) => format!("{markdown}\n\n{docs}"),
        None => markdown,
    };
    Some(HoverResult { range: at.range, markdown })
}

/// An instruction: what it does, and what the registers it reads hold
/// before it runs, when constant propagation knows.
fn instruction(db: &dyn Db, position: FilePosition) -> Option<HoverResult> {
    let module = module_of(db, position.file)?;
    let (id, range) = instruction_at(db, module, position)?;
    let opcode = db.instruction_set().opcode(module.body(db)[id].mnemonic.as_str())?;
    let mut markdown = format!("**{}**: {}", opcode.name(), opcode.doc());

    let package = module.package;
    let Some(id) = package.link_map(db).instruction(module.file, id) else {
        return Some(HoverResult { range, markdown });
    };
    let (ops, cfg, flow) = (package.ops(db), package.cfg(db), package.flow(db));
    match flow.registers_before(cfg, ops, id) {
        None => markdown.push_str("\n\nNo run of the program reaches it."),
        Some(registers) => {
            let mut reads: Vec<Slot> = ops[id].reads().collect();
            // `STORE *0` reads the accumulator twice.
            reads.dedup();
            let known: Vec<String> = reads
                .into_iter()
                .filter_map(|slot| Some((slot, registers[slot].known()?)))
                .map(|(slot, value)| format!("{} is `{value}`", name(ops, slot)))
                .collect();
            if !known.is_empty() {
                let _ = write!(markdown, "\n\nBefore it runs, {}.", known.join(", "));
            }
        }
    }
    Some(HoverResult { range, markdown })
}

fn name(ops: &Ops, slot: Slot) -> String {
    if slot == ACC { "the accumulator".to_owned() } else { format!("`{}`", ops[slot]) }
}

/// The instruction whose line holds `position`, and its range.
fn instruction_at(
    db: &dyn Db,
    module: Module,
    position: FilePosition,
) -> Option<(ModuleInstructionId, TextRange)> {
    let parse = module.file.parse(db);
    let token =
        parse.syntax().token_at_offset(position.offset).find(|token| !token.kind().is_trivia())?;
    let node = token.parent().ancestors().find(|node| node.kind() == SyntaxKind::INSTRUCTION)?;
    let range = node.text_range();
    let source_map = module.source_map(db);
    let (id, _) =
        module.body(db).instructions().find(|&(id, _)| source_map[id].range() == range)?;
    Some((id, range))
}

#[cfg(test)]
mod tests {
    use expect_test::{Expect, expect};

    use super::*;
    use crate::RootDatabase;

    fn check(text: &str, expect: &Expect) {
        let offset = text.find("$0").expect("a `$0` cursor");
        let text = text.replacen("$0", "", 1);
        let mut db = RootDatabase::default();
        let file = db.add_lone_file("a.ram".into(), text.clone());
        let position = FilePosition { file, offset: u32::try_from(offset).unwrap().into() };
        let found = hover(&db, position)
            .map(|hover| format!("{:?}\n{}", &text[hover.range], hover.markdown));
        expect.assert_eq(&found.unwrap_or_default());
    }

    #[test]
    fn an_instruction_says_what_it_does_and_what_it_reads() {
        check(
            "LOAD =4\nSTORE 2\nREAD 3\nAD$0D 2\nHALT\n",
            &expect![[r#"
                "ADD 2"
                **ADD**: Add the operand's value to the accumulator.

                Before it runs, the accumulator is `4`, `R2` is `4`."#]],
        );
    }

    #[test]
    fn values_the_run_decides_are_left_out() {
        check(
            "READ 1\nLOAD 1\nJGTZ$0 end\nend: HALT\n",
            &expect![[r#"
                "JGTZ end"
                **JGTZ**: Continue at a label if the accumulator is greater than zero."#]],
        );
    }

    #[test]
    fn unreachable_code_says_so() {
        check(
            "HALT\nWRI$0TE 1\n",
            &expect![[r#"
                "WRITE 1"
                **WRITE**: Write the operand's value to the output.

                No run of the program reaches it."#]],
        );
    }

    #[test]
    fn a_label_says_where_it_goes() {
        check(
            "loop: LOAD 1\n  JUMP lo$0op\nJUMP end\nend:\n",
            &expect![[r#"
                "loop"
                label **loop**: a jump here goes to `LOAD 1`"#]],
        );
        check(
            "JUMP en$0d\nend:\n",
            &expect![[r#"
                "end"
                label **end**: a jump here goes to the end of the program"#]],
        );
    }

    #[test]
    fn whitespace_and_unknown_instructions_show_nothing() {
        check("HALT\n$0\n", &expect![""]);
        check("FR$0OB 1\n", &expect![""]);
    }
}
