//! What each token is, for an editor to color.

use std::iter;

use ram_syntax::ast::{self, AstNode};
use ram_syntax::{NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken, T, TextRange};

/// The kinds of token an editor colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HighlightTag {
    /// A mnemonic, such as `LOAD`.
    Instruction,
    /// A label, where it is defined or used.
    Label,
    /// A module name in a `use` path.
    Module,
    /// `use`, `pub`, `reg` and `const`.
    Keyword,
    Number,
    /// `:`, `::`, `=`, `*`, `,` and the brackets.
    Operator,
    Comment,
}

/// One colored token. Tokens never span a line break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Highlight {
    pub range: TextRange,
    pub tag: HighlightTag,
}

/// The tokens of `file` that overlap `range`, in document order.
pub(crate) fn highlight(file: ast::SourceFile<'_>, range: Option<TextRange>) -> Vec<Highlight> {
    file.syntax()
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|token| range.is_none_or(|range| range.intersect(token.text_range()).is_some()))
        .filter_map(|token| Some(Highlight { range: token.text_range(), tag: tag(token)? }))
        .collect()
}

fn tag(token: &SyntaxToken) -> Option<HighlightTag> {
    let parent = token.parent();
    Some(match token.kind() {
        SyntaxKind::IDENT => match parent.kind() {
            SyntaxKind::INSTRUCTION => HighlightTag::Instruction,
            SyntaxKind::NAME_REF
                if parent.parent()?.kind() == SyntaxKind::PATH && names_a_module(parent) =>
            {
                HighlightTag::Module
            }
            SyntaxKind::NAME | SyntaxKind::NAME_REF => HighlightTag::Label,
            _ => return None,
        },
        SyntaxKind::NUMBER => HighlightTag::Number,
        SyntaxKind::COMMENT => HighlightTag::Comment,
        T![use] | T![pub] | T![reg] | T![const] => HighlightTag::Keyword,
        T![:] | T![::] | T![=] | T![*] | T![,] | T!['['] | T![']'] | T!['{'] | T!['}'] => {
            HighlightTag::Operator
        }
        _ => return None,
    })
}

/// Whether a name in a `use` path is a module: a `::` follows it, in its path
/// or after the whole path. The last name of `use io::count` may be any item,
/// so it keeps the color of a plain name.
fn names_a_module(name_ref: &SyntaxNode) -> bool {
    let colons_after = |node: &SyntaxNode| {
        iter::successors(node.next_sibling_or_token(), |it| match it {
            NodeOrToken::Node(node) => node.next_sibling_or_token(),
            NodeOrToken::Token(token) => token.next_sibling_or_token(),
        })
        .find(|it| it.kind() != SyntaxKind::WHITESPACE)
        .is_some_and(|it| it.kind() == T![::])
    };
    colons_after(name_ref) || name_ref.parent().is_some_and(colons_after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_tagged_by_their_place_in_the_tree() {
        let text = "loop: LOAD =5 # c\n  JUMP loop\nuse math::sqrt\n";
        let parse = ram_syntax::parse(text);
        let tags: Vec<(&str, HighlightTag)> =
            highlight(parse.tree(), None).into_iter().map(|it| (&text[it.range], it.tag)).collect();
        assert_eq!(
            tags,
            [
                ("loop", HighlightTag::Label),
                (":", HighlightTag::Operator),
                ("LOAD", HighlightTag::Instruction),
                ("=", HighlightTag::Operator),
                ("5", HighlightTag::Number),
                ("# c", HighlightTag::Comment),
                ("JUMP", HighlightTag::Instruction),
                ("loop", HighlightTag::Label),
                ("use", HighlightTag::Keyword),
                ("math", HighlightTag::Module),
                ("::", HighlightTag::Operator),
                ("sqrt", HighlightTag::Label),
            ]
        );
    }

    #[test]
    fn a_range_keeps_the_tokens_it_touches() {
        let text = "LOAD =5\nJUMP end\nend: HALT\n";
        let parse = ram_syntax::parse(text);
        let second_line = TextRange::new(8.into(), 16.into());
        let found: Vec<&str> =
            highlight(parse.tree(), Some(second_line)).iter().map(|it| &text[it.range]).collect();
        assert_eq!(found, ["JUMP", "end"]);
    }
}
