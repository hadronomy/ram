//! Properties of the features on programs nobody wrote by hand.
//!
//! The editor sends every half-typed line through these features, so they
//! must answer for any text: no panic, and no range outside the text or
//! inside a character. A failure shrinks to a short program; turn it into an
//! example test in the module it fails in.

use std::fmt::Write as _;

use proptest::prelude::*;
use proptest::sample::select;
use ram_ide::prelude::*;
use ram_ide::{FilePosition, RootDatabase, TextRange, TextSize};

const LABELS: &[&str] = &["loop", "end", "x", "a1", "Loop", "é"];

/// Every mnemonic, a lowercase one, an alias and one that does not exist.
const MNEMONICS: &[&str] = &[
    "LOAD", "load", "STORE", "ADD", "SUB", "MUL", "DIV", "READ", "WRITE", "JUMP", "JMP", "JGTZ",
    "JZERO", "HALT", "FROB",
];

/// Every operand form, values at the edges, and broken forms.
const OPERANDS: &[&str] = &[
    "",
    "=3",
    "=-7",
    "=0",
    "0",
    "1",
    "65536",
    "*2",
    "2[3]",
    "x[5]",
    "1[",
    "=",
    "*",
    "[]",
    "loop",
    "end",
    "nowhere",
    "99999999999999999999",
    "=9223372036854775807",
    "\"s\"",
];

/// Lines that are not instructions.
const OTHER_LINES: &[&str] =
    &["", "mod m", "use m::*", "use m::x", "# a note", "#* a doc comment", "::", "{", "\t", ","];

fn instruction() -> impl Strategy<Value = String> {
    let label = prop::option::of(select(LABELS));
    let comment = prop::option::of(Just("  # why"));
    (label, select(MNEMONICS), select(OPERANDS), comment).prop_map(
        |(label, mnemonic, operand, comment)| {
            let mut line = String::new();
            if let Some(label) = label {
                write!(line, "{label}: ").unwrap();
            }
            line.push_str(mnemonic);
            if !operand.is_empty() {
                write!(line, " {operand}").unwrap();
            }
            line.push_str(comment.unwrap_or_default());
            line
        },
    )
}

fn line() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => instruction(),
        1 => select(OTHER_LINES).prop_map(str::to_owned),
        1 => select(LABELS).prop_map(|label| format!("{label}:")),
    ]
}

/// Programs of up to 30 lines, with either line ending.
fn program() -> impl Strategy<Value = String> {
    let lines = prop::collection::vec(line(), 0..30);
    (lines, select(&["\n", "\r\n"][..]), any::<bool>()).prop_map(|(lines, eol, last)| {
        let mut text = lines.join(eol);
        if last {
            text.push_str(eol);
        }
        text
    })
}

/// Fails unless `range` lies in `text` and starts and ends between
/// characters, where the editor's line index can convert it.
fn check_range(text: &str, range: TextRange, what: &str) -> Result<(), TestCaseError> {
    let (start, end) = (usize::from(range.start()), usize::from(range.end()));
    prop_assert!(
        end <= text.len() && text.is_char_boundary(start) && text.is_char_boundary(end),
        "{what} {range:?} is not a range of the {} bytes of text",
        text.len(),
    );
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn every_feature_answers_at_every_offset(text in program()) {
        let db = RootDatabase::default();
        let file = File::new(&db, "a.ram".into(), text.clone());
        let analysis = db.analysis();

        for diagnostic in analysis.diagnostics(file)? {
            for (span, _) in &diagnostic.labeled_spans {
                let range = TextRange::new(
                    TextSize::try_from(span.start).unwrap(),
                    TextSize::try_from(span.end).unwrap(),
                );
                check_range(&text, range, "a diagnostic")?;
            }
        }
        for highlight in analysis.highlight(file, None)? {
            check_range(&text, highlight.range, "a highlight")?;
        }
        for symbol in analysis.symbols(file)? {
            check_range(&text, symbol.full_range, "a symbol")?;
            check_range(&text, symbol.focus_range, "a symbol's name")?;
        }
        analysis.control_flow_graph(file)?;

        let offsets = text.char_indices().map(|(at, _)| at).chain([text.len()]);
        for offset in offsets {
            let offset = TextSize::try_from(offset).unwrap();
            let position = FilePosition { file, offset };
            analysis.completions(position)?;
            if let Some(hover) = analysis.hover(position)? {
                check_range(&text, hover.range, "a hover")?;
            }
            if let Some(target) = analysis.definition(position)? {
                check_range(&text, target.focus_range, "a definition")?;
            }
            for reference in analysis.references(position)? {
                check_range(&text, reference.range, "a reference")?;
            }
            if let Ok(range) = analysis.prepare_rename(position)? {
                check_range(&text, range, "a rename's name")?;
            }
            if let Ok(change) = analysis.rename(position, "renamed")? {
                for edit in change.edits {
                    check_range(&text, edit.range, "a rename edit")?;
                }
            }
        }
    }
}
