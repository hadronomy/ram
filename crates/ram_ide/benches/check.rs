//! What a check costs, from text to a compiled program and its diagnostics.

use std::fmt::Write;
use std::hint::black_box;

use codspeed_criterion_compat::{BatchSize, Criterion, criterion_group, criterion_main};
use ram_ide::RootDatabase;
use ram_ide::prelude::*;

/// Eight lines per block: a documented label, every operand form, and
/// trailing comments.
fn program(blocks: usize) -> String {
    let mut text = String::new();
    for i in 0..blocks {
        writeln!(
            text,
            "#* Block {i}.\nblock{i}: LOAD ={i}\n    STORE 1 # keep it\n    ADD *1\n    SUB 2[3]\n    JGTZ block{i}\n    WRITE 0\n    READ 1"
        )
        .unwrap();
    }
    text
}

fn fresh(text: &str) -> (RootDatabase, File) {
    let db = RootDatabase::default();
    let file = File::new(&db, "bench.ram".into(), text.to_owned());
    (db, file)
}

fn check(c: &mut Criterion) {
    let large = program(3000);
    c.bench_function("compile 24 000 lines", |b| {
        b.iter_batched(
            || fresh(&large),
            |(db, file)| file.program(&db).is_ok(),
            BatchSize::LargeInput,
        );
    });

    // Every iteration moves all the code down a line or back up, so the body
    // stays equal and the program is never compiled again.
    let moved = format!("\n{large}");
    let (mut db, file) = fresh(&large);
    let _ = file.program(&db);
    let mut down = false;
    c.bench_function("compile 24 000 lines again after moving them", |b| {
        b.iter(|| {
            down = !down;
            file.set_text(&mut db).to(if down { moved.clone() } else { large.clone() });
            black_box(file.program(&db).is_ok())
        });
    });

    // The analysis passes still grow faster than the file, so this one stays
    // small until they become queries of their own.
    let small = program(250);
    let mut group = c.benchmark_group("diagnostics");
    group.sample_size(10);
    group.bench_function("check 2 000 lines", |b| {
        b.iter_batched(
            || fresh(&small),
            |(db, file)| file.diagnostics(&db).len(),
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

criterion_group!(benches, check);
criterion_main!(benches);
