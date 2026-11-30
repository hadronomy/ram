//! The CFG, the solver and conditional constant propagation, on real text.
#![expect(
    clippy::needless_raw_string_hashes,
    reason = "expect-test writes every snapshot as a raw string with hashes"
)]

use std::fmt::Write as _;

use expect_test::{Expect, expect};
use hir::Body;
use ram_core::{Action, CustomInstruction, FaultKind, InstructionSet, Plugin};

use crate::cfg::{BlockId, Cfg, Target, Terminator};
use crate::dataflow::{Analysis, Direction, solve};
use crate::flow::{Constants, Flow};
use crate::lattice::{Flat, IdxSet, Reachable, index};
use crate::ops::{ACC, Op, Ops, Place, Slot, Value};

fn lower(text: &str, set: &InstructionSet) -> (Body, Ops, Cfg) {
    let (body, _) = hir::lower(ram_syntax::parse(text).tree());
    let ops = Ops::new(&body, set);
    let cfg = Cfg::new(&ops);
    (body, ops, cfg)
}

fn name(block: BlockId) -> String {
    format!("b{}", index(block))
}

fn target(target: Target) -> String {
    match target {
        Target::Block(block) => name(block),
        Target::End => "end".into(),
    }
}

/// One line per block: its instructions, where it goes, and what flow knows.
fn check(text: &str, expect: &Expect) {
    let (body, ops, cfg) = lower(text, &InstructionSet::standard());
    let flow = Flow::new(&cfg, &ops);
    let mut out = String::new();
    for (block, data) in cfg.blocks() {
        let instructions: Vec<String> =
            data.instructions.clone().map(|id| body.display_instruction(id).to_string()).collect();
        let exit = match data.terminator {
            Terminator::Halt => "halt".into(),
            Terminator::Goto(to) => format!("goto {}", target(to)),
            Terminator::Branch { taken, otherwise, .. } => {
                format!("branch {} else {}", target(taken), target(otherwise))
            }
        };
        let mut notes = Vec::new();
        if !flow.reaches(block) {
            notes.push("unreachable".to_string());
        }
        if let Some(taken) = flow.decided(block) {
            notes.push(if taken { "always taken" } else { "never taken" }.into());
        }
        let from: Vec<String> = cfg.predecessors(block).iter().copied().map(name).collect();
        write!(
            out,
            "{}: {} -> {exit}  [from {}]",
            name(block),
            instructions.join("; "),
            from.join(" ")
        )
        .unwrap();
        notes.iter().for_each(|note| write!(out, " {note}").unwrap());
        out.push('\n');
    }
    for &(id, fault) in flow.faults() {
        writeln!(out, "fault at `{}`: {fault}", body.display_instruction(id)).unwrap();
    }
    expect.assert_eq(&out);
}

#[test]
fn blocks_start_at_labels_and_after_jumps() {
    check(
        "        READ 1
         loop:   LOAD 1
                 SUB =1
                 STORE 1
                 JGTZ loop
                 WRITE 1
                 HALT
        ",
        &expect![[r#"
            b0: READ 1 -> goto b1  [from ]
            b1: LOAD 1; SUB =1; STORE 1; JGTZ loop -> branch b1 else b2  [from b0 b1]
            b2: WRITE 1; HALT -> halt  [from b1]
        "#]],
    );
}

#[test]
fn a_loop_over_a_constant_reaches_a_fixpoint() {
    // R1 is 3, then 2, 1 and 0 around the back edge, so the jump depends on
    // the run and both ways stay open.
    check(
        "        LOAD =3
                 STORE 1
         loop:   LOAD 1
                 SUB =1
                 STORE 1
                 JGTZ loop
                 HALT
        ",
        &expect![[r#"
            b0: LOAD =3; STORE 1 -> goto b1  [from ]
            b1: LOAD 1; SUB =1; STORE 1; JGTZ loop -> branch b1 else b2  [from b0 b1]
            b2: HALT -> halt  [from b1]
        "#]],
    );
}

#[test]
fn a_known_accumulator_decides_the_jump() {
    check(
        "        LOAD =0
                 JZERO skip
                 WRITE =1
         skip:   HALT
        ",
        &expect![[r#"
            b0: LOAD =0; JZERO skip -> branch b2 else b1  [from ] always taken
            b1: WRITE =1 -> goto b2  [from b0] unreachable
            b2: HALT -> halt  [from b0 b1]
        "#]],
    );
}

#[test]
fn registers_start_at_zero() {
    check(
        "        LOAD 7
                 JGTZ out
                 HALT
         out:    WRITE =1
        ",
        &expect![[r#"
            b0: LOAD 7; JGTZ out -> branch b2 else b1  [from ] never taken
            b1: HALT -> halt  [from b0]
            b2: WRITE =1 -> goto end  [from b0] unreachable
        "#]],
    );
}

#[test]
fn input_and_the_heap_are_unknown() {
    check(
        "        READ 1
                 LOAD 1
                 JZERO a
         a:      LOAD *1
                 JZERO b
         b:      HALT
        ",
        &expect![[r#"
            b0: READ 1; LOAD 1; JZERO a -> branch b1 else b1  [from ]
            b1: LOAD *1; JZERO b -> branch b2 else b2  [from b0 b0]
            b2: HALT -> halt  [from b1 b1]
        "#]],
    );
}

#[test]
fn a_certain_fault_ends_the_path() {
    check(
        "        LOAD =9223372036854775807
                 ADD =1
                 WRITE =1
                 JUMP next
         next:   LOAD =5
                 DIV 3
                 HALT
        ",
        &expect![[r#"
            b0: LOAD =9223372036854775807; ADD =1; WRITE =1; JUMP next -> goto b1  [from ]
            b1: LOAD =5; DIV 3; HALT -> halt  [from b0] unreachable
            fault at `ADD =1`: the result does not fit in a 64-bit integer
        "#]],
    );
}

#[test]
fn division_by_a_register_that_holds_zero_faults() {
    let (_, ops, cfg) = lower("LOAD =5\nDIV 3\nHALT\n", &InstructionSet::standard());
    let flow = Flow::new(&cfg, &ops);
    assert_eq!(
        flow.faults().iter().map(|&(_, fault)| fault).collect::<Vec<_>>(),
        [FaultKind::DivisionByZero]
    );
    assert!(!flow.halts_in(&cfg, cfg.entry().unwrap()));
}

#[test]
fn a_label_after_the_last_instruction_is_the_end() {
    check(
        "        JUMP done
                 WRITE =1
         done:
        ",
        &expect![[r#"
            b0: JUMP done -> goto end  [from ]
            b1: WRITE =1 -> goto end  [from ] unreachable
        "#]],
    );
}

#[test]
fn an_invalid_instruction_forgets_every_register() {
    check(
        "        LOAD =1
                 FROB 2
                 JZERO out
                 HALT
         out:    HALT
        ",
        &expect![[r#"
            b0: LOAD =1; FROB 2; JZERO out -> branch b2 else b1  [from ]
            b1: HALT -> halt  [from b0]
            b2: HALT -> halt  [from b0]
        "#]],
    );
}

#[test]
fn plugin_instructions_resolve_through_the_set() {
    const DOUBLE: CustomInstruction = CustomInstruction {
        name: "DOUBLE",
        doc: "Double the accumulator.",
        action: Action::Unary(|acc| Ok(acc * 2)),
    };
    let set = InstructionSet::standard()
        .with_plugin(Plugin { name: "test", instructions: &[DOUBLE] })
        .unwrap();
    let (body, ops, _) = lower("LOAD =1\nDOUBLE\nSTORE 4\n", &set);
    let [load, double, store] = body.instructions().map(|(id, _)| ops[id]).collect::<Vec<_>>()[..]
    else {
        panic!("three instructions");
    };
    assert_eq!(load, Op::Load(Value::Immediate(1)));
    assert_eq!(double, Op::Custom(None));
    let r4 = ops.registers().iter().find(|(_, register)| register.index() == 4).unwrap().0;
    assert_eq!(store, Op::Store(Place::Register(r4)));
    // The accumulator, then R4.
    assert_eq!(ops.registers().len(), 2);

    let (_, ops, _) = lower("DOUBLE\n", &InstructionSet::standard());
    assert!(matches!(ops.iter().next().unwrap().1, Op::Invalid(_)));
}

/// Registers some later instruction may read before writing them.
struct Live {
    slots: usize,
}

impl Analysis for Live {
    type Domain = IdxSet<ram_core::Register>;
    const DIRECTION: Direction = Direction::Backward;

    fn bottom(&self) -> Self::Domain {
        IdxSet::empty(self.slots)
    }

    fn apply(&self, op: Op, live: &mut Self::Domain) {
        let read = |live: &mut Self::Domain, slot: Slot| live.insert(slot);
        match op {
            Op::Load(Value::Register(slot)) => {
                live.remove(ACC);
                read(live, slot);
            }
            Op::Store(Place::Register(slot)) => {
                live.remove(slot);
                live.insert(ACC);
            }
            Op::Arith(_, Value::Register(slot)) => {
                live.insert(ACC);
                read(live, slot);
            }
            Op::Read(Place::Register(slot)) => live.remove(slot),
            Op::Jump { when: Some(_), .. } => live.insert(ACC),
            _ => {}
        }
    }
}

#[test]
fn a_backward_analysis_converges_around_a_loop() {
    let (body, ops, cfg) = lower(
        "        READ 1
         loop:   LOAD 1
                 SUB =1
                 STORE 1
                 JGTZ loop
                 HALT
        ",
        &InstructionSet::standard(),
    );
    let live = Live { slots: ops.registers().len() };
    let results = solve(&live, &cfg, &ops);
    let mut after = Vec::new();
    results.visit(&live, &cfg, &ops, |id, live| {
        let names: Vec<String> = live.iter().map(|slot| ops[slot].to_string()).collect();
        let line = format!(
            "{:<10} live after: {}",
            body.display_instruction(id).to_string(),
            names.join(" ")
        );
        after.push(line.trim_end().to_owned());
    });
    // Visited backward within each block.
    expect![[r#"
        READ 1     live after: R1
        JGTZ loop  live after: R1
        STORE 1    live after: R0 R1
        SUB =1     live after: R0
        LOAD 1     live after: R0
        HALT       live after:
    "#]]
    .assert_eq(&(after.join("\n") + "\n"));
}

#[test]
fn constants_hold_at_each_instruction() {
    let (_, ops, cfg) = lower("LOAD =4\nSTORE 2\nADD 2\nHALT\n", &InstructionSet::standard());
    let constants = Constants::new(&ops);
    let results = solve(&constants, &cfg, &ops);
    let Reachable::Yes(at_halt) = results.end(&constants, &cfg, &ops, cfg.entry().unwrap()) else {
        panic!("the end of the program is reachable");
    };
    assert_eq!(at_halt, [Flat::Exactly(8), Flat::Exactly(4)]);
}

#[test]
fn a_chain_of_blocks_needs_no_deep_stack() {
    let blocks = 50_000;
    let mut text = String::new();
    for i in 0..blocks {
        writeln!(text, "l{i}: JUMP l{}", i + 1).unwrap();
    }
    writeln!(text, "l{blocks}: HALT").unwrap();
    let (_, ops, cfg) = lower(&text, &InstructionSet::standard());
    assert_eq!(cfg.len(), blocks + 1);
    assert_eq!(cfg.reverse_postorder().len(), blocks + 1);
    assert_eq!(cfg.components(|_, _| true).len(), blocks + 1);
    let flow = Flow::new(&cfg, &ops);
    assert!(cfg.blocks().all(|(block, _)| flow.reaches(block)));
}

#[test]
fn components_follow_only_open_edges() {
    // ACC is 1 forever, so JGTZ always jumps back and HALT never runs.
    let (_, ops, cfg) = lower("LOAD =1\nloop: JGTZ loop\nHALT\n", &InstructionSet::standard());
    let flow = Flow::new(&cfg, &ops);
    let components = cfg.components(|from, to| flow.is_open(&cfg, from, to));
    let sizes: Vec<usize> = components.iter().map(Vec::len).collect();
    assert_eq!(sizes, [1, 1], "the entry, then the loop; HALT is not reached");
    let lp = components[1][0];
    assert!(flow.is_open(&cfg, lp, lp));
    assert!(!flow.halts_in(&cfg, lp));
}

#[test]
fn the_graph_draws_as_mermaid() {
    let (body, ops, cfg) = lower(
        "        LOAD =0
                 JZERO done
                 WRITE =1
                 JUMP done
         done:
        ",
        &InstructionSet::standard(),
    );
    let flow = Flow::new(&cfg, &ops);
    expect![[r#"
        flowchart TD
            b0["LOAD =0<br/>JZERO done"]
            b1["WRITE =1<br/>JUMP done"]:::unreachable
            b0 -- taken --> exit
            b0 -. otherwise .-> b1
            b1 -.-> exit
            exit([end of program])
            classDef unreachable stroke-dasharray: 4 3
    "#]]
    .assert_eq(&cfg.mermaid(&body, &flow).to_string());
}

#[test]
fn registers_are_known_before_each_instruction() {
    let (body, ops, cfg) =
        lower("LOAD =4\nSTORE 2\nREAD 3\nADD 2\nHALT\nWRITE 1\n", &InstructionSet::standard());
    let flow = Flow::new(&cfg, &ops);
    let before = |line: usize| {
        let id = body.instructions().nth(line).unwrap().0;
        let values = flow.registers_before(&cfg, &ops, id)?;
        Some(ops.registers().iter().map(|(slot, _)| values[slot]).collect::<Vec<_>>())
    };
    // Slots: the accumulator, R2, R3, R1.
    assert_eq!(before(0), Some(vec![Flat::Exactly(0); 4]));
    assert_eq!(
        before(3),
        Some(vec![Flat::Exactly(4), Flat::Exactly(4), Flat::Top, Flat::Exactly(0)])
    );
    assert_eq!(
        before(4),
        Some(vec![Flat::Exactly(8), Flat::Exactly(4), Flat::Top, Flat::Exactly(0)])
    );
    assert_eq!(before(5), None);
}
