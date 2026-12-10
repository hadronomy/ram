#![expect(
    clippy::needless_raw_string_hashes,
    reason = "expect-test writes every snapshot as a raw string with hashes"
)]

use std::fmt::Write;

use expect_test::{Expect, expect};
use test_fixture::TestDb;

use crate::{Module, PackageExt as _};

/// Lowers `text` as a lone file and prints the body, then one line per
/// diagnostic of the def map and of the lowering.
#[track_caller]
#[expect(clippy::needless_pass_by_value, reason = "each call site builds its own `expect!`")]
fn check(text: &str, expect: Expect) {
    let (db, module) = lone(text);
    let mut out = module.body(&db).display(&db).to_string();
    for diagnostic in module.package.def_map(&db).diagnostics() {
        writeln!(out, "error {:?}: {}", diagnostic.range(&db), diagnostic.kind).unwrap();
    }
    for diagnostic in module.source_map(&db).diagnostics() {
        writeln!(out, "error {:?}: {diagnostic}", diagnostic.range()).unwrap();
    }
    expect.assert_eq(&out);
}

fn lone(text: &str) -> (TestDb, Module) {
    let mut db = TestDb::default();
    let package = test_fixture::package(&mut db, &format!("//- a.ram\n{text}"));
    let file = package.files(&db)[0];
    (db, Module { package, file })
}

#[test]
fn every_operand_form() {
    check(
        "LOAD =5\nLOAD 3\nLOAD *3\nLOAD 2[3]\nJUMP end\nend: HALT\n",
        expect![[r#"
                 LOAD =5
                 LOAD 3
                 LOAD *3
                 LOAD 2[3]
                 JUMP end
            end: HALT
        "#]],
    );
}

#[test]
fn labels_name_the_next_instruction() {
    check(
        "start:\n\n  # a comment\nfirst:\nsecond: load 1\nJUMP first\n",
        expect![[r#"
            start: first: second: LOAD 1
                                  JUMP first
        "#]],
    );
}

#[test]
fn a_label_after_the_last_instruction_names_the_end() {
    check(
        "JZERO done\nWRITE 1\ndone:\n",
        expect![[r#"
            JZERO done
            WRITE 1
            done:
        "#]],
    );
}

#[test]
fn labels_resolve_before_their_definition() {
    check(
        "JUMP later\nLOAD =later\nlater: HALT\n",
        expect![[r#"
                   JUMP later
                   LOAD later
            later: HALT
        "#]],
    );
}

#[test]
fn operands_without_a_meaning_are_broken() {
    check(
        "LOAD 70000\nLOAD =x\nJUMP nowhere\nLOAD *end\nLOAD 1[x]\nLOAD x[1]\nLOAD =1[2]\nend: HALT\n",
        expect![[r#"
                 LOAD ?
                 LOAD ?
                 JUMP ?
                 LOAD ?
                 LOAD ?
                 LOAD ?
                 LOAD ?
            end: HALT
            error 5..10: register 70000 does not exist
            error 16..18: `x` is not defined
            error 24..31: `nowhere` is not defined
            error 37..41: `end` is a label, but a register goes here
            error 47..51: `x` is not defined
            error 57..61: `x` is not defined
            error 67..72: this operand form is not supported
        "#]],
    );
}

#[test]
fn syntax_errors_break_operands_without_a_second_report() {
    check(
        "READ [1]\nLOAD =\nLOAD 99999999999999999999\n",
        expect![[r#"
            READ ?
            LOAD ?
            LOAD ?
        "#]],
    );
}

#[test]
fn a_label_defined_twice_keeps_its_first_line() {
    check(
        "twice: LOAD 1\ntwice: LOAD 2\nJUMP twice\n",
        expect![[r#"
            twice: LOAD 1
                   LOAD 2
                   JUMP twice
            error 14..19: `twice` is defined more than once in this module
        "#]],
    );
}

#[test]
fn moving_code_gives_an_equal_body() {
    let (before_db, before) = lone("loop: LOAD =1\nJUMP loop\n");
    let (after_db, after) = lone("\n\n  loop:   LOAD =1 # one\n    JUMP loop\n");
    assert_eq!(before.body(&before_db), after.body(&after_db));
    assert_ne!(before.source_map(&before_db), after.source_map(&after_db));
}
