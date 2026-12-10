//! The VM is the oracle: no real run may contradict what the analyses claim.
//!
//! Each program runs one step at a time. A step limit of `n` stops the
//! machine before instruction `n + 1` and names it in the fault, so the test
//! sees every instruction that runs, and the registers just before it,
//! without any API added for it. Then it checks the claims at that point:
//!
//! * no instruction that runs is in an "unreachable code" lint;
//! * every register constant propagation knows holds that value;
//! * a register read before any write still holds 0;
//! * an instruction that always faults does fault, at that instruction.
//!
//! Dead stores are not checked: a run cannot show that a value is never
//! read without tracking every read.

use std::collections::HashSet;
use std::path::Path;

use hir::PackageExt as _;
use ram_core::{Fault, FaultKind, InstructionSet};
use ram_vm::{Machine, Program, Tape};

use crate::cfg::Cfg;
use crate::dataflow::solve;
use crate::flow::{Constants, Flow};
use crate::lattice::{Flat, Reachable, index};
use crate::lints::{Anchor, LintKind, lints};
use crate::ops::Ops;

const STEPS: u64 = 20_000;

const INPUTS: &[&[i64]] =
    &[&[], &[0], &[1], &[3, 1, 2], &[5, 9, 3, 7, 1, 4, 8, 2, 6, 0], &[-4, 0, 7, 7, -1, 12]];

/// Programs that give constant propagation something to decide.
const PROGRAMS: &[&str] = &[
    "LOAD =0\nJZERO skip\nWRITE =1\nskip: LOAD =3\nSTORE 1\nloop: LOAD 1\nSUB =1\nSTORE 1\nJGTZ loop\nHALT\n",
    "READ 1\nLOAD 1\nJZERO zero\nDIV 2\nzero: WRITE 1\nHALT\n",
    "LOAD 4\nADD =7\nSTORE 2\nMUL 2\nJGTZ big\nHALT\nbig: WRITE 2\nHALT\n",
    "LOAD =9223372036854775807\nREAD 1\nADD 1\nWRITE 0\nHALT\n",
    "READ 3\nSTORE 5\nLOAD 5\nSTORE 2[3]\nLOAD *3\nWRITE 0\nJUMP end\nWRITE =9\nend:\n",
    "LOAD =1\nloop: JGTZ loop\nHALT\n",
];

/// Packages of several modules, which run as their linked body: named and
/// pinned registers, constants, jumps between modules, and a `HALT` the
/// linker adds where a module falls off its end.
const PACKAGES: &[&str] = &[
    "//- ram.toml
[package]
name = \"sorting\"
//- src/main.ram
use io::{count, print_all}
use layout::ARRAY
reg i
        read count
        load =0
        store i
fill:   load count
        sub i
        jzero done
        read ARRAY[i]
        load i
        add =1
        store i
        jump fill
done:   jump print_all
//- src/io.ram
use layout::ARRAY
pub reg count
reg k
pub print_all:
        load =0
        store k
next:   load count
        sub k
        jzero stop
        write ARRAY[k]
        load k
        add =1
        store k
        jump next
stop:   halt
//- src/layout.ram
pub const ARRAY = 100
",
    "//- ram.toml
[package]
name = \"fall\"
//- src/main.ram
use step::{twice, out}
reg pinned = 7
        load =3
        store pinned
        store 2
        jump twice
//- src/step.ram
reg total
pub twice:
        load 2
        add 2
        store total
        jgtz out
pub out:
        write total
",
];

#[test]
fn no_run_contradicts_the_analyses_of_packages() {
    for (i, fixture) in PACKAGES.iter().enumerate() {
        assert!(check(&format!("package {i}"), fixture), "package {i} does not compile");
    }
}

#[test]
fn no_run_contradicts_the_analyses() {
    let inputs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../inputs");
    let mut files: Vec<_> = std::fs::read_dir(&inputs)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "ram"))
        .collect();
    files.sort();
    let mut checked = 0;
    for path in &files {
        let text = std::fs::read_to_string(path).unwrap();
        checked += usize::from(check(&path.display().to_string(), &format!("//- a.ram\n{text}")));
    }
    for (i, text) in PROGRAMS.iter().enumerate() {
        let fixture = format!("//- a.ram\n{text}");
        assert!(check(&format!("program {i}"), &fixture), "program {i} does not compile");
    }
    // The other four examples do not compile.
    assert_eq!(checked, 10, "the number of example programs that compile changed");
}

/// Runs the package `fixture` describes on every input and checks each
/// step. Returns whether the package compiled.
fn check(name: &str, fixture: &str) -> bool {
    let set = InstructionSet::standard();
    let mut db = test_fixture::TestDb::default();
    let package = test_fixture::package(&mut db, fixture);
    let body = package.linked_body(&db).clone();
    let Ok(program) = Program::compile(&body, &set) else { return false };
    let ops = Ops::new(&body, &set);
    let cfg = Cfg::new(&ops);
    let flow = Flow::new(&cfg, &ops);
    let constants = Constants::new(&ops);
    let results = solve(&constants, &cfg, &ops);

    let mut before = vec![Reachable::No; ops.iter().count()];
    results.visit(&constants, &cfg, &ops, |id, state| before[index(id)] = state.clone());
    let mut unreachable = HashSet::new();
    let mut zero_reads = Vec::new();
    for lint in lints(&body, &ops, &cfg, &flow) {
        match (lint.kind, lint.at) {
            (LintKind::Unreachable, Anchor::Run { first, last }) => {
                unreachable.extend(index(first)..=index(last));
            }
            (LintKind::ReadBeforeWrite { register }, Anchor::Instruction(id)) => {
                zero_reads.push((index(id), register));
            }
            _ => {}
        }
    }
    let faults: Vec<usize> = flow.faults().iter().map(|&(id, _)| index(id)).collect();

    for input in INPUTS {
        let mut machine = Machine::new(&program);
        let mut tape = Tape::new(input.to_vec());
        for steps in 0..STEPS {
            let pc = match machine.run_for(&mut tape, steps) {
                Err(Fault { pc, kind: FaultKind::StepLimit(_) }) => pc.index(),
                // A halt, or a fault such as running out of input: the run
                // is over, and every instruction it ran was checked.
                Ok(_) | Err(_) => break,
            };
            let at = || format!("{name} {input:?}, step {steps}, instruction {pc}");
            assert!(!unreachable.contains(&pc), "{}: ran code reported unreachable", at());
            let Reachable::Yes(registers) = &before[pc] else {
                panic!("{}: ran code constant propagation never reaches", at());
            };
            for (slot, register) in ops.registers().iter() {
                if let Flat::Exactly(value) = registers[index(slot)] {
                    let actual = machine.registers().get(*register);
                    assert_eq!(actual, value, "{}: {register} holds {actual}, not {value}", at());
                }
            }
            for &(_, register) in zero_reads.iter().filter(|&&(at, _)| at == pc) {
                assert_eq!(machine.registers().get(register), 0, "{}: {register} is not 0", at());
            }
            if faults.contains(&pc) {
                let outcome = machine.run_for(&mut tape, steps + 1);
                let faulted = matches!(outcome, Err(Fault { pc: at, kind }) if at.index() == pc && !matches!(kind, FaultKind::StepLimit(_)));
                assert!(faulted, "{}: the fault the analysis predicts did not happen", at());
                break;
            }
        }
    }
    true
}
