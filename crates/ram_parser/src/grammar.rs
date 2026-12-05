//! The grammar: one function per rule of `ram.ungram`.
//!
//! The parser never sees trivia, so the grammar is about lines and tokens
//! only. Each function documents the rule it parses; the tree it builds must
//! match that rule, because the typed nodes are generated from it.

use crate::SyntaxKind::{
    DIRECT, EOF, ERROR, IDENT, IMMEDIATE, INDEX, INDEXED, INDIRECT, INSTRUCTION, LABEL_DEF,
    LITERAL, MOD_DECL, NAME, NAME_REF, NEWLINE, NUMBER, SOURCE_FILE, STATEMENT, USE_DECL, USE_PATH,
};
use crate::T;
use crate::parser::{CompletedMarker, Parser, TokenSet};

const OPERAND_FIRST: TokenSet = TokenSet::new(&[T![=], T![*], T!['['], NUMBER, IDENT]);

/// `SourceFile = Item*`
pub(crate) fn source_file(p: &mut Parser, checkpoint: &mut dyn FnMut()) {
    let m = p.start();
    let mut items = 0_usize;
    while !p.at(EOF) {
        if items.is_multiple_of(1024) {
            checkpoint();
        }
        item(p);
        items += 1;
    }
    m.complete(p, SOURCE_FILE);
}

/// `Item = Statement | ModDecl | UseDecl`, or a blank line.
fn item(p: &mut Parser) {
    match p.current() {
        NEWLINE => p.bump(NEWLINE),
        T![mod] => mod_decl(p),
        T![use] => use_decl(p),
        IDENT => statement(p),
        _ => {
            let m = p.start();
            p.error("expected an instruction, a label or a declaration");
            skip_line(p);
            m.complete(p, ERROR);
        }
    }
}

/// `Statement = LabelDef? Instruction?`
fn statement(p: &mut Parser) {
    let m = p.start();
    if p.nth_at(1, T![:]) {
        label_def(p);
    }
    if p.at(IDENT) {
        instruction(p);
    }
    end_of_line(p);
    m.complete(p, STATEMENT);
}

/// `LabelDef = Name ':'`
fn label_def(p: &mut Parser) {
    let m = p.start();
    name(p);
    p.bump(T![:]);
    m.complete(p, LABEL_DEF);
}

/// `Instruction = mnemonic:'ident' Operand?`
fn instruction(p: &mut Parser) {
    let m = p.start();
    p.bump(IDENT);
    if p.at_ts(OPERAND_FIRST) {
        operand(p);
    }
    m.complete(p, INSTRUCTION);
}

/// `Operand = Immediate | Direct | Indirect`
fn operand(p: &mut Parser) {
    let m = p.start();
    let kind = if p.eat(T![=]) {
        IMMEDIATE
    } else if p.eat(T![*]) {
        INDIRECT
    } else {
        DIRECT
    };
    value(p);
    m.complete(p, kind);
}

/// `Value = Literal | NameRef | Indexed`
fn value(p: &mut Parser) {
    match atom(p) {
        Some(base) if p.at(T!['[']) => {
            let m = base.precede(p);
            index(p);
            m.complete(p, INDEXED);
        }
        Some(_) => {}
        None if p.at(T!['[']) => {
            let m = p.start();
            p.error("expected an address before `[`");
            index(p);
            m.complete(p, INDEXED);
        }
        None => p.error("expected a number or a label"),
    }
}

/// `Index = '[' Atom ']'`
fn index(p: &mut Parser) {
    let m = p.start();
    p.bump(T!['[']);
    if atom(p).is_none() {
        p.error("expected a number or a label inside `[]`");
    }
    p.expect(T![']'], "expected `]`");
    m.complete(p, INDEX);
}

/// `Atom = Literal | NameRef`
fn atom(p: &mut Parser) -> Option<CompletedMarker> {
    let kind = match p.current() {
        NUMBER => LITERAL,
        IDENT => NAME_REF,
        _ => return None,
    };
    let m = p.start();
    p.bump_any();
    Some(m.complete(p, kind))
}

/// `ModDecl = 'mod' Name`
fn mod_decl(p: &mut Parser) {
    let m = p.start();
    p.bump(T![mod]);
    if p.at(IDENT) {
        name(p);
    } else {
        p.error("expected a module name");
    }
    end_of_line(p);
    m.complete(p, MOD_DECL);
}

/// `UseDecl = 'use' UsePath`
fn use_decl(p: &mut Parser) {
    let m = p.start();
    p.bump(T![use]);
    if p.at(IDENT) {
        use_path(p);
    } else {
        p.error("expected a module name");
    }
    end_of_line(p);
    m.complete(p, USE_DECL);
}

/// `UsePath = NameRef ('::' NameRef)* ('::' '*')?`
fn use_path(p: &mut Parser) {
    let m = p.start();
    name_ref(p);
    while p.eat(T![::]) {
        if p.at(IDENT) {
            name_ref(p);
        } else {
            if !p.eat(T![*]) {
                p.error("expected a name or `*` after `::`");
            }
            break;
        }
    }
    m.complete(p, USE_PATH);
}

/// `Name = 'ident'`
fn name(p: &mut Parser) {
    let m = p.start();
    p.bump(IDENT);
    m.complete(p, NAME);
}

/// `NameRef = 'ident'`
fn name_ref(p: &mut Parser) {
    let m = p.start();
    p.bump(IDENT);
    m.complete(p, NAME_REF);
}

/// Consumes the newline that ends an item. Anything left on the line goes
/// into an `ERROR` node, so one bad line never spills into the next.
fn end_of_line(p: &mut Parser) {
    if !p.at(NEWLINE) && !p.at(EOF) {
        let m = p.start();
        p.error("expected the end of the line");
        skip_line(p);
        m.complete(p, ERROR);
    }
    p.eat(NEWLINE);
}

fn skip_line(p: &mut Parser) {
    while !p.at(NEWLINE) && !p.at(EOF) {
        p.bump_any();
    }
}
