//! What each check reports, on small programs.
#![expect(
    clippy::needless_raw_string_hashes,
    reason = "expect-test writes every snapshot as a raw string with hashes"
)]

use std::fmt::Write as _;

use expect_test::{Expect, expect};
use hir::{Module, Origin, PackageExt as _};
use ram_core::InstructionSet;

use crate::cfg::Cfg;
use crate::flow::Flow;
use crate::lints::{Level, lints};
use crate::ops::Ops;

/// One line per lint: the lines it covers, its level, message and help.
fn check(text: &str, expect: &Expect) {
    let (db, package) = super::lone(text);
    let body = package.linked_body(&db);
    let map = package.link_map(&db);
    let file = package.files(&db)[0];
    let source_map = Module { package, file }.source_map(&db);
    // Every instruction of a lone file comes from its one module.
    let range = |id| match map.origin(id) {
        Origin::Module { instruction, .. } => source_map[instruction].range(),
        Origin::End { .. } => unreachable!("a lone file gets no added HALT"),
    };
    let ops = Ops::new(body, &InstructionSet::standard());
    let cfg = Cfg::new(&ops);
    let flow = Flow::new(&cfg, &ops);
    let line = |offset: usize| text[..offset].matches('\n').count() + 1;
    let mut out = String::new();
    for lint in lints(body, &ops, &cfg, &flow) {
        let (first, last) = lint.at.ends();
        let range = range(first).cover(range(last));
        let (first, last) = (line(range.start().into()), line(usize::from(range.end())));
        let lines = if first == last { format!("{first}") } else { format!("{first}-{last}") };
        let level = match lint.kind.level() {
            Level::Advice => "advice",
            Level::Warning => "warning",
            Level::Error => "error",
        };
        writeln!(out, "{lines}: {level}: {} ({})", lint.kind, lint.kind.help()).unwrap();
    }
    expect.assert_eq(&out);
}

#[test]
fn unknown_instructions_and_wrong_operands() {
    check(
        "FROB 1\nSTORE =2\nHALT 3\nJUMP\nHALT\n",
        &expect![[r#"
            1: error: unknown instruction `FROB` (use one of the instructions the language defines)
            2: error: STORE does not take immediate operands (STORE takes a direct, indirect or indexed operand)
            3: error: HALT takes no operand (HALT takes no operand)
            4: error: JUMP needs an operand (JUMP takes a label operand)
        "#]],
    );
}

#[test]
fn broken_operands_are_not_reported_twice() {
    check("LOAD nowhere\nHALT\n", &expect![""]);
    // The name is wrong whatever the operand is.
    check(
        "FROB nowhere\nHALT\n",
        &expect![[r#"
            1: error: unknown instruction `FROB` (use one of the instructions the language defines)
        "#]],
    );
}

#[test]
fn code_after_a_jump_is_unreachable_in_one_run() {
    check(
        "        JUMP end
                 LOAD =1
                 WRITE 1
         end:    HALT
        ",
        &expect![[r#"
            2-3: warning: unreachable code (no run of the program reaches these instructions)
        "#]],
    );
}

#[test]
fn a_jump_that_always_goes_one_way() {
    check(
        "        LOAD =0
                 JZERO skip
                 WRITE =1
         skip:   JGTZ skip
                 HALT
        ",
        &expect![[r#"
            2: advice: this JZERO always jumps (the accumulator always holds 0 here)
            3: warning: unreachable code (no run of the program reaches these instructions)
            4: advice: this JGTZ never jumps (the accumulator always holds 0 here)
        "#]],
    );
}

#[test]
fn a_jump_that_depends_on_input_is_quiet() {
    check(
        "        READ 0
                 JZERO skip
                 WRITE =1
         skip:   HALT
        ",
        &expect![""],
    );
}

#[test]
fn a_loop_with_no_way_out() {
    check(
        "        READ 1
         loop:   LOAD 1
                 WRITE 1
                 JUMP loop
                 HALT
        ",
        &expect![[r#"
            2: warning: this loop never reaches HALT (no path out of the loop reaches HALT or the end of the program, so only a fault can stop the run)
            5: warning: unreachable code (no run of the program reaches these instructions)
        "#]],
    );
}

#[test]
fn a_loop_whose_exit_never_runs() {
    check(
        "        LOAD =1
         loop:   JGTZ loop
                 HALT
        ",
        &expect![[r#"
            2: advice: this JGTZ always jumps (the accumulator always holds 1 here)
            2: warning: this loop never reaches HALT (no path out of the loop reaches HALT or the end of the program, so only a fault can stop the run)
            3: warning: unreachable code (no run of the program reaches these instructions)
        "#]],
    );
}

#[test]
fn a_loop_that_counts_down_ends() {
    check(
        "        READ 1
         loop:   LOAD 1
                 SUB =1
                 STORE 1
                 JGTZ loop
                 HALT
        ",
        &expect![""],
    );
}

#[test]
fn only_the_loop_a_run_cannot_leave_is_reported() {
    // The first loop can leave into the second, which nothing leaves.
    check(
        "        READ 1
         outer:  LOAD 1
                 JZERO inner
                 JUMP outer
         inner:  WRITE 1
                 JUMP inner
        ",
        &expect![[r#"
            5: warning: this loop never reaches HALT (no path out of the loop reaches HALT or the end of the program, so only a fault can stop the run)
        "#]],
    );
}

#[test]
fn a_loop_that_falls_off_the_end_ends() {
    // Leaving the loop reaches the end of the program, which halts.
    check(
        "        READ 1
         loop:   LOAD 1
                 JGTZ loop
        ",
        &expect![""],
    );
}

#[test]
fn a_loop_through_two_blocks_with_no_way_out() {
    check(
        "        READ 1
         a:      LOAD 1
                 JUMP b
         b:      WRITE 1
                 JUMP a
        ",
        &expect![[r#"
            2: warning: this loop never reaches HALT (no path out of the loop reaches HALT or the end of the program, so only a fault can stop the run)
        "#]],
    );
}

#[test]
fn a_register_read_before_any_write() {
    check(
        "        LOAD 3
                 ADD 3
                 STORE 4
                 WRITE 4
                 HALT
        ",
        &expect![[r#"
            1: warning: R3 is read before any instruction writes it (every register starts at 0, so this reads 0)
        "#]],
    );
}

#[test]
fn a_write_on_one_path_is_enough() {
    check(
        "        READ 0
                 JZERO skip
                 STORE 2
         skip:   WRITE 2
                 HALT
        ",
        &expect![""],
    );
}

#[test]
fn a_write_behind_a_jump_that_never_goes_there_does_not_count() {
    check(
        "        JZERO skip
                 READ 2
         skip:   WRITE 2
                 HALT
        ",
        &expect![[r#"
            1: advice: this JZERO always jumps (the accumulator always holds 0 here)
            1: warning: the accumulator is read before any instruction writes it (every register starts at 0, so this reads 0)
            2: warning: unreachable code (no run of the program reaches these instructions)
            3: warning: R2 is read before any instruction writes it (every register starts at 0, so this reads 0)
        "#]],
    );
}

#[test]
fn a_store_that_is_overwritten_before_any_read() {
    check(
        "        READ 0
                 STORE 1
                 LOAD =5
                 STORE 1
                 WRITE 1
                 STORE 2
                 HALT
        ",
        &expect![[r#"
            2: advice: the value stored in R1 is never read (every path writes the register again, or stops, before anything reads it)
            6: advice: the value stored in R2 is never read (every path writes the register again, or stops, before anything reads it)
        "#]],
    );
}

#[test]
fn a_store_read_around_a_loop_is_live() {
    check(
        "        READ 1
         loop:   LOAD 1
                 SUB =1
                 STORE 1
                 JGTZ loop
                 HALT
        ",
        &expect![""],
    );
}

#[test]
fn heap_access_reads_its_address_register() {
    check(
        "        READ 0
                 STORE 5
                 LOAD *5
                 STORE 2[5]
                 HALT
        ",
        &expect![""],
    );
}

#[test]
fn arithmetic_that_always_faults() {
    check(
        "        READ 1
                 LOAD 1
                 DIV 2
                 WRITE 0
                 HALT
        ",
        &expect![[r#"
            3: warning: R2 is read before any instruction writes it (every register starts at 0, so this reads 0)
            3: warning: this DIV always divides by zero (every run that gets here stops with a fault)
            4-5: warning: unreachable code (no run of the program reaches these instructions)
        "#]],
    );
    check(
        "        LOAD =9223372036854775807
                 MUL =2
                 HALT
        ",
        &expect![[r#"
            2: warning: this MUL always overflows (the result does not fit in a 64-bit integer, so every run that gets here stops with a fault)
            3: warning: unreachable code (no run of the program reaches these instructions)
        "#]],
    );
}

#[test]
fn a_fault_at_the_start_of_a_block_ends_that_block() {
    // The fault is the first instruction of its block, right at the end of
    // the block before it, which it must not be counted in.
    check(
        "        READ 1
                 LOAD 1
                 JGTZ b
                 WRITE 1
         b:      DIV =0
                 WRITE 0
                 HALT
        ",
        &expect![[r#"
            5: warning: this DIV always divides by zero (every run that gets here stops with a fault)
            6-7: warning: unreachable code (no run of the program reaches these instructions)
        "#]],
    );
}

#[test]
fn constant_division_folds() {
    check(
        "        LOAD =6
                 DIV =3
                 SUB =2
                 JZERO done
                 WRITE 0
         done:   HALT
        ",
        &expect![[r#"
            4: advice: this JZERO always jumps (the accumulator always holds 0 here)
            5: warning: unreachable code (no run of the program reaches these instructions)
        "#]],
    );
}

#[test]
fn a_divisor_that_depends_on_input_is_quiet() {
    check("READ 1\nREAD 2\nLOAD 1\nDIV 2\nWRITE 0\nHALT\n", &expect![""]);
}
