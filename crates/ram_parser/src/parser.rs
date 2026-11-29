//! The grammar's view of the input, and the markers that delimit nodes.

use std::cell::Cell;
use std::num::NonZeroU32;

use drop_bomb::DropBomb;

use crate::SyntaxKind::{self, EOF};
use crate::event::Event;
use crate::lexed::Lexed;

/// How many times in a row the grammar may look at the input without consuming
/// a token. Reaching it means a grammar loop makes no progress.
const STEP_LIMIT: u32 = 10_000;

pub(crate) struct Parser {
    /// The kinds of the tokens the grammar sees: every token but trivia.
    kinds: Vec<SyntaxKind>,
    pos: usize,
    events: Vec<Event>,
    steps: Cell<u32>,
}

impl Parser {
    pub(crate) fn new(lexed: &Lexed<'_>) -> Self {
        let kinds = lexed.kinds().iter().copied().filter(|kind| !kind.is_trivia()).collect();
        Self { kinds, pos: 0, events: Vec::new(), steps: Cell::new(0) }
    }

    pub(crate) fn finish(self) -> Vec<Event> {
        self.events
    }

    /// The kind of the token `n` places ahead, or `EOF` past the end.
    pub(crate) fn nth(&self, n: usize) -> SyntaxKind {
        let steps = self.steps.get();
        assert!(steps < STEP_LIMIT, "the parser is stuck at token {}", self.pos);
        self.steps.set(steps + 1);
        self.kinds.get(self.pos + n).copied().unwrap_or(EOF)
    }

    pub(crate) fn current(&self) -> SyntaxKind {
        self.nth(0)
    }

    pub(crate) fn at(&self, kind: SyntaxKind) -> bool {
        self.current() == kind
    }

    pub(crate) fn nth_at(&self, n: usize, kind: SyntaxKind) -> bool {
        self.nth(n) == kind
    }

    pub(crate) fn at_ts(&self, kinds: TokenSet) -> bool {
        kinds.contains(self.current())
    }

    /// Consumes the current token if it is `kind`.
    pub(crate) fn eat(&mut self, kind: SyntaxKind) -> bool {
        if !self.at(kind) {
            return false;
        }
        self.do_bump();
        true
    }

    /// Consumes the current token, which the caller knows is `kind`.
    pub(crate) fn bump(&mut self, kind: SyntaxKind) {
        assert!(self.eat(kind), "expected {kind:?}, found {:?}", self.current());
    }

    /// Consumes the current token, whatever it is.
    pub(crate) fn bump_any(&mut self) {
        if !self.at(EOF) {
            self.do_bump();
        }
    }

    /// Consumes the current token if it is `kind`, and reports `message`
    /// otherwise.
    pub(crate) fn expect(&mut self, kind: SyntaxKind, message: &'static str) {
        if !self.eat(kind) {
            self.error(message);
        }
    }

    /// Reports an error at the current token, unless one is already there.
    /// The first error at a token names the real problem; later ones only
    /// repeat it in other words.
    pub(crate) fn error(&mut self, message: &'static str) {
        let reported_here = self
            .events
            .iter()
            .rev()
            .take_while(|event| **event != Event::Token)
            .any(|event| matches!(event, Event::Error { .. }));
        if !reported_here {
            self.events.push(Event::Error { message });
        }
    }

    /// Starts a node. Every token consumed until the marker is completed
    /// belongs to it.
    pub(crate) fn start(&mut self) -> Marker {
        let pos = u32::try_from(self.events.len()).expect("fewer than 2^32 events");
        self.events.push(Event::Tombstone);
        Marker { pos, bomb: DropBomb::new("a marker must be completed or abandoned") }
    }

    fn do_bump(&mut self) {
        self.events.push(Event::Token);
        self.pos += 1;
        self.steps.set(0);
    }
}

/// A set of token kinds, for lookahead and recovery.
#[derive(Clone, Copy)]
pub(crate) struct TokenSet(u64);

impl TokenSet {
    pub(crate) const fn new(kinds: &[SyntaxKind]) -> Self {
        let mut bits = 0;
        let mut i = 0;
        while i < kinds.len() {
            bits |= Self::bit(kinds[i]);
            i += 1;
        }
        Self(bits)
    }

    pub(crate) const fn contains(self, kind: SyntaxKind) -> bool {
        self.0 & Self::bit(kind) != 0
    }

    const fn bit(kind: SyntaxKind) -> u64 {
        let index = kind as u16;
        assert!(index < 64, "token sets hold the first 64 kinds, which include every token");
        1 << index
    }
}

/// A node being parsed. It must be completed or abandoned.
pub(crate) struct Marker {
    pos: u32,
    bomb: DropBomb,
}

impl Marker {
    /// Finishes the node as a `kind` node.
    pub(crate) fn complete(mut self, p: &mut Parser, kind: SyntaxKind) -> CompletedMarker {
        self.bomb.defuse();
        let start = &mut p.events[self.pos as usize];
        debug_assert_eq!(*start, Event::Tombstone, "a marker is completed once");
        *start = Event::Start { kind, forward_parent: None };
        p.events.push(Event::Finish);
        CompletedMarker { pos: self.pos }
    }
}

pub(crate) struct CompletedMarker {
    pos: u32,
}

impl CompletedMarker {
    /// Starts a node that will hold this one, as `2[3]` holds `2`.
    pub(crate) fn precede(self, p: &mut Parser) -> Marker {
        let parent = p.start();
        let Event::Start { forward_parent, .. } = &mut p.events[self.pos as usize] else {
            unreachable!("a completed marker points at its start")
        };
        *forward_parent = NonZeroU32::new(parent.pos - self.pos);
        parent
    }
}
