//! Which queries run again after each kind of edit.
//!
//! Early cut-off breaks without failing any other test, for example when a
//! position finds its way back into the body. These tests catch that.

#![expect(
    clippy::needless_raw_string_hashes,
    reason = "expect-test writes every snapshot as a raw string with hashes"
)]

use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use expect_test::{Expect, expect};
use ram_core::InstructionSet;
use salsa::Cancelled;

use crate::RootDatabase;
use crate::prelude::*;

/// A database that records every query it executes.
fn logged_db() -> (RootDatabase, Arc<Mutex<Vec<String>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::clone(&log);
    let storage = salsa::Storage::new(Some(Box::new(move |event: salsa::Event| {
        if let salsa::EventKind::WillExecute { database_key } = event.kind {
            events.lock().unwrap().push(format!("{database_key:?}"));
        }
    })));
    let db = RootDatabase::with_storage(storage, InstructionSet::standard());
    (db, log)
}

/// Checks `before`, sets the text to `after`, checks again, and compares the
/// queries the second check executed with `expect`.
#[track_caller]
#[expect(clippy::needless_pass_by_value, reason = "each call site builds its own `expect!`")]
fn check_edit(before: &str, after: &str, expect: Expect) {
    let (mut db, log) = logged_db();
    let file = db.add_lone_file("edit.ram".into(), before.into());
    let package = file.package(&db).unwrap();
    let check = |db: &RootDatabase| {
        let _ = package.program(db);
        let _ = file.diagnostics(db);
    };
    check(&db);

    log.lock().unwrap().clear();
    file.set_text(&mut db).to(after.into());
    check(&db);
    expect.assert_eq(&(log.lock().unwrap().join("\n") + "\n"));
}

const PROGRAM: &str = "loop: LOAD 1\n      JZERO end\n      JUMP loop\nend:  HALT\n";

#[test]
fn moving_code_stops_at_the_body() {
    check_edit(
        PROGRAM,
        "\n# moved down\nloop:    LOAD 1\n  JZERO end   # still here\n  JUMP loop\nend: HALT\n",
        expect![[r#"
            File::parse_(Id(80))
            item_tree_with_source_map(Id(80))
            File::item_tree_(Id(80))
            module_body_with_source_map(Id(200))
            module_body(Id(180))
            File::diagnostics_(Id(80))
            module_source_map(Id(280))
        "#]],
    );
}

#[test]
fn changing_an_operand_compiles_again() {
    check_edit(
        PROGRAM,
        "loop: LOAD 2\n      JZERO end\n      JUMP loop\nend:  HALT\n",
        expect![[r#"
            File::parse_(Id(80))
            item_tree_with_source_map(Id(80))
            module_body_with_source_map(Id(200))
            module_body(Id(180))
            link(Id(100))
            Package::linked_body_(Id(100))
            Package::program_(Id(100))
            File::diagnostics_(Id(80))
            module_source_map(Id(280))
            Package::link_map_(Id(100))
            Package::lints_(Id(100))
            Package::ops_(Id(100))
            Package::cfg_(Id(100))
            Package::flow_(Id(100))
        "#]],
    );
}

/// A setter always marks its field changed, so the parse and the lowering run.
/// Both halves of the lowering are equal, so the body and the source map stop
/// there. The diagnostics read the parse errors, and a parse is never compared,
/// so they run as well.
#[test]
fn setting_the_same_text_stops_at_the_lowering() {
    check_edit(
        PROGRAM,
        PROGRAM,
        expect![[r#"
            File::parse_(Id(80))
            item_tree_with_source_map(Id(80))
            module_body_with_source_map(Id(200))
            File::diagnostics_(Id(80))
        "#]],
    );
}

#[test]
fn a_cancelled_snapshot_stops_and_the_others_go_on() {
    let mut db = RootDatabase::default();
    let file = db.add_lone_file("a.ram".into(), PROGRAM.into());
    let analysis = db.analysis();
    analysis.cancellation_token().cancel();
    assert!(matches!(analysis.diagnostics(file), Err(Cancelled::Local)));
    assert!(db.analysis().diagnostics(file).is_ok());
}

/// The database pauses when the lowering starts, so the edit arrives while a
/// snapshot is in the middle of a check.
#[test]
fn an_edit_cancels_a_snapshot_in_the_middle_of_a_check() {
    let (started_tx, started) = mpsc::channel();
    let storage = salsa::Storage::new(Some(Box::new(move |event: salsa::Event| {
        if let salsa::EventKind::WillExecute { database_key } = event.kind
            && format!("{database_key:?}").starts_with("module_body_with_source_map")
            && started_tx.send(()).is_ok()
        {
            thread::sleep(Duration::from_millis(50));
        }
    })));
    let mut db = RootDatabase::with_storage(storage, InstructionSet::standard());
    let file = db.add_lone_file("a.ram".into(), PROGRAM.into());

    let analysis = db.analysis();
    let worker = thread::spawn(move || analysis.diagnostics(file).map(<[_]>::len));
    started.recv().unwrap();
    // Waits until the worker has unwound and dropped its snapshot.
    file.set_text(&mut db).to("STORE =1\n".into());
    assert!(matches!(worker.join().unwrap(), Err(Cancelled::PendingWrite)));
    assert_eq!(file.diagnostics(&db)[0].message, "STORE does not take immediate operands");
}

/// A package of two modules, `main` and `io`. Editing the code inside `io`
/// leaves every item tree equal, so the def map is not built again and
/// `main` is not lowered again. Only the link and what reads it run.
#[test]
fn an_edit_inside_a_module_does_not_resolve_imports_again() {
    let (mut db, log) = logged_db();
    let manifest = File::new(&db, "p/ram.toml".into(), "[package]\nname = \"p\"\n".into());
    let main = File::new(&db, "p/src/main.ram".into(), "use io::print\nJUMP print\n".into());
    let io = File::new(&db, "p/src/io.ram".into(), "pub print: WRITE =1\nHALT\n".into());
    let package = Package::with_files(&db, "p".into(), Some(manifest), vec![main, io]);
    db.add_package(package);
    let check = |db: &RootDatabase| {
        let _ = package.program(db);
        let _ = main.diagnostics(db);
        let _ = io.diagnostics(db);
    };
    check(&db);

    log.lock().unwrap().clear();
    io.set_text(&mut db).to("pub print: WRITE =2\nHALT\n".into());
    check(&db);
    let log = log.lock().unwrap().join("\n") + "\n";
    assert!(!log.contains("def_map"), "the def map ran again:\n{log}");
    expect![[r#"
        File::parse_(Id(82))
        item_tree_with_source_map(Id(82))
        module_body_with_source_map(Id(201))
        module_body(Id(181))
        link(Id(100))
        Package::linked_body_(Id(100))
        Package::program_(Id(100))
        Package::link_map_(Id(100))
        Package::lints_(Id(100))
        Package::ops_(Id(100))
        Package::cfg_(Id(100))
        Package::flow_(Id(100))
        File::diagnostics_(Id(81))
        File::diagnostics_(Id(82))
        module_source_map(Id(281))
    "#]]
    .assert_eq(&log);
}

/// Each file reports its own problems: the import errors and lowering errors
/// of its module, and the lints of the linked package that point into it.
#[test]
fn each_file_of_a_package_reports_its_own_problems() {
    let mut db = RootDatabase::default();
    let file = |db: &RootDatabase, path: &str, text: &str| {
        File::new(db, format!("p/{path}").into(), text.to_owned())
    };
    let manifest = file(&db, "ram.toml", "[package]\nname = \"p\"\n");
    let main = file(&db, "src/main.ram", "use io::{print, secret}\nLOAD =1\nJUMP print\n");
    let io = file(&db, "src/io.ram", "reg secret\npub print: WRITE nowhere\nHALT\nWRITE 1\n");
    let lost = file(&db, "src/lost.ram", "HALT\n");
    let package = Package::with_files(&db, "p".into(), Some(manifest), vec![main, io, lost]);
    db.add_package(package);

    let report = |file: File| {
        let text = file.text(&db);
        let lines: Vec<String> = file
            .diagnostics(&db)
            .iter()
            .map(|it| {
                let span = it.labeled_spans[0].0.clone();
                format!("{:?} {:?}: {}", it.kind, &text[span], it.message)
            })
            .collect();
        lines.join("\n") + "\n"
    };
    expect![[r#"
        Error "secret": `secret` is private to `io`
        Advice "JUMP print": this jump goes on in module `io`
    "#]]
    .assert_eq(&report(main));
    expect![[r#"
        Error "nowhere": `nowhere` is not defined
        Warning "WRITE 1": unreachable code
    "#]]
    .assert_eq(&report(io));
    expect![[r#"
        Advice "": nothing the entry imports reaches module `lost`, so it is not linked or checked
    "#]]
    .assert_eq(&report(lost));
}

/// `ram.toml` reports its own errors, never parse errors as if it were code.
#[test]
fn a_manifest_reports_what_is_wrong_with_it() {
    let mut db = RootDatabase::default();
    let manifest = File::new(&db, "p/ram.toml".into(), "[package]\nname = \"p\"\n".into());
    let main = File::new(&db, "p/src/start.ram".into(), "HALT\n".into());
    let package = Package::with_files(&db, "p".into(), Some(manifest), vec![main]);
    db.add_package(package);
    let report = |db: &RootDatabase| {
        let text = manifest.text(db);
        let lines: Vec<String> = manifest
            .diagnostics(db)
            .iter()
            .map(|it| format!("{:?}: {}", &text[it.labeled_spans[0].0.clone()], it.message))
            .collect();
        lines.join("\n") + "\n"
    };
    expect![[r#"
        "\"p\"": the entry `src/main.ram` is not a module of the package
    "#]]
    .assert_eq(&report(&db));

    manifest.set_text(&mut db).to("[package]\nname = \"p\"\nentry = \"src/start.ram\"\n".into());
    assert_eq!(report(&db), "\n");

    manifest.set_text(&mut db).to("[package]\nname = \"2p\"\n".into());
    expect![[r#"
        "\"2p\"": `2p` is not a valid package name: use a letter, then letters, digits or `_`
    "#]]
    .assert_eq(&report(&db));
}
