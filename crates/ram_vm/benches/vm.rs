//! Execution speed of the virtual machine, without parsing or compiling.

use std::hint::black_box;

use codspeed_criterion_compat::{BatchSize, Criterion, criterion_group, criterion_main};
use hir::PackageExt as _;
use ram_core::InstructionSet;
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
    let mut db = test_fixture::TestDb::default();
    let package = test_fixture::package(&mut db, &format!("//- a.ram\n{source}"));
    Program::compile(package.linked_body(&db), &InstructionSet::standard()).unwrap()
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
