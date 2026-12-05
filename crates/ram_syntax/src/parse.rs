//! From text to a tree: lexing, parsing, building and validation.

use std::fmt::{self, Write};
use std::sync::Arc;

use cstree::build::{GreenNodeBuilder, NodeCache};
use cstree::traversal::WalkEvent;
use ram_parser::{Event, Lexed};

use crate::ast::{self, AstNode};
use crate::deferred::Deferred;
use crate::{SyntaxKind, SyntaxNode, TextRange, TextSize};

/// Parses RAM assembly text.
pub fn parse(text: &str) -> Parse {
    parse_with(text, &mut || {})
}

/// Parses like [`parse`], and calls `checkpoint` every so often on the way.
/// A checkpoint that unwinds stops the parse, and that is how a caller
/// cancels it. The checkpoints are at most a few milliseconds apart on a
/// large file.
pub fn parse_with(text: &str, checkpoint: &mut dyn FnMut()) -> Parse {
    let lexed = Lexed::new(text);
    let events = ram_parser::parse(&lexed, checkpoint);
    let (root, mut errors) = build_tree(&lexed, events, checkpoint);
    // Wrapped as soon as it exists, so whatever drops the tree from here on,
    // a finished parse or an unwinding one, frees it on the drop thread.
    let root = Deferred::new(root);
    let file = ast::SourceFile::cast(&root).expect("the root is always SOURCE_FILE");
    validate(file, &mut errors, checkpoint);
    errors.sort_by_key(|error| error.range.start());
    Parse { root, errors: errors.into() }
}

/// A syntax tree and everything wrong with it.
///
/// Parsing never fails. Text the grammar cannot place goes into an `ERROR`
/// node, so the tree always holds the whole text, byte for byte. Cloning is
/// cheap: the tree and the errors are shared.
///
/// Dropping is cheap too, because the tree is freed on a background thread.
/// A large tree is slow to free: cstree keeps every node a traversal has
/// created, and 24 000 lines take about 15 ms. Salsa frees an old parse on
/// the thread that sets the new text, which in the server is the main loop.
#[derive(Debug, Clone)]
pub struct Parse {
    root: Deferred<SyntaxNode>,
    errors: Arc<[SyntaxError]>,
}

impl Parse {
    pub fn tree(&self) -> ast::SourceFile<'_> {
        ast::SourceFile::cast(&self.root).expect("the root is always SOURCE_FILE")
    }

    pub fn syntax(&self) -> &SyntaxNode {
        &self.root
    }

    /// The errors in source order.
    pub fn errors(&self) -> &[SyntaxError] {
        &self.errors
    }

    /// One line per node and token, indented by depth, then one line per
    /// error. Tests compare trees in this format.
    pub fn debug_tree(&self) -> String {
        let mut out = String::new();
        let mut depth = 0;
        for event in self.root.preorder_with_tokens() {
            match event {
                WalkEvent::Enter(element) => {
                    let indent = "  ".repeat(depth);
                    let (kind, range) = (element.kind(), element.text_range());
                    match element.as_token() {
                        Some(token) => {
                            writeln!(out, "{indent}{kind:?}@{range:?} {:?}", token.text())
                        }
                        None => writeln!(out, "{indent}{kind:?}@{range:?}"),
                    }
                    .expect("writing to a String cannot fail");
                    depth += usize::from(element.as_node().is_some());
                }
                WalkEvent::Leave(element) => depth -= usize::from(element.as_node().is_some()),
            }
        }
        for error in self.errors.iter() {
            writeln!(out, "error {:?}: {}", error.range, error.message)
                .expect("writing to a String cannot fail");
        }
        out
    }
}

/// Something wrong with the text, found by the parser or by validation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SyntaxError {
    pub message: Box<str>,
    pub range: TextRange,
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SyntaxError {}

/// Replays parser events into a tree, putting back the trivia the parser
/// skipped.
///
/// Trivia goes into the node that is open when it appears, before the next
/// node starts. So the whitespace and comment at the end of a line belong to
/// that line's item, and a line holding only a comment sits in the root.
fn build_tree(
    lexed: &Lexed<'_>,
    mut events: Vec<Event>,
    checkpoint: &mut dyn FnMut(),
) -> (SyntaxNode, Vec<SyntaxError>) {
    let mut builder =
        Builder { lexed, next: 0, depth: 0, tree: GreenNodeBuilder::new(), errors: Vec::new() };
    let mut kinds = Vec::new();
    for i in 0..events.len() {
        if i.is_multiple_of(4096) {
            checkpoint();
        }
        match std::mem::replace(&mut events[i], Event::Tombstone) {
            Event::Start { kind, forward_parent } => {
                kinds.push(kind);
                let (mut at, mut parent) = (i, forward_parent);
                while let Some(distance) = parent {
                    at += distance.get() as usize;
                    let Event::Start { kind, forward_parent } =
                        std::mem::replace(&mut events[at], Event::Tombstone)
                    else {
                        unreachable!("a forward parent is a Start event")
                    };
                    kinds.push(kind);
                    parent = forward_parent;
                }
                for kind in kinds.drain(..).rev() {
                    builder.start(kind);
                }
            }
            Event::Token => {
                builder.trivia();
                builder.token();
            }
            Event::Finish => builder.finish(),
            Event::Error { message } => builder.error(message),
            Event::Tombstone => {}
        }
    }
    assert_eq!(builder.next, lexed.len(), "the parser left tokens out of the tree");

    let (green, cache) = builder.tree.finish();
    let interner = cache
        .and_then(NodeCache::into_interner)
        .expect("a builder made with `new` owns its cache and interner");
    (SyntaxNode::new_root_with_resolver(green, interner), builder.errors)
}

struct Builder<'a, 't> {
    lexed: &'a Lexed<'t>,
    /// The next token to add.
    next: usize,
    depth: usize,
    tree: GreenNodeBuilder<'static, 'static, SyntaxKind>,
    errors: Vec<SyntaxError>,
}

impl Builder<'_, '_> {
    fn start(&mut self, kind: SyntaxKind) {
        // Trivia before the root's first child still belongs to the root.
        if self.depth > 0 {
            self.trivia();
        }
        self.tree.start_node(kind);
        self.depth += 1;
    }

    fn finish(&mut self) {
        self.depth -= 1;
        if self.depth == 0 {
            self.trivia();
        }
        self.tree.finish_node();
    }

    fn trivia(&mut self) {
        while self.next < self.lexed.len() && self.lexed.kind(self.next).is_trivia() {
            self.token();
        }
    }

    fn token(&mut self) {
        self.tree.token(self.lexed.kind(self.next), self.lexed.token_text(self.next));
        self.next += 1;
    }

    /// Records an error at the token the parser was looking at: the next one
    /// that is not trivia.
    fn error(&mut self, message: &'static str) {
        let at = (self.next..self.lexed.len()).find(|&i| !self.lexed.kind(i).is_trivia());
        let range = match at {
            Some(i) => range(self.lexed.range(i)),
            None => TextRange::empty(offset(self.lexed.text().len())),
        };
        self.errors.push(SyntaxError { message: message.into(), range });
    }
}

/// Checks that need the finished tree.
///
/// Walking the tree creates its nodes, so this is slower per step than the
/// rest of the parse, and checks more often.
fn validate(
    file: ast::SourceFile<'_>,
    errors: &mut Vec<SyntaxError>,
    checkpoint: &mut dyn FnMut(),
) {
    for (i, literal) in file.descendants::<ast::Literal>().enumerate() {
        if i.is_multiple_of(256) {
            checkpoint();
        }
        if literal.value().is_none() {
            errors.push(SyntaxError {
                message: "this number does not fit in 64 bits".into(),
                range: literal.syntax().text_range(),
            });
        }
    }
}

fn range(range: std::ops::Range<usize>) -> TextRange {
    TextRange::new(offset(range.start), offset(range.end))
}

/// Cannot fail: the lexer rejects text of 4 GiB or more.
fn offset(offset: usize) -> TextSize {
    TextSize::try_from(offset).expect("offsets fit in a u32")
}
