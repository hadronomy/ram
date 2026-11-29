use base_db::input::FileId;
use hir::ids::DefId;
use hir_def::item_tree::ItemTree;
use ram_core::examples::math_plugin::MATH;
use ram_core::{Fault, FaultKind, InstructionSet, OperandError, OperandKind, Pc, Register};
use ram_syntax::{AstNode, SyntaxNode};

use crate::{CompileErrorKind, Halted, Machine, Program, Tape};

fn compile_with(source: &str, set: &InstructionSet) -> Result<Program, CompileErrorKind> {
    let (events, errors) = ram_parser::parse(source);
    assert!(errors.is_empty(), "{source:?} does not parse: {errors:?}");
    let (tree, cache) = ram_parser::build_tree(events);
    let root = ram_syntax::Program::cast(SyntaxNode::new_root_with_resolver(tree, cache)).unwrap();
    let file = FileId(0);
    let item_tree = ItemTree::lower(&root, file);
    let body = hir::lower::lower_program(&root, DefId::default(), file, &item_tree).unwrap();
    Program::compile(&body, set).map_err(|error| error.kind)
}

fn compile(source: &str) -> Result<Program, CompileErrorKind> {
    compile_with(source, &InstructionSet::standard())
}

/// Compiles and runs `source`, returning how it ended and what it wrote.
fn run(source: &str, input: &[i64]) -> (Result<Halted, Fault>, Vec<i64>) {
    let program = compile(source).unwrap();
    let mut tape = Tape::new(input.to_vec());
    let outcome = Machine::new(&program).run(&mut tape);
    (outcome, tape.output)
}

fn halts(steps: u64, output: &[i64]) -> (Result<Halted, Fault>, Vec<i64>) {
    (Ok(Halted { steps }), output.to_vec())
}

fn faults(pc: u32, kind: FaultKind, output: &[i64]) -> (Result<Halted, Fault>, Vec<i64>) {
    (Err(Fault { pc: Pc::new(pc), kind }), output.to_vec())
}

#[test]
fn arithmetic_on_the_accumulator() {
    let source = "LOAD =7\nADD =5\nSUB =2\nMUL =3\nDIV =4\nWRITE 0\nHALT";
    assert_eq!(run(source, &[]), halts(7, &[7]));
}

#[test]
fn register_zero_is_the_accumulator() {
    let source = "LOAD =4\nSTORE 1\nADD 1\nWRITE 0\nREAD 0\nWRITE 0\nHALT";
    assert_eq!(run(source, &[9]), halts(7, &[8, 9]));
}

#[test]
fn indirect_and_indexed_operands_address_the_heap() {
    let source = "
        LOAD =100
        STORE 1     # R1 points at heap cell 100
        LOAD =42
        STORE *1    # heap[100] = 42
        LOAD =2
        STORE 2     # R2 = 2
        LOAD =7
        STORE 98[2] # heap[98 + 2] = 7, overwriting 42
        LOAD *1
        WRITE 0
        WRITE 98[2]
        HALT
    ";
    assert_eq!(run(source, &[]), halts(12, &[7, 7]));
}

#[test]
fn labels_jump_forwards_and_backwards() {
    let source = "
                LOAD =3
        loop:   JZERO end
                WRITE 0
                SUB =1
                JUMP loop
        end:    HALT
    ";
    assert_eq!(run(source, &[]), halts(15, &[3, 2, 1]));
}

#[test]
fn jgtz_jumps_only_when_positive() {
    let source = "
                READ 0
                JGTZ yes
                WRITE =0
                HALT
        yes:    WRITE =1
                HALT
    ";
    assert_eq!(run(source, &[5]), halts(4, &[1]));
    assert_eq!(run(source, &[0]), halts(4, &[0]));
    assert_eq!(run(source, &[-5]), halts(4, &[0]));
}

#[test]
fn falling_off_the_end_halts() {
    assert_eq!(run("WRITE =1\nWRITE =2", &[]), halts(2, &[1, 2]));
}

#[test]
fn faults_say_what_failed_and_where() {
    assert_eq!(run("WRITE =1\nDIV =0", &[]), faults(1, FaultKind::DivisionByZero, &[1]));
    assert_eq!(run("READ 1\nREAD 1", &[4]), faults(1, FaultKind::InputExhausted, &[]));
    assert_eq!(
        run(&format!("LOAD ={}\nADD =1", i64::MAX), &[]),
        faults(1, FaultKind::Overflow, &[])
    );
    assert_eq!(run("SUB =1\nSTORE 1\nLOAD *1", &[]), faults(2, FaultKind::BadAddress(-1), &[]));
}

#[test]
fn step_limit_stops_endless_loops() {
    let program = compile("loop: JUMP loop").unwrap();
    let outcome = Machine::new(&program).run_for(&mut Tape::default(), 10);
    assert_eq!(outcome, Err(Fault { pc: Pc::new(0), kind: FaultKind::StepLimit(10) }));
}

#[test]
fn initial_state_can_be_seeded() {
    let program = compile("LOAD 1\nADD *2\nWRITE 0").unwrap();
    let mut machine = Machine::new(&program);
    machine.registers_mut().set(Register::new(1), 30);
    machine.registers_mut().set(Register::new(2), 500);
    machine.heap_mut().set(500, 12).unwrap();
    let mut tape = Tape::default();
    assert_eq!(machine.run(&mut tape), Ok(Halted { steps: 3 }));
    assert_eq!(tape.output, [42]);
}

#[test]
fn compiling_rejects_what_the_table_rejects() {
    let wrong_kind =
        |opcode, kind| Err(CompileErrorKind::Operand(OperandError::WrongKind { opcode, kind }));
    assert_eq!(compile("STORE =1").map(|_| ()), wrong_kind("STORE", OperandKind::Immediate));
    assert_eq!(compile("x: LOAD x").map(|_| ()), wrong_kind("LOAD", OperandKind::Label));
    assert_eq!(compile("JUMP 3").map(|_| ()), wrong_kind("JUMP", OperandKind::Direct));
    assert_eq!(
        compile("JUMP nowhere").map(|_| ()),
        Err(CompileErrorKind::UndefinedLabel("nowhere".into()))
    );
    assert_eq!(
        compile("FROB 1").map(|_| ()),
        Err(CompileErrorKind::UnknownInstruction("FROB".into()))
    );
}

#[test]
fn plugin_instructions_run_like_standard_ones() {
    let set = InstructionSet::standard().with_plugin(MATH).unwrap();
    let program = compile_with("SUB =3\nABS\nPOW =4\nSQRT\nWRITE 0\nSQRT", &set).unwrap();
    assert!(compile("ABS").is_err(), "plugins are opt-in");

    let mut tape = Tape::default();
    assert_eq!(Machine::new(&program).run(&mut tape), Ok(Halted { steps: 6 }));
    assert_eq!(tape.output, [9]);

    let negative = compile_with("SUB =4\nSQRT", &set).unwrap();
    let fault = Machine::new(&negative).run(&mut Tape::default()).unwrap_err();
    assert!(matches!(fault.kind, FaultKind::Plugin(_)), "{fault:?}");
}

#[test]
fn bubble_sort_sorts() {
    let source = include_str!("../../../inputs/bubble_sort.ram");
    let (outcome, output) = run(source, &[5, 3, 1, 4, 5, 2]);
    assert!(outcome.is_ok(), "{outcome:?}");
    assert_eq!(output, [1, 2, 3, 4, 5]);
}
