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
    let db = RootDatabase { storage, instruction_set: Arc::new(InstructionSet::standard()) };
    (db, log)
}

/// Checks `before`, sets the text to `after`, checks again, and compares the
/// queries the second check executed with `expect`.
#[track_caller]
#[expect(clippy::needless_pass_by_value, reason = "each call site builds its own `expect!`")]
fn check_edit(before: &str, after: &str, expect: Expect) {
    let (mut db, log) = logged_db();
    let file = File::new(&db, "edit.ram".into(), before.into());
    let check = |db: &RootDatabase| {
        let _ = file.program(db);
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
            File::parse_(Id(0))
            body_with_source_map(Id(0))
            File::body_(Id(0))
            File::source_map_(Id(0))
            File::diagnostics_(Id(0))
        "#]],
    );
}

#[test]
fn changing_an_operand_compiles_again() {
    check_edit(
        PROGRAM,
        "loop: LOAD 2\n      JZERO end\n      JUMP loop\nend:  HALT\n",
        expect![[r#"
            File::parse_(Id(0))
            body_with_source_map(Id(0))
            File::body_(Id(0))
            File::program_(Id(0))
            File::source_map_(Id(0))
            File::diagnostics_(Id(0))
            File::lints_(Id(0))
            File::ops_(Id(0))
            File::cfg_(Id(0))
            File::flow_(Id(0))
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
            File::parse_(Id(0))
            body_with_source_map(Id(0))
            File::diagnostics_(Id(0))
        "#]],
    );
}

#[test]
fn a_cancelled_snapshot_stops_and_the_others_go_on() {
    let db = RootDatabase::default();
    let file = File::new(&db, "a.ram".into(), PROGRAM.into());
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
            && format!("{database_key:?}").starts_with("body_with_source_map")
            && started_tx.send(()).is_ok()
        {
            thread::sleep(Duration::from_millis(50));
        }
    })));
    let mut db = RootDatabase { storage, instruction_set: Arc::new(InstructionSet::standard()) };
    let file = File::new(&db, "a.ram".into(), PROGRAM.into());

    let analysis = db.analysis();
    let worker = thread::spawn(move || analysis.diagnostics(file).map(<[_]>::len));
    started.recv().unwrap();
    // Waits until the worker has unwound and dropped its snapshot.
    file.set_text(&mut db).to("STORE =1\n".into());
    assert!(matches!(worker.join().unwrap(), Err(Cancelled::PendingWrite)));
    assert_eq!(file.diagnostics(&db)[0].message, "STORE does not take immediate operands");
}
