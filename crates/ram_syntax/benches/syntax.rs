//! Parsing and walking a large program. Both must stay linear in its size.

use std::fmt::Write;
use std::hint::black_box;

use codspeed_criterion_compat::{Criterion, criterion_group, criterion_main};
use ram_syntax::ast::Operand;

/// 24 000 lines: a documented label every eight lines, every operand form,
/// and trailing comments.
fn large_program() -> String {
    let mut text = String::new();
    for i in 0..3000 {
        writeln!(
            text,
            "#* Block {i}.\nblock{i}: LOAD ={i}\n    STORE 1 # keep it\n    ADD *1\n    SUB 2[3]\n    JGTZ block{i}\n    WRITE 0\n    READ 1"
        )
        .unwrap();
    }
    text
}

fn syntax(c: &mut Criterion) {
    let text = large_program();
    c.bench_function("parse 24 000 lines", |b| b.iter(|| ram_syntax::parse(black_box(&text))));

    let parse = ram_syntax::parse(&text);
    c.bench_function("walk 24 000 lines", |b| {
        b.iter(|| {
            black_box(&parse)
                .tree()
                .statements()
                .filter_map(|statement| statement.instruction()?.operand())
                .filter(|operand| matches!(operand, Operand::Indirect(_)))
                .count()
        });
    });
}

criterion_group!(benches, syntax);
criterion_main!(benches);
