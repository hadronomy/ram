//! Splits text into tokens.

use std::ops::Range;

use crate::SyntaxKind::{self, COMMENT, ERROR, IDENT, NEWLINE, NUMBER, WHITESPACE};
use crate::T;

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
        let mut kinds = Vec::new();
        let mut starts = Vec::new();
        let mut offset = 0;
        while offset < text.len() {
            let (kind, len) = token(&text[offset..]);
            kinds.push(kind);
            // Cannot truncate: the whole text fits in a `u32`.
            #[expect(clippy::cast_possible_truncation)]
            starts.push(offset as u32);
            offset += len;
        }
        starts.push(end);
        Self { text, kinds, starts }
    }

    pub fn text(&self) -> &'t str {
        self.text
    }

    pub fn kinds(&self) -> &[SyntaxKind] {
        &self.kinds
    }

    pub fn len(&self) -> usize {
        self.kinds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }

    /// # Panics
    ///
    /// If there is no token `i`.
    pub fn kind(&self, i: usize) -> SyntaxKind {
        self.kinds[i]
    }

    /// # Panics
    ///
    /// If there is no token `i`.
    pub fn token_text(&self, i: usize) -> &'t str {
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
        // A comment runs to the end of its line. `#*` starts a doc comment.
        '#' => return (COMMENT, rest.find('\n').unwrap_or(rest.len())),
        ':' if rest[1..].starts_with(':') => return (T![::], 2),
        ':' => T![:],
        '=' => T![=],
        '*' => T![*],
        '[' => T!['['],
        ']' => T![']'],
        ',' => T![,],
        '{' => T!['{'],
        '}' => T!['}'],
        c if c.is_whitespace() => {
            return (WHITESPACE, prefix_len(rest, |c| c.is_whitespace() && c != '\n'));
        }
        c if c.is_ascii_digit() => return (NUMBER, prefix_len(rest, |c| c.is_ascii_digit())),
        c if c.is_ascii_alphabetic() => {
            let len = 1 + prefix_len(&rest[1..], |c| c.is_ascii_alphanumeric() || c == '_');
            return (SyntaxKind::from_keyword(&rest[..len]).unwrap_or(IDENT), len);
        }
        _ => ERROR,
    };
    (kind, first.len_utf8())
}

/// The length of the longest prefix of `text` whose characters all match.
fn prefix_len(text: &str, matches: impl Fn(char) -> bool) -> usize {
    text.find(|c| !matches(c)).unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<SyntaxKind> {
        Lexed::new(text).kinds().to_vec()
    }

    #[test]
    fn comments_run_to_the_end_of_the_line() {
        assert_eq!(
            kinds("LOAD 1 # Load value\n"),
            [IDENT, WHITESPACE, NUMBER, WHITESPACE, COMMENT, NEWLINE]
        );
        assert_eq!(kinds("#* doc"), [COMMENT]);
    }

    #[test]
    fn keywords_and_double_colons() {
        assert_eq!(kinds("use m::*"), [T![use], WHITESPACE, IDENT, T![::], T![*]]);
        assert_eq!(kinds("pub reg regs"), [T![pub], WHITESPACE, T![reg], WHITESPACE, IDENT]);
        assert_eq!(kinds("{a,b}"), [T!['{'], IDENT, T![,], IDENT, T!['}']]);
    }

    #[test]
    fn tokens_tile_the_text() {
        let text = "x: \"open\n\t=é[2]";
        let lexed = Lexed::new(text);
        let joined: String = (0..lexed.len()).map(|i| lexed.token_text(i)).collect();
        assert_eq!(joined, text);
        assert_eq!(lexed.kind(3), ERROR);
    }
}
