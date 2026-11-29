//! Replays parser events into a syntax tree.

use cstree::build::GreenNodeBuilder;
use ram_syntax::{ResolvedNode, SyntaxKind, SyntaxNode};

use crate::event::Event;
use crate::lexer::Lexed;

/// Builds the tree that `events` describe, taking token text from `lexed`.
///
/// # Panics
///
/// If the events are unbalanced or leave tokens out. The grammar guarantees
/// neither happens, and the lossless property test checks it.
pub(crate) fn build_tree(lexed: &Lexed<'_>, events: &[Event]) -> ResolvedNode {
    let mut builder: GreenNodeBuilder<'_, '_, SyntaxKind> = GreenNodeBuilder::new();
    let mut token = 0;
    for event in events {
        match *event {
            Event::Start { kind } => builder.start_node(kind),
            Event::Token => {
                builder.token(lexed.kind(token), lexed.text(token));
                token += 1;
            }
            Event::Finish => builder.finish_node(),
            Event::Tombstone => {}
        }
    }
    assert_eq!(token, lexed.len(), "the grammar left tokens out of the tree");

    let (green, cache) = builder.finish();
    let interner = cache
        .and_then(cstree::build::NodeCache::into_interner)
        .expect("a builder made with `new` owns its cache and interner");
    SyntaxNode::new_root_with_resolver(green, interner)
}
