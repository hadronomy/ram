//! Properties of the features on programs nobody wrote by hand.
//!
//! The editor sends every half-typed line through these features, so they
//! must answer for any text: no panic, and no range outside the text or
//! inside a character. And a database that saw a run of edits must answer
//! like a new one that saw only the last text; salsa reuses old results, and
//! a query that reads something salsa does not track keeps a stale one.
//!
//! A failure shrinks to a short program; turn it into an example test in the
//! module it fails in.

use std::fmt::Write as _;

use proptest::prelude::*;
use proptest::sample::{Index, select};
use ram_ide::prelude::*;
use ram_ide::{Analysis, FilePosition, RootDatabase, TextRange, TextSize};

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
const OTHER_LINES: &[&str] = &[
    "",
    "reg r",
    "pub reg q = 4",
    "const N = 3",
    "use m::*",
    "use m::x",
    "# a note",
    "#* a doc comment",
    "::",
    "{",
    "\t",
    ",",
];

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

/// One change to the text, the way a user makes it.
#[derive(Debug, Clone)]
enum Edit {
    /// A whole new line, before an existing line or at the end.
    InsertLine(Index, String),
    DeleteLine(Index),
    /// A few characters typed at any offset.
    Type(Index, &'static str),
    /// One character deleted.
    Erase(Index),
}

/// What a user types mid-line, including what splits or joins lines.
const TYPED: &[&str] = &[" ", "\n", "=", ":", "*", "[", "1", "x", "#", "LOAD "];

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        (any::<Index>(), line()).prop_map(|(at, line)| Edit::InsertLine(at, line)),
        any::<Index>().prop_map(Edit::DeleteLine),
        (any::<Index>(), select(TYPED)).prop_map(|(at, typed)| Edit::Type(at, typed)),
        any::<Index>().prop_map(Edit::Erase),
    ]
}

impl Edit {
    fn apply(&self, text: &mut String) {
        let line_starts: Vec<usize> =
            [0].into_iter().chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
        let boundaries: Vec<usize> =
            text.char_indices().map(|(at, _)| at).chain([text.len()]).collect();
        match self {
            Self::InsertLine(at, line) => {
                text.insert_str(*at.get(&line_starts), &format!("{line}\n"));
            }
            Self::DeleteLine(at) => {
                let start = *at.get(&line_starts);
                let end = text[start..].find('\n').map_or(text.len(), |end| start + end + 1);
                text.replace_range(start..end, "");
            }
            Self::Type(at, typed) => text.insert_str(*at.get(&boundaries), typed),
            Self::Erase(at) => {
                let start = *at.get(&boundaries);
                if let Some(erased) = text[start..].chars().next() {
                    text.replace_range(start..start + erased.len_utf8(), "");
                }
            }
        }
    }
}

/// Everything the features say about `file`, as text, with the hover,
/// definition, references and completions at every fifth offset.
fn observe(analysis: &Analysis, file: File, text: &str) -> Result<String, TestCaseError> {
    let mut out = String::new();
    writeln!(out, "{:?}", analysis.diagnostics(file)?).unwrap();
    writeln!(out, "{:?}", analysis.highlight(file, None)?).unwrap();
    for symbol in analysis.symbols(file)? {
        writeln!(out, "symbol {} {:?} {:?}", symbol.name, symbol.full_range, symbol.focus_range)
            .unwrap();
    }
    writeln!(out, "{}", analysis.control_flow_graph(file)?).unwrap();
    let offsets = text.char_indices().map(|(at, _)| at).chain([text.len()]).step_by(5);
    for offset in offsets {
        let position = FilePosition { file, offset: TextSize::try_from(offset).unwrap() };
        if let Some(hover) = analysis.hover(position)? {
            writeln!(out, "{offset}: hover {:?} {}", hover.range, hover.markdown).unwrap();
        }
        if let Some(target) = analysis.definition(position)? {
            writeln!(out, "{offset}: definition {:?}", target.focus_range).unwrap();
        }
        for reference in analysis.references(position)? {
            writeln!(out, "{offset}: reference {:?} {:?}", reference.range, reference.kind)
                .unwrap();
        }
        let labels: Vec<_> =
            analysis.completions(position)?.into_iter().map(|item| item.label).collect();
        writeln!(out, "{offset}: completions {labels:?}").unwrap();
    }
    Ok(out)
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
        let mut db = RootDatabase::default();
        let file = db.add_lone_file("a.ram".into(), text.clone());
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
                for edit in change.files.into_iter().flat_map(|it| it.edits) {
                    check_range(&text, edit.range, "a rename edit")?;
                }
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn an_edited_database_answers_like_a_new_one(
        text in program(),
        edits in prop::collection::vec(edit(), 1..20),
    ) {
        let mut db = RootDatabase::default();
        let file = db.add_lone_file("a.ram".into(), text.clone());
        let mut text = text;
        // Read everything first, so the edits below have results to reuse.
        observe(&db.analysis(), file, &text)?;
        for edit in &edits {
            edit.apply(&mut text);
            file.set_text(&mut db).to(text.clone());
            let edited = observe(&db.analysis(), file, &text)?;

            let mut fresh_db = RootDatabase::default();
            let fresh_file = fresh_db.add_lone_file("a.ram".into(), text.clone());
            let fresh = observe(&fresh_db.analysis(), fresh_file, &text)?;
            prop_assert_eq!(edited, fresh, "after {:?}, the text is {:?}", edit, text);
        }
    }
}
