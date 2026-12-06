//! The grammar, lowered to what the generators need: kinds, nodes and enums.

use ungrammar::{Grammar, Rule};

/// Tokens with fixed text, written in the grammar as that text.
const PUNCT: &[(&str, &str)] = &[
    (":", "COLON"),
    (",", "COMMA"),
    ("::", "COLON2"),
    ("=", "EQ"),
    ("*", "STAR"),
    ("[", "L_BRACK"),
    ("]", "R_BRACK"),
    ("{", "L_CURLY"),
    ("}", "R_CURLY"),
];

/// Keywords, written in the grammar as their text. Each kind is `<TEXT>_KW`.
const KEYWORDS: &[&str] = &["use", "pub", "reg", "const"];

/// Tokens whose text varies, written in the grammar as their kind in lower
/// case. The second column names the typed token in `ast`, for the tokens
/// whose text is worth reading.
const TEXT_TOKENS: &[(&str, Option<&str>)] = &[
    ("IDENT", Some("Ident")),
    ("NUMBER", Some("Number")),
    ("COMMENT", Some("Comment")),
    ("WHITESPACE", None),
    ("NEWLINE", None),
    // Also the kind of the nodes that hold text the grammar could not place.
    ("ERROR", None),
];

pub(crate) struct Model {
    pub(crate) tokens: Vec<TokenKind>,
    pub(crate) nodes: Vec<Node>,
    pub(crate) enums: Vec<Enum>,
}

pub(crate) struct TokenKind {
    pub(crate) kind: String,
    /// The fixed text of punctuation and keywords.
    pub(crate) text: Option<&'static str>,
    pub(crate) ast: Option<&'static str>,
}

/// A rule that is a sequence: one struct in `ast` and one syntax kind.
pub(crate) struct Node {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) doc: Vec<String>,
    pub(crate) fields: Vec<Field>,
    /// Shared accessors this node gets through a trait instead of a method.
    pub(crate) traits: Vec<&'static str>,
}

/// A rule that is a choice between nodes: one enum in `ast`.
pub(crate) struct Enum {
    pub(crate) name: String,
    pub(crate) doc: Vec<String>,
    pub(crate) variants: Vec<String>,
}

pub(crate) enum Field {
    Node { method: String, ty: String, many: bool },
    Token { method: String, kind: String, ast: Option<&'static str> },
}

impl Model {
    pub(crate) fn node(&self, name: &str) -> &Node {
        self.nodes.iter().find(|node| node.name == name).expect("variants are nodes")
    }
}

pub(crate) fn lower(grammar: &Grammar, source: &str) -> Model {
    let tokens = token_kinds();
    let mut nodes = Vec::new();
    let mut enums = Vec::new();
    for node in grammar.iter() {
        let data = &grammar[node];
        let doc = doc_comment(source, &data.name);
        if let Some(variants) = choice_of_nodes(grammar, &data.rule) {
            enums.push(Enum { name: data.name.clone(), doc, variants });
            continue;
        }

        let mut fields = Vec::new();
        lower_rule(grammar, &tokens, &data.rule, None, false, &mut fields);
        let mut traits = Vec::new();
        if let Some(index) = fields
            .iter()
            .position(|field| matches!(field, Field::Node { ty, many: false, .. } if ty == "Name"))
        {
            fields.remove(index);
            traits.push("HasName");
        }

        let mut doc = doc;
        doc.extend([
            "```text".to_owned(),
            format!("{} = {}", data.name, show(grammar, &data.rule, false)),
            "```".to_owned(),
        ]);
        nodes.push(Node {
            kind: screaming_snake(&data.name),
            name: data.name.clone(),
            doc,
            fields,
            traits,
        });
    }
    for item in &enums {
        for variant in &item.variants {
            assert!(
                nodes.iter().any(|node| &node.name == variant),
                "`{}` lists `{variant}`, which is not a sequence; choices of choices are not supported",
                item.name
            );
        }
    }
    Model { tokens, nodes, enums }
}

fn token_kinds() -> Vec<TokenKind> {
    let punct = PUNCT.iter().map(|&(text, kind)| TokenKind {
        kind: kind.to_owned(),
        text: Some(text),
        ast: None,
    });
    let keywords = KEYWORDS.iter().map(|&text| TokenKind {
        kind: format!("{}_KW", text.to_uppercase()),
        text: Some(text),
        ast: None,
    });
    let text =
        TEXT_TOKENS.iter().map(|&(kind, ast)| TokenKind { kind: kind.to_owned(), text: None, ast });
    punct.chain(keywords).chain(text).collect()
}

/// The variants of a rule like `A = B | C`, where every alternative is a node.
fn choice_of_nodes(grammar: &Grammar, rule: &Rule) -> Option<Vec<String>> {
    let Rule::Alt(alternatives) = rule else { return None };
    alternatives
        .iter()
        .map(|rule| match rule {
            Rule::Node(node) => Some(grammar[*node].name.clone()),
            _ => None,
        })
        .collect()
}

fn lower_rule(
    grammar: &Grammar,
    tokens: &[TokenKind],
    rule: &Rule,
    label: Option<&str>,
    many: bool,
    fields: &mut Vec<Field>,
) {
    match rule {
        Rule::Labeled { label, rule } => {
            lower_rule(grammar, tokens, rule, Some(label), many, fields);
        }
        Rule::Node(node) => {
            let ty = grammar[*node].name.clone();
            // A node that appears twice in one rule cannot be told apart by
            // type, so it gets one accessor for all of them.
            if let Some(Field::Node { many, method, .. }) = fields
                .iter_mut()
                .find(|field| matches!(field, Field::Node { ty: other, .. } if *other == ty))
            {
                if !*many {
                    *many = true;
                    method.push('s');
                }
                return;
            }
            let method =
                label.map_or_else(|| snake(&ty) + if many { "s" } else { "" }, str::to_owned);
            fields.push(Field::Node { method, ty, many });
        }
        Rule::Token(token) => {
            let token = token_kind(tokens, &grammar[*token].name);
            if fields
                .iter()
                .any(|field| matches!(field, Field::Token { kind, .. } if *kind == token.kind))
            {
                return;
            }
            let method = match (label, token.ast) {
                (Some(label), _) => label.to_owned(),
                (None, Some(ast)) => snake(ast),
                (None, None) => format!("{}_token", token.kind.to_lowercase()),
            };
            fields.push(Field::Token { method, kind: token.kind.clone(), ast: token.ast });
        }
        Rule::Seq(rules) | Rule::Alt(rules) => {
            for rule in rules {
                lower_rule(grammar, tokens, rule, label, many, fields);
            }
        }
        Rule::Opt(rule) => lower_rule(grammar, tokens, rule, label, many, fields),
        Rule::Rep(rule) => lower_rule(grammar, tokens, rule, label, true, fields),
    }
}

fn token_kind<'t>(tokens: &'t [TokenKind], name: &str) -> &'t TokenKind {
    tokens
        .iter()
        .find(|token| {
            token.text == Some(name) || token.text.is_none() && token.kind == name.to_uppercase()
        })
        .unwrap_or_else(|| {
            panic!("ram.ungram uses the token '{name}', which the token table does not define")
        })
}

/// The rule as the grammar writes it, for documentation.
fn show(grammar: &Grammar, rule: &Rule, nested: bool) -> String {
    match rule {
        Rule::Labeled { label, rule } => format!("{label}:{}", show(grammar, rule, true)),
        Rule::Node(node) => grammar[*node].name.clone(),
        Rule::Token(token) => format!("'{}'", grammar[*token].name),
        Rule::Seq(rules) => {
            let text =
                rules.iter().map(|rule| show(grammar, rule, true)).collect::<Vec<_>>().join(" ");
            if nested { format!("({text})") } else { text }
        }
        Rule::Alt(rules) => {
            let text =
                rules.iter().map(|rule| show(grammar, rule, true)).collect::<Vec<_>>().join(" | ");
            if nested { format!("({text})") } else { text }
        }
        Rule::Opt(rule) => format!("{}?", show(grammar, rule, true)),
        Rule::Rep(rule) => format!("{}*", show(grammar, rule, true)),
    }
}

/// The `//` lines directly above the rule for `name`. Ungrammar drops
/// comments, so they are read from the source.
fn doc_comment(source: &str, name: &str) -> Vec<String> {
    let lines: Vec<&str> = source.lines().collect();
    let Some(start) = lines.iter().position(|line| line.trim_end() == format!("{name} =")) else {
        return Vec::new();
    };
    let mut doc: Vec<String> = lines[..start]
        .iter()
        .rev()
        .map_while(|line| line.strip_prefix("//"))
        .map(|line| line.strip_prefix(' ').unwrap_or(line).to_owned())
        .collect();
    doc.reverse();
    if !doc.is_empty() {
        doc.push(String::new());
    }
    doc
}

pub(crate) fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn screaming_snake(name: &str) -> String {
    snake(name).to_uppercase()
}
