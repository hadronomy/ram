//! Execution speed of the virtual machine, without parsing or compiling.

use std::hint::black_box;

use base_db::input::FileId;
use codspeed_criterion_compat::{BatchSize, Criterion, criterion_group, criterion_main};
use hir::ids::DefId;
use hir_def::item_tree::ItemTree;
use ram_core::InstructionSet;
use ram_syntax::{AstNode, SyntaxNode};
use ram_vm::{Machine, Program, Tape};

/// Counts register 1 down from 10 000 to zero: arithmetic and branches only.
const COUNTDOWN: &str = "
        LOAD =10000
        STORE 1
loop:   LOAD 1
        JZERO end
        SUB =1
        STORE 1
        JUMP loop
end:    HALT
";

const BUBBLE_SORT: &str = include_str!("../../../inputs/bubble_sort.ram");

fn compile(source: &str) -> Program {
    let (events, _) = ram_parser::parse(source);
    let (tree, cache) = ram_parser::build_tree(events);
    let root = ram_syntax::Program::cast(SyntaxNode::new_root_with_resolver(tree, cache)).unwrap();
    let item_tree = ItemTree::lower(&root, FileId(0));
    let body = hir::lower::lower_program(&root, DefId::default(), FileId(0), &item_tree).unwrap();
    Program::compile(&body, &InstructionSet::standard()).unwrap()
}

fn bench(c: &mut Criterion, name: &str, source: &str, input: &[i64]) {
    let program = compile(source);
    c.bench_function(name, |b| {
        b.iter_batched(
            || Tape::new(input.to_vec()),
            |mut tape| black_box(Machine::new(&program).run(&mut tape).unwrap()),
            BatchSize::SmallInput,
        );
    });
}

fn countdown(c: &mut Criterion) {
    bench(c, "countdown", COUNTDOWN, &[]);
}

/// Sorts 64 numbers given in reverse order, the worst case for bubble sort.
fn bubble_sort(c: &mut Criterion) {
    let mut input = vec![64];
    input.extend((1..=64).rev());
    bench(c, "bubble_sort", BUBBLE_SORT, &input);
}

criterion_group!(benches, countdown, bubble_sort);
criterion_main!(benches);
