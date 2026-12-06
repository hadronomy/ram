//! Parsing any text at all gives back a tree that holds exactly that text.
//! `recorded_trees.rs` checks the trees of known programs.

use proptest::prelude::*;

/// The pieces the grammar reacts to. Text built from them reaches the
/// parser's recovery paths far more often than uniformly random text does.
const PIECES: &[&str] = &[
    "LOAD",
    "x",
    "loop",
    "use",
    "pub",
    "reg",
    "const",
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
    "}",
    ",",
    "é",
];

fn ram_like_text() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(PIECES), 0..64).prop_map(|pieces| pieces.concat())
}

proptest! {
    #[test]
    fn parsing_any_text_keeps_every_byte(text in "(\\PC|\n|\t|\r){0,300}") {
        prop_assert_eq!(ram_syntax::parse(&text).syntax().to_string(), text);
    }

    #[test]
    fn parsing_ram_like_text_keeps_every_byte(text in ram_like_text()) {
        prop_assert_eq!(ram_syntax::parse(&text).syntax().to_string(), text);
    }
}
