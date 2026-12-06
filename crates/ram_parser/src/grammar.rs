//! The grammar: one function per rule of `ram.ungram`.
//!
//! The parser never sees trivia, so the grammar is about lines and tokens
//! only. Each function documents the rule it parses; the tree it builds must
//! match that rule, because the typed nodes are generated from it.

use crate::SyntaxKind::{
    CONST_DECL, DIRECT, EOF, ERROR, IDENT, IMMEDIATE, INDEX, INDEXED, INDIRECT, INSTRUCTION,
    LABEL_DEF, LITERAL, NAME, NAME_REF, NEWLINE, NUMBER, PATH, REG_DECL, REG_SPEC, SOURCE_FILE,
    STATEMENT, USE_DECL, USE_TREE, USE_TREE_LIST, VISIBILITY,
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

/// `Item = Statement | UseDecl | RegDecl | ConstDecl`, or a blank line.
fn item(p: &mut Parser) {
    // `pub` can start any item, so the token after it decides.
    let start = if p.at(T![pub]) { p.nth(1) } else { p.current() };
    match start {
        NEWLINE if !p.at(T![pub]) => p.bump(NEWLINE),
        T![use] => use_decl(p),
        T![reg] => reg_decl(p),
        T![const] => const_decl(p),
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
    if p.at(T![pub]) || p.nth_at(1, T![:]) {
        label_def(p);
    }
    if p.at(IDENT) {
        instruction(p);
    }
    end_of_line(p);
    m.complete(p, STATEMENT);
}

/// `LabelDef = Visibility? Name ':'`
fn label_def(p: &mut Parser) {
    let m = p.start();
    visibility(p);
    name(p);
    p.expect(T![:], "expected `:` after the label");
    m.complete(p, LABEL_DEF);
}

/// `Visibility = 'pub'`
fn visibility(p: &mut Parser) {
    if p.at(T![pub]) {
        let m = p.start();
        p.bump(T![pub]);
        m.complete(p, VISIBILITY);
    }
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

/// `UseDecl = Visibility? 'use' UseTree`
fn use_decl(p: &mut Parser) {
    let m = p.start();
    visibility(p);
    p.bump(T![use]);
    if p.at(IDENT) {
        use_tree(p);
    } else {
        p.error("expected a module path");
    }
    end_of_line(p);
    m.complete(p, USE_DECL);
}

/// `UseTree = Path ('::' ('*' | UseTreeList))?`
fn use_tree(p: &mut Parser) {
    let m = p.start();
    path(p);
    if p.eat(T![::]) {
        if p.at(T!['{']) {
            use_tree_list(p);
        } else if !p.eat(T![*]) {
            p.error("expected a name, `*` or `{` after `::`");
        }
    }
    m.complete(p, USE_TREE);
}

/// `UseTreeList = '{' (UseTree (',' UseTree)*)? '}'`
fn use_tree_list(p: &mut Parser) {
    let m = p.start();
    p.bump(T!['{']);
    while p.at(IDENT) {
        use_tree(p);
        if !p.eat(T![,]) {
            break;
        }
    }
    p.expect(T!['}'], "expected `,` or `}`");
    m.complete(p, USE_TREE_LIST);
}

/// `Path = NameRef ('::' NameRef)*`. A `::` that is not followed by a name
/// belongs to the use tree around the path.
fn path(p: &mut Parser) {
    let m = p.start();
    name_ref(p);
    while p.at(T![::]) && p.nth_at(1, IDENT) {
        p.bump(T![::]);
        name_ref(p);
    }
    m.complete(p, PATH);
}

/// `RegDecl = Visibility? 'reg' RegSpec (',' RegSpec)*`
fn reg_decl(p: &mut Parser) {
    let m = p.start();
    visibility(p);
    p.bump(T![reg]);
    loop {
        if !p.at(IDENT) {
            p.error("expected a register name");
            break;
        }
        reg_spec(p);
        if !p.eat(T![,]) {
            break;
        }
    }
    end_of_line(p);
    m.complete(p, REG_DECL);
}

/// `RegSpec = Name ('=' Literal)?`
fn reg_spec(p: &mut Parser) {
    let m = p.start();
    name(p);
    if p.eat(T![=]) {
        literal(p, "expected a register number after `=`");
    }
    m.complete(p, REG_SPEC);
}

/// `ConstDecl = Visibility? 'const' Name '=' Literal`
fn const_decl(p: &mut Parser) {
    let m = p.start();
    visibility(p);
    p.bump(T![const]);
    if p.at(IDENT) {
        name(p);
        if p.eat(T![=]) {
            literal(p, "expected a number after `=`");
        } else {
            p.error("expected `=` after the constant's name");
        }
    } else {
        p.error("expected a constant name");
    }
    end_of_line(p);
    m.complete(p, CONST_DECL);
}

/// `Literal = 'number'`, or an error with `message`.
fn literal(p: &mut Parser, message: &'static str) {
    if p.at(NUMBER) {
        let m = p.start();
        p.bump(NUMBER);
        m.complete(p, LITERAL);
    } else {
        p.error(message);
    }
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
