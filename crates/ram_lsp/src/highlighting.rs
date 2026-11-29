use ram_syntax::ast::{self, AstNode};
use ram_syntax::{NodeOrToken, SyntaxKind, SyntaxToken, T};
use tower_lsp_server::ls_types::{
    SemanticToken, SemanticTokenModifier, SemanticTokenType, SemanticTokens, SemanticTokensLegend,
};

/// Indices into the token types of [`semantic_tokens_legend`].
mod token_type {
    pub(super) const KEYWORD: u32 = 0;
    pub(super) const FUNCTION: u32 = 1;
    pub(super) const NUMBER: u32 = 2;
    pub(super) const OPERATOR: u32 = 3;
    pub(super) const COMMENT: u32 = 4;
    pub(super) const TYPE: u32 = 8;
}

/// Get the semantic tokens legend for RAM
pub fn semantic_tokens_legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: vec![
            SemanticTokenType::KEYWORD,     // 0: Instructions
            SemanticTokenType::FUNCTION,    // 1: Labels
            SemanticTokenType::NUMBER,      // 2: Numbers
            SemanticTokenType::OPERATOR,    // 3: Operators
            SemanticTokenType::COMMENT,     // 4: Comments
            SemanticTokenType::STRING,      // 5: Strings
            SemanticTokenType::VARIABLE,    // 6: Variables
            SemanticTokenType::PARAMETER,   // 7: Parameters
            SemanticTokenType::TYPE,        // 8: Types
            SemanticTokenType::ENUM_MEMBER, // 9: Enum members
        ],
        token_modifiers: vec![
            SemanticTokenModifier::DECLARATION, // 0: Declaration
            SemanticTokenModifier::DEFINITION,  // 1: Definition
            SemanticTokenModifier::READONLY,    // 2: Readonly
            SemanticTokenModifier::STATIC,      // 3: Static
            SemanticTokenModifier::DEPRECATED,  // 4: Deprecated
        ],
    }
}

/// The semantic tokens of a file, in document order and delta-encoded.
///
/// Positions count UTF-16 code units, the LSP default. Only `NEWLINE` tokens
/// hold a line break, which keeps the position tracking to one pass.
pub fn semantic_tokens(file: ast::SourceFile<'_>) -> Vec<SemanticToken> {
    let mut tokens = Vec::new();
    let (mut line, mut column) = (0, 0);
    let (mut prev_line, mut prev_column) = (0, 0);
    for token in file.syntax().descendants_with_tokens().filter_map(NodeOrToken::into_token) {
        if token.kind() == SyntaxKind::NEWLINE {
            line += 1;
            column = 0;
            continue;
        }
        let length = utf16_len(token.text());
        if let Some(token_type) = token_type(token) {
            tokens.push(SemanticToken {
                delta_line: line - prev_line,
                delta_start: if line == prev_line { column - prev_column } else { column },
                length,
                token_type,
                token_modifiers_bitset: 0,
            });
            (prev_line, prev_column) = (line, column);
        }
        column += length;
    }
    tokens
}

fn token_type(token: &SyntaxToken) -> Option<u32> {
    let parent = token.parent();
    Some(match token.kind() {
        SyntaxKind::IDENT => match parent.kind() {
            SyntaxKind::INSTRUCTION => token_type::KEYWORD,
            SyntaxKind::NAME if parent.parent()?.kind() == SyntaxKind::MOD_DECL => token_type::TYPE,
            SyntaxKind::NAME_REF if parent.parent()?.kind() == SyntaxKind::USE_PATH => {
                token_type::TYPE
            }
            SyntaxKind::NAME | SyntaxKind::NAME_REF => token_type::FUNCTION,
            _ => return None,
        },
        SyntaxKind::NUMBER => token_type::NUMBER,
        SyntaxKind::COMMENT => token_type::COMMENT,
        T![mod] | T![use] => token_type::KEYWORD,
        T![:] | T![::] | T![=] | T![*] | T!['['] | T![']'] => token_type::OPERATOR,
        _ => return None,
    })
}

fn utf16_len(text: &str) -> u32 {
    u32::try_from(text.encode_utf16().count()).expect("a token is shorter than 4 GiB")
}

/// Convert semantic tokens to LSP semantic tokens
pub fn to_lsp_semantic_tokens(tokens: Vec<SemanticToken>) -> SemanticTokens {
    SemanticTokens { result_id: None, data: tokens }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_classified_by_their_place_in_the_tree() {
        let parse = ram_syntax::parse("loop: LOAD =5 # c\n  JUMP loop\n");
        let found: Vec<(u32, u32, u32, u32)> = semantic_tokens(parse.tree())
            .iter()
            .map(|it| (it.delta_line, it.delta_start, it.length, it.token_type))
            .collect();
        assert_eq!(
            found,
            [
                (0, 0, 4, token_type::FUNCTION), // loop
                (0, 4, 1, token_type::OPERATOR), // :
                (0, 2, 4, token_type::KEYWORD),  // LOAD
                (0, 5, 1, token_type::OPERATOR), // =
                (0, 1, 1, token_type::NUMBER),   // 5
                (0, 2, 3, token_type::COMMENT),  // # c
                (1, 2, 4, token_type::KEYWORD),  // JUMP
                (0, 5, 4, token_type::FUNCTION), // loop
            ]
        );
    }
}
