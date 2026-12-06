//! Generates `SyntaxKind` and `T!`.

use std::fmt::Write;

use super::HEADER;
use super::model::Model;

pub(crate) fn generate(model: &Model) -> String {
    let kinds: Vec<&str> = std::iter::once("EOF")
        .chain(model.tokens.iter().map(|token| token.kind.as_str()))
        .chain(model.nodes.iter().map(|node| node.kind.as_str()))
        .collect();
    let fixed: Vec<(&str, &str)> =
        model.tokens.iter().filter_map(|token| Some((token.kind.as_str(), token.text?))).collect();

    let mut out = String::from(HEADER);
    out.push_str(
        "\
/// The kind of a token or a node.
///
/// Token kinds come first, then node kinds, in the order of `ram.ungram`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u16)]
#[allow(non_camel_case_types)]
pub enum SyntaxKind {
    /// Past the last token. Only the parser sees it; trees never hold it.
",
    );
    for kind in &kinds {
        if let Some((_, text)) = fixed.iter().find(|(fixed, _)| fixed == kind) {
            writeln!(out, "    /// `{text}`").unwrap();
        }
        writeln!(out, "    {kind},").unwrap();
    }
    out.push_str("}\n\nimpl SyntaxKind {\n");
    writeln!(out, "    const ALL: [Self; {}] = [", kinds.len()).unwrap();
    for kind in &kinds {
        writeln!(out, "        Self::{kind},").unwrap();
    }
    out.push_str(
        "    ];

    /// The text of punctuation and keywords, which never varies.
    pub fn fixed_text(self) -> Option<&'static str> {
        match self {
",
    );
    for (kind, text) in &fixed {
        writeln!(out, "            Self::{kind} => Some({text:?}),").unwrap();
    }
    out.push_str(
        "            _ => None,
        }
    }

    pub fn is_keyword(self) -> bool {
",
    );
    let keywords: Vec<String> = model
        .tokens
        .iter()
        .filter(|token| token.kind.ends_with("_KW"))
        .map(|token| format!("Self::{}", token.kind))
        .collect();
    writeln!(out, "        matches!(self, {})", keywords.join(" | ")).unwrap();
    out.push_str(
        "    }

    /// The keyword spelled `text`, if there is one.
    pub fn from_keyword(text: &str) -> Option<Self> {
        match text {
",
    );
    for token in model.tokens.iter().filter(|token| token.kind.ends_with("_KW")) {
        writeln!(out, "            {:?} => Some(Self::{}),", token.text.unwrap(), token.kind)
            .unwrap();
    }
    out.push_str(
        "            _ => None,
        }
    }
}

impl cstree::Syntax for SyntaxKind {
    fn from_raw(raw: cstree::RawSyntaxKind) -> Self {
        Self::ALL[raw.0 as usize]
    }

    fn into_raw(self) -> cstree::RawSyntaxKind {
        cstree::RawSyntaxKind(self as u32)
    }

    fn static_text(self) -> Option<&'static str> {
        self.fixed_text()
    }
}

/// The kind of a punctuation or keyword token, written as its text:
/// `T![:]`, `T!['[']`, `T![use]`.
#[macro_export]
macro_rules! T {
",
    );
    for (kind, text) in &fixed {
        let pattern = match *text {
            // Delimiters must be quoted, or the macro's own brackets
            // stop balancing.
            "[" | "]" | "{" | "}" => format!("'{text}'"),
            _ => (*text).to_owned(),
        };
        writeln!(out, "    [{pattern}] => {{ $crate::SyntaxKind::{kind} }};").unwrap();
    }
    out.push_str("}\n");
    out
}
