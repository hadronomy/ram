//! Which queries run again after each kind of edit.
//!
//! Early cut-off breaks without failing any other test, for example when a
//! position finds its way back into the body. These tests catch that.

#![expect(
    clippy::needless_raw_string_hashes,
    reason = "expect-test writes every snapshot as a raw string with hashes"
)]

use std::sync::{Arc, Mutex};

use expect_test::{Expect, expect};
use ram_core::InstructionSet;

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
