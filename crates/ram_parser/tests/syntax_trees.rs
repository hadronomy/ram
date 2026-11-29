//! Every example program and parser case parses to the tree recorded for it
//! in `test_data/`, and parsing any text at all gives back a tree that holds
//! exactly that text.
//!
//! Run with `UPDATE_EXPECT=1` to rewrite the recorded trees after a change
//! that is meant to alter them.

use std::fmt::Write;
use std::path::Path;

use proptest::prelude::*;
use ram_syntax::{AstNode, Program, ResolvedNode, SyntaxNode};

fn parse(text: &str) -> (ResolvedNode, Vec<ram_parser::Diagnostic>) {
    let (events, errors) = ram_parser::parse(text);
    let (tree, cache) = ram_parser::build_tree(events);
    (SyntaxNode::new_root_with_resolver(tree, cache), errors)
}

/// One line per node and token, indented by depth, then one line per error.
fn dump(text: &str) -> String {
    let (root, errors) = parse(text);
    let program = Program::cast(root).expect("the root is always a program");
    let mut out = String::new();
    let mut depth = 0;
    for event in program.syntax().preorder_with_tokens() {
        match event {
            cstree::traversal::WalkEvent::Enter(element) => {
                let indent = "  ".repeat(depth);
                let (kind, range) = (element.kind(), element.text_range());
                match element.as_token() {
                    Some(token) => writeln!(out, "{indent}{kind:?}@{range:?} {:?}", token.text()),
                    None => writeln!(out, "{indent}{kind:?}@{range:?}"),
                }
                .unwrap();
                depth += usize::from(element.as_node().is_some());
            }
            cstree::traversal::WalkEvent::Leave(element) => {
                depth -= usize::from(element.as_node().is_some());
            }
        }
    }
    for error in errors {
        let range = error.labeled_spans.first().map_or(0..0, |(span, _)| span.clone());
        writeln!(out, "error {range:?}: {}", error.message).unwrap();
    }
    out
}

/// Checks every `.ram` file in `inputs` against the `.rast` file of the same
/// name in `recorded`.
fn check_recorded_trees(inputs: &Path, recorded: &Path) {
    let mut programs: Vec<_> = std::fs::read_dir(inputs)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "ram"))
        .collect();
    programs.sort();

    for program in programs {
        let text = std::fs::read_to_string(&program).unwrap();
        let tree = recorded.join(program.with_extension("rast").file_name().unwrap());
        expect_test::expect_file![tree].assert_eq(&dump(&text));
    }
}

#[test]
fn example_programs_parse_to_their_recorded_trees() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("test_data");
    check_recorded_trees(&data.join("../../../inputs"), &data.join("inputs"));
}

#[test]
fn parser_cases_parse_to_their_recorded_trees() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("test_data/cases");
    check_recorded_trees(&cases, &cases);
}

/// The pieces the grammar reacts to. Text built from them reaches the
/// parser's recovery paths far more often than uniformly random text does.
const PIECES: &[&str] = &[
    "LOAD",
    "x",
    "loop",
    "mod",
    "use",
    "0",
    "42",
    "99999999999999999999",
    " ",
    "\t",
    "\n",
    "\r\n",
    ":",
    "::",
    "=",
    "*",
    "[",
    "]",
    "#",
    "#*",
    "\"",
    "{",
    ",",
    "é",
];

fn ram_like_text() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(PIECES), 0..64).prop_map(|pieces| pieces.concat())
}

proptest! {
    #[test]
    fn parsing_any_text_keeps_every_byte(text in "(\\PC|\n|\t|\r){0,300}") {
        prop_assert_eq!(parse(&text).0.to_string(), text);
    }

    #[test]
    fn parsing_ram_like_text_keeps_every_byte(text in ram_like_text()) {
        prop_assert_eq!(parse(&text).0.to_string(), text);
    }
}
