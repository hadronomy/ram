//! Generates the typed nodes, enums and tokens of `ram_syntax::ast`.

use std::fmt::Write;

use super::HEADER;
use super::model::{Enum, Field, Model, Node, TokenKind};

pub(crate) fn generate(model: &Model) -> String {
    let mut out = String::from(HEADER);
    out.push_str(
        "\
use std::fmt;

use super::{AstNode, AstToken, HasName, Rebind, sealed, support};
use crate::{SyntaxKind, SyntaxNode, SyntaxToken};
",
    );
    for node in &model.nodes {
        node_struct(&mut out, node);
    }
    for item in &model.enums {
        node_enum(&mut out, model, item);
    }
    for token in model.tokens.iter().filter(|token| token.ast.is_some()) {
        token_struct(&mut out, token);
    }
    out
}

fn node_struct(out: &mut String, node: &Node) {
    let name = &node.name;
    out.push('\n');
    doc(out, &node.doc);
    writeln!(
        out,
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct {name}<'a>(&'a SyntaxNode);"
    )
    .unwrap();

    if !node.fields.is_empty() {
        writeln!(out, "\nimpl<'a> {name}<'a> {{").unwrap();
        for (i, field) in node.fields.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            accessor(out, field);
        }
        out.push_str("}\n");
    }
    for name_trait in &node.traits {
        writeln!(out, "\nimpl<'a> {name_trait}<'a> for {name}<'a> {{}}").unwrap();
    }
    writeln!(
        out,
        "
impl<'a> AstNode<'a> for {name}<'a> {{
    fn can_cast(kind: SyntaxKind) -> bool {{
        kind == SyntaxKind::{kind}
    }}

    fn cast(node: &'a SyntaxNode) -> Option<Self> {{
        Self::can_cast(node.kind()).then_some(Self(node))
    }}

    fn syntax(self) -> &'a SyntaxNode {{
        self.0
    }}
}}",
        kind = node.kind
    )
    .unwrap();
    common_impls(out, name);
}

fn accessor(out: &mut String, field: &Field) {
    match field {
        Field::Node { method, ty, many: false } => writeln!(
            out,
            "    pub fn {method}(self) -> Option<{ty}<'a>> {{
        support::child(self.0)
    }}"
        ),
        Field::Node { method, ty, many: true } => writeln!(
            out,
            "    pub fn {method}(self) -> impl Iterator<Item = {ty}<'a>> + use<'a> {{
        support::children(self.0)
    }}"
        ),
        Field::Token { method, ast: Some(ast), .. } => writeln!(
            out,
            "    pub fn {method}(self) -> Option<{ast}<'a>> {{
        support::token(self.0)
    }}"
        ),
        Field::Token { method, kind, ast: None } => writeln!(
            out,
            "    pub fn {method}(self) -> Option<&'a SyntaxToken> {{
        support::token_of_kind(self.0, SyntaxKind::{kind})
    }}"
        ),
    }
    .unwrap();
}

fn node_enum(out: &mut String, model: &Model, item: &Enum) {
    let name = &item.name;
    out.push('\n');
    doc(out, &item.doc);
    writeln!(out, "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]\npub enum {name}<'a> {{")
        .unwrap();
    for variant in &item.variants {
        writeln!(out, "    {variant}({variant}<'a>),").unwrap();
    }
    out.push_str("}\n");
    for variant in &item.variants {
        writeln!(
            out,
            "
impl<'a> From<{variant}<'a>> for {name}<'a> {{
    fn from(node: {variant}<'a>) -> Self {{
        Self::{variant}(node)
    }}
}}"
        )
        .unwrap();
    }

    let kinds: Vec<String> = item
        .variants
        .iter()
        .map(|variant| format!("SyntaxKind::{}", model.node(variant).kind))
        .collect();
    writeln!(
        out,
        "
impl<'a> AstNode<'a> for {name}<'a> {{
    fn can_cast(kind: SyntaxKind) -> bool {{
        matches!(kind, {})
    }}

    fn cast(node: &'a SyntaxNode) -> Option<Self> {{
        match node.kind() {{",
        kinds.join(" | ")
    )
    .unwrap();
    for (variant, kind) in item.variants.iter().zip(&kinds) {
        writeln!(out, "            {kind} => Some(Self::{variant}({variant}(node))),").unwrap();
    }
    out.push_str(
        "            _ => None,
        }
    }

    fn syntax(self) -> &'a SyntaxNode {
        match self {
",
    );
    for variant in &item.variants {
        writeln!(out, "            Self::{variant}(it) => it.syntax(),").unwrap();
    }
    out.push_str("        }\n    }\n}\n");
    common_impls(out, name);
}

/// The impls every node and enum share.
fn common_impls(out: &mut String, name: &str) {
    writeln!(
        out,
        "
impl sealed::Sealed for {name}<'_> {{}}

impl Rebind for {name}<'_> {{
    type At<'a> = {name}<'a>;
}}

/// The node's source text, trivia included.
impl fmt::Display for {name}<'_> {{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {{
        fmt::Display::fmt(self.syntax(), f)
    }}
}}"
    )
    .unwrap();
}

fn token_struct(out: &mut String, token: &TokenKind) {
    let name = token.ast.expect("only typed tokens get a struct");
    writeln!(
        out,
        "
/// A `{kind}` token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct {name}<'a>(&'a SyntaxToken);

impl<'a> AstToken<'a> for {name}<'a> {{
    fn can_cast(kind: SyntaxKind) -> bool {{
        kind == SyntaxKind::{kind}
    }}

    fn cast(token: &'a SyntaxToken) -> Option<Self> {{
        Self::can_cast(token.kind()).then_some(Self(token))
    }}

    fn syntax(self) -> &'a SyntaxToken {{
        self.0
    }}
}}

impl sealed::Sealed for {name}<'_> {{}}

impl fmt::Display for {name}<'_> {{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {{
        f.write_str(self.text())
    }}
}}",
        kind = token.kind
    )
    .unwrap();
}

fn doc(out: &mut String, lines: &[String]) {
    for line in lines {
        if line.is_empty() {
            out.push_str("///\n");
        } else {
            writeln!(out, "/// {line}").unwrap();
        }
    }
}
