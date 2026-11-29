//! Splits text into tokens.

use std::ops::Range;

use ram_syntax::SyntaxKind::{
    self, COLON, COMMA, COMMENT_TEXT, EOF, EQUALS, ERROR_TOKEN, HASH, HASH_STAR, IDENTIFIER,
    LBRACE, LBRACKET, MOD_KW, NEWLINE, NUMBER, RBRACE, RBRACKET, STAR, STRING, USE_KW, WHITESPACE,
};

/// The tokens of a text, stored as kinds and start offsets.
///
/// Token `i` covers `range(i)`, and consecutive tokens touch, so the tokens
/// tile the text without gaps. That is what makes the tree lossless.
#[derive(Debug)]
pub struct Lexed<'t> {
    text: &'t str,
    kinds: Vec<SyntaxKind>,
    /// One start per token, then the length of the text, so that the end of
    /// token `i` is always `starts[i + 1]`.
    starts: Vec<u32>,
}

impl<'t> Lexed<'t> {
    /// # Panics
    ///
    /// If `text` is 4 GiB or longer. Offsets are `u32`, as they are in the tree.
    pub fn new(text: &'t str) -> Self {
        let end = u32::try_from(text.len()).expect("source text is shorter than 4 GiB");
        let mut lexed = Self { text, kinds: Vec::new(), starts: Vec::new() };
        let mut offset = 0;
        while offset < text.len() {
            let (kind, len) = token(&text[offset..]);
            lexed.push(kind, offset);
            offset += len;
            if matches!(kind, HASH | HASH_STAR) {
                let len = text[offset..].find('\n').unwrap_or(text.len() - offset);
                if len > 0 {
                    lexed.push(COMMENT_TEXT, offset);
                    offset += len;
                }
            }
        }
        lexed.starts.push(end);
        lexed
    }

    fn push(&mut self, kind: SyntaxKind, offset: usize) {
        self.kinds.push(kind);
        // Cannot truncate: `new` checked that the whole text fits in a `u32`.
        #[expect(clippy::cast_possible_truncation)]
        self.starts.push(offset as u32);
    }

    pub fn len(&self) -> usize {
        self.kinds.len()
    }

    /// The kind of token `i`, or `EOF` past the last token.
    pub fn kind(&self, i: usize) -> SyntaxKind {
        self.kinds.get(i).copied().unwrap_or(EOF)
    }

    /// # Panics
    ///
    /// If there is no token `i`.
    pub fn text(&self, i: usize) -> &'t str {
        &self.text[self.range(i)]
    }

    /// # Panics
    ///
    /// If there is no token `i`.
    pub fn range(&self, i: usize) -> Range<usize> {
        self.starts[i] as usize..self.starts[i + 1] as usize
    }
}

/// The kind and byte length of the token at the start of `rest`, which is not
/// empty.
fn token(rest: &str) -> (SyntaxKind, usize) {
    let first = rest.chars().next().expect("there is text left to lex");
    let kind = match first {
        '\n' => NEWLINE,
        '#' if rest[1..].starts_with('*') => return (HASH_STAR, 2),
        '#' => HASH,
        ':' => COLON,
        '*' => STAR,
        '=' => EQUALS,
        '[' => LBRACKET,
        ']' => RBRACKET,
        '{' => LBRACE,
        '}' => RBRACE,
        ',' => COMMA,
        '"' | '\'' => return (STRING, string_len(rest, first)),
        c if c.is_whitespace() => {
            return (WHITESPACE, prefix_len(rest, |c| c.is_whitespace() && c != '\n'));
        }
        c if c.is_ascii_digit() => return (NUMBER, prefix_len(rest, |c| c.is_ascii_digit())),
        c if c.is_ascii_alphabetic() => {
            let len = 1 + prefix_len(&rest[1..], |c| c.is_ascii_alphanumeric() || c == '_');
            let kind = match &rest[..len] {
                "mod" => MOD_KW,
                "use" => USE_KW,
                _ => IDENTIFIER,
            };
            return (kind, len);
        }
        _ => ERROR_TOKEN,
    };
    (kind, first.len_utf8())
}

/// The length of the longest prefix of `text` whose characters all match.
fn prefix_len(text: &str, matches: impl Fn(char) -> bool) -> usize {
    text.find(|c| !matches(c)).unwrap_or(text.len())
}

/// The length of the string literal at the start of `rest`. An unterminated
/// literal stops before the end of its line, so the next line still lexes.
fn string_len(rest: &str, quote: char) -> usize {
    let mut chars = rest.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            // The escaped character is part of the literal, even a quote.
            '\\' => _ = chars.next(),
            '\n' => return i,
            c if c == quote => return i + c.len_utf8(),
            _ => {}
        }
    }
    rest.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<SyntaxKind> {
        let lexed = Lexed::new(text);
        (0..lexed.len()).map(|i| lexed.kind(i)).collect()
    }

    #[test]
    fn comments_split_into_marker_and_text() {
        assert_eq!(
            kinds("LOAD 1 # Load value\n"),
            [IDENTIFIER, WHITESPACE, NUMBER, WHITESPACE, HASH, COMMENT_TEXT, NEWLINE]
        );
        assert_eq!(kinds("#* doc"), [HASH_STAR, COMMENT_TEXT]);
        assert_eq!(kinds("#\n"), [HASH, NEWLINE]);
    }

    #[test]
    fn tokens_tile_the_text() {
        let text = "x: \"open\n\t=é[2]";
        let lexed = Lexed::new(text);
        let joined: String = (0..lexed.len()).map(|i| lexed.text(i)).collect();
        assert_eq!(joined, text);
        assert_eq!(lexed.text(3), "\"open");
        assert_eq!(lexed.kind(lexed.len()), EOF);
    }
}
