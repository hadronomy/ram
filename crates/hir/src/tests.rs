#![expect(
    clippy::needless_raw_string_hashes,
    reason = "expect-test writes every snapshot as a raw string with hashes"
)]

use std::fmt::Write;

use expect_test::{Expect, expect};

/// Lowers `text` and prints the body, then one line per diagnostic.
#[track_caller]
#[expect(clippy::needless_pass_by_value, reason = "each call site builds its own `expect!`")]
fn check(text: &str, expect: Expect) {
    let parse = ram_syntax::parse(text);
    let (body, source_map) = crate::lower(parse.tree());
    let mut out = body.display().to_string();
    for diagnostic in source_map.diagnostics() {
        writeln!(out, "error {:?}: {diagnostic}", diagnostic.range()).unwrap();
    }
    expect.assert_eq(&out);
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
            error 16..18: `x` is not a number
            error 24..31: undefined label `nowhere`
            error 37..41: this operand form is not supported
            error 48..51: an index must be a number
            error 57..61: this operand form is not supported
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
            error 14..20: label `twice` is already defined
        "#]],
    );
}

#[test]
fn moving_code_gives_an_equal_body() {
    let lower = |text| crate::lower(ram_syntax::parse(text).tree());
    let (before, before_map) = lower("loop: LOAD =1\nJUMP loop\n");
    let (after, after_map) = lower("\n\n  loop:   LOAD =1 # one\n    JUMP loop\n");
    assert_eq!(before, after);
    assert_ne!(before_map, after_map);
}
