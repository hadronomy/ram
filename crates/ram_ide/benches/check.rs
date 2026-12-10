//! What a check costs, from text to a compiled program and its diagnostics,
//! for one file and for a package of many modules, and how long an edit
//! waits for a check that is running.

use std::fmt::Write;
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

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
    let mut db = RootDatabase::default();
    let file = db.add_lone_file("bench.ram".into(), text.to_owned());
    (db, file)
}

fn program_of(db: &RootDatabase, file: File) -> bool {
    file.package(db).is_some_and(|package| package.program(db).is_ok())
}

fn check(c: &mut Criterion) {
    let large = program(3000);
    c.bench_function("compile 24 000 lines", |b| {
        b.iter_batched(|| fresh(&large), |(db, file)| program_of(&db, file), BatchSize::LargeInput);
    });

    // Every iteration moves all the code down a line or back up, so the body
    // stays equal and the program is never compiled again.
    let moved = format!("\n{large}");
    let (mut db, file) = fresh(&large);
    let _ = program_of(&db, file);
    let mut down = false;
    c.bench_function("compile 24 000 lines again after moving them", |b| {
        b.iter(|| {
            down = !down;
            file.set_text(&mut db).to(if down { moved.clone() } else { large.clone() });
            black_box(program_of(&db, file))
        });
    });

    // A full check: parse, lower, every analysis, and the ranges of what they
    // find. Its time must grow with the file and no faster.
    let mut group = c.benchmark_group("diagnostics");
    for (blocks, lines) in [(250, "2 000"), (1000, "8 000"), (3000, "24 000")] {
        let text = program(blocks);
        group.bench_function(format!("check {lines} lines"), |b| {
            b.iter_batched(
                || fresh(&text),
                |(db, file)| file.diagnostics(&db).len(),
                BatchSize::LargeInput,
            );
        });
    }

    // After a move, the analyses are reused and only the ranges are looked
    // up again.
    let (mut db, file) = fresh(&large);
    let _ = file.diagnostics(&db);
    let mut down = false;
    group.bench_function("check 24 000 lines again after moving them", |b| {
        b.iter(|| {
            down = !down;
            file.set_text(&mut db).to(if down { moved.clone() } else { large.clone() });
            black_box(file.diagnostics(&db).len())
        });
    });
    group.finish();
}

/// How long an edit waits for a check that is running. The edit cancels the
/// check, so it waits until the check reaches its next checkpoint and drops
/// its snapshot, and then for the write itself.
///
/// Only the write is timed, so this uses `iter_custom`, which CodSpeed's
/// simulation skips: it counts instructions, and waiting costs none. Run it
/// with `mbx bench -p ram_ide -- edit`.
fn edit_during_check(c: &mut Criterion) {
    let large = program(3000);
    // A new constant changes the body, so every check is a full one.
    let changed = large.replacen("LOAD =0", "LOAD =1", 1);
    let (mut db, file) = fresh(&large);
    let _ = file.diagnostics(&db);
    let mut changed_now = false;
    // A fixed sequence of moments, spread over the 25 ms a full check of
    // 24 000 lines takes in a release build.
    let mut seed = 7_u64;
    let mut moment = move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        Duration::from_micros((seed >> 33) % 25_000)
    };

    // Criterion plans with the time returned, not the time spent: each
    // iteration also sleeps about 12 ms, so the times are kept short.
    let mut group = c.benchmark_group("edit");
    group.sample_size(30).warm_up_time(Duration::from_millis(200));
    group.measurement_time(Duration::from_secs(2));
    group.bench_function("edit 24 000 lines while they are checked", |b| {
        b.iter_custom(|iters| {
            let mut waited = Duration::ZERO;
            for _ in 0..iters {
                let snapshot = db.analysis();
                let (started, start) = mpsc::channel();
                let check = thread::spawn(move || {
                    started.send(()).unwrap();
                    snapshot.diagnostics(file).is_ok()
                });
                start.recv().unwrap();
                thread::sleep(moment());

                changed_now = !changed_now;
                let text = if changed_now { changed.clone() } else { large.clone() };
                let edit = Instant::now();
                file.set_text(&mut db).to(text);
                waited += edit.elapsed();
                check.join().unwrap();
            }
            waited
        });
    });
    group.finish();
}

/// The modules of the package benchmark.
const MODULES: usize = 50;

/// Module `k` of a chain of [`MODULES`]: 60 blocks of eight lines, like
/// [`program`], that use a register and a constant it exports and a register
/// the next module exports, then a jump on to the next module.
fn module(k: usize) -> String {
    let next = k + 1;
    let mut text = String::new();
    if next < MODULES {
        writeln!(text, "use m{next}::{{run{next}, r{next}}}").unwrap();
    }
    writeln!(text, "pub reg r{k}\npub const C{k} = {k}\n\npub run{k}:").unwrap();
    for i in 0..60 {
        let write = if next < MODULES { format!("r{next}") } else { "0".to_owned() };
        writeln!(
            text,
            "#* Block {i}.\nblock{i}: LOAD =C{k}\n    STORE r{k} # keep it\n    ADD *1\n    SUB 2[3]\n    JGTZ block{i}\n    WRITE {write}\n    READ 1"
        )
        .unwrap();
    }
    let last = if next < MODULES { format!("    JUMP run{next}") } else { "    HALT".to_owned() };
    writeln!(text, "{last}").unwrap();
    text
}

/// A database with the package: `main` jumps to the first module of the
/// chain.
fn fresh_package(modules: &[String]) -> (RootDatabase, Package) {
    let mut db = RootDatabase::default();
    let root = PathBuf::from("/bench");
    let manifest = File::new(&db, root.join("ram.toml"), "[package]\nname = \"bench\"\n".into());
    let main = File::new(&db, root.join("src/main.ram"), "use m0::run0\n    JUMP run0\n".into());
    let files = std::iter::once(main)
        .chain(
            modules
                .iter()
                .enumerate()
                .map(|(k, text)| File::new(&db, root.join(format!("src/m{k}.ram")), text.clone())),
        )
        .collect();
    let package = Package::with_files(&db, root, Some(manifest), files);
    db.add_package(package);
    (db, package)
}

/// Every diagnostic of every module, as the editor asks for them.
fn check_all(db: &RootDatabase, package: Package) -> usize {
    package.files(db).iter().map(|file| file.diagnostics(db).len()).sum()
}

fn package(c: &mut Criterion) {
    let modules: Vec<String> = (0..MODULES).map(module).collect();
    let mut group = c.benchmark_group("package");
    group.bench_function("link 50 modules of 24 000 lines", |b| {
        b.iter_batched(
            || fresh_package(&modules),
            |(db, package)| package.program(&db).is_ok(),
            BatchSize::LargeInput,
        );
    });
    group.bench_function("check 50 modules of 24 000 lines", |b| {
        b.iter_batched(
            || fresh_package(&modules),
            |(db, package)| check_all(&db, package),
            BatchSize::LargeInput,
        );
    });

    // A new constant inside one module's code leaves every item tree equal,
    // so imports are not resolved again and the other 49 modules are not
    // lowered again. Linking and the analyses of the linked body run again.
    let edited = MODULES / 2;
    let changed = modules[edited].replacen("LOAD =C25", "LOAD =7", 1);
    let (mut db, package) = fresh_package(&modules);
    let file = package.files(&db)[edited + 1];
    assert!(package.program(&db).is_ok(), "the package does not link");
    let _ = check_all(&db, package);
    let mut changed_now = false;
    group.bench_function("check 50 modules again after editing one body", |b| {
        b.iter(|| {
            changed_now = !changed_now;
            let text = if changed_now { changed.clone() } else { modules[edited].clone() };
            file.set_text(&mut db).to(text);
            black_box(check_all(&db, package))
        });
    });
    group.finish();
}

criterion_group!(benches, check, package, edit_during_check);
criterion_main!(benches);
