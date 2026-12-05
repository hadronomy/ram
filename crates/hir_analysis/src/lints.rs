//! What the checks find, with instruction ids instead of ranges.
//!
//! A [`Lint`] names the instructions it is about. Ranges come from the source
//! map at the last step, so the lints of a body stay equal when code only
//! moves, and salsa reuses them.

use hir::{Body, BodySourceMap, InstructionId, Name};
use ram_core::{FaultKind, Mnemonic, OperandError, Register};
use ram_syntax::TextRange;

use crate::cfg::{BlockId, Cfg};
use crate::dataflow::solve;
use crate::flow::Flow;
use crate::lattice::{Reachable, index};
use crate::ops::{Accepted, Invalid, Op, Ops, Place};
use crate::registers::{Liveness, Written};

/// One finding of the checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lint {
    pub kind: LintKind,
    pub at: Anchor,
}

/// The instructions a lint is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    Instruction(InstructionId),
    /// A run of instructions in source order, both ends included.
    Run {
        first: InstructionId,
        last: InstructionId,
    },
}

impl Anchor {
    fn first(self) -> InstructionId {
        match self {
            Self::Instruction(id) | Self::Run { first: id, .. } => id,
        }
    }
}

impl Lint {
    /// Where the lint is in the text.
    pub fn range(&self, source_map: &BodySourceMap) -> TextRange {
        match self.at {
            Anchor::Instruction(id) => source_map[id].range(),
            Anchor::Run { first, last } => {
                source_map[first].range().cover(source_map[last].range())
            }
        }
    }
}

/// What a lint found. Each variant's message is on the variant, and its
/// code, level and help text are in the `match` arms below.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LintKind {
    #[error("unknown instruction `{name}`")]
    UnknownInstruction { name: Name },

    #[error("{error}")]
    WrongOperand { error: OperandError, accepted: Accepted },

    #[error("unreachable code")]
    Unreachable,

    #[error("this {mnemonic} always jumps")]
    JumpAlwaysTaken { mnemonic: Mnemonic, acc: i64 },

    #[error("this {mnemonic} never jumps")]
    JumpNeverTaken { mnemonic: Mnemonic, acc: i64 },

    #[error("this loop never reaches HALT")]
    EndlessLoop,

    #[error("{} is read before any instruction writes it", name(*.register))]
    ReadBeforeWrite { register: Register },

    #[error("the value stored in {} is never read", name(*.register))]
    DeadStore { register: Register },

    #[error("this {mnemonic} always divides by zero")]
    AlwaysDividesByZero { mnemonic: Mnemonic },

    #[error("this {mnemonic} always overflows")]
    AlwaysOverflows { mnemonic: Mnemonic },
}

/// How serious a lint is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// The program cannot compile.
    Error,
    /// The program compiles, but a run goes wrong or does needless work.
    Warning,
    /// A fact about the program that may surprise its author.
    Advice,
}

impl LintKind {
    /// A stable name for the lint, such as `ram::lint::dead_store`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownInstruction { .. } => "ram::lint::unknown_instruction",
            Self::WrongOperand { .. } => "ram::lint::wrong_operand",
            Self::Unreachable => "ram::lint::unreachable",
            Self::JumpAlwaysTaken { .. } => "ram::lint::jump_always_taken",
            Self::JumpNeverTaken { .. } => "ram::lint::jump_never_taken",
            Self::EndlessLoop => "ram::lint::endless_loop",
            Self::ReadBeforeWrite { .. } => "ram::lint::read_before_write",
            Self::DeadStore { .. } => "ram::lint::dead_store",
            Self::AlwaysDividesByZero { .. } => "ram::lint::always_divides_by_zero",
            Self::AlwaysOverflows { .. } => "ram::lint::always_overflows",
        }
    }

    pub fn level(&self) -> Level {
        match self {
            Self::UnknownInstruction { .. } | Self::WrongOperand { .. } => Level::Error,
            Self::Unreachable
            | Self::EndlessLoop
            | Self::ReadBeforeWrite { .. }
            | Self::AlwaysDividesByZero { .. }
            | Self::AlwaysOverflows { .. } => Level::Warning,
            Self::JumpAlwaysTaken { .. } | Self::JumpNeverTaken { .. } | Self::DeadStore { .. } => {
                Level::Advice
            }
        }
    }

    /// What the lint means for the program, or what to do about it.
    pub fn help(&self) -> String {
        match self {
            Self::UnknownInstruction { .. } => {
                "use one of the instructions the language defines".to_owned()
            }
            Self::WrongOperand { accepted, .. } => accepted.to_string(),
            Self::Unreachable => "no run of the program reaches these instructions".to_owned(),
            Self::JumpAlwaysTaken { acc, .. } | Self::JumpNeverTaken { acc, .. } => {
                format!("the accumulator always holds {acc} here")
            }
            Self::EndlessLoop => "no path out of the loop reaches HALT or the end of the \
                program, so only a fault can stop the run"
                .to_owned(),
            Self::ReadBeforeWrite { .. } => {
                "every register starts at 0, so this reads 0".to_owned()
            }
            Self::DeadStore { .. } => "every path writes the register again, or stops, \
                before anything reads it"
                .to_owned(),
            Self::AlwaysDividesByZero { .. } => {
                "every run that gets here stops with a fault".to_owned()
            }
            Self::AlwaysOverflows { .. } => "the result does not fit in a 64-bit integer, so \
                every run that gets here stops with a fault"
                .to_owned(),
        }
    }
}

/// How messages name a register.
fn name(register: Register) -> String {
    if register == Register::ACC { "the accumulator".to_owned() } else { register.to_string() }
}

/// Every lint of a body, in source order.
pub fn lints(body: &Body, ops: &Ops, cfg: &Cfg, flow: &Flow) -> Vec<Lint> {
    let mut lints = Vec::new();
    // Together the checks take a few milliseconds on a large file, so look
    // for a waiting write between them too. The two that solve a dataflow
    // problem also look inside the solver.
    invalid(body, ops, &mut lints);
    unreachable(cfg, flow, &mut lints);
    decided_jumps(ops, cfg, flow, &mut lints);
    base_db::checkpoint();
    endless_loops(cfg, flow, &mut lints);
    base_db::checkpoint();
    reads_before_writes(ops, cfg, flow, &mut lints);
    dead_stores(ops, cfg, flow, &mut lints);
    base_db::checkpoint();
    faults(ops, flow, &mut lints);
    // Stable, so at one instruction the order above holds.
    lints.sort_by_key(|lint| index(lint.at.first()));
    lints
}

fn invalid(body: &Body, ops: &Ops, lints: &mut Vec<Lint>) {
    for (id, op) in ops.iter() {
        let kind = match op {
            Op::Invalid(Invalid::Unknown) => {
                LintKind::UnknownInstruction { name: body[id].mnemonic.clone() }
            }
            Op::Invalid(Invalid::Operand { error, accepted }) => {
                LintKind::WrongOperand { error, accepted }
            }
            // A broken operand was reported by lowering or the parser.
            _ => continue,
        };
        lints.push(Lint { kind, at: Anchor::Instruction(id) });
    }
}

/// One lint for each run of instructions that no run of the program
/// reaches: the blocks no run enters, and the rest of a block after an
/// instruction that always faults.
fn unreachable(cfg: &Cfg, flow: &Flow, lints: &mut Vec<Lint>) {
    // Faults come in source order, like the blocks, so one pass finds the
    // first fault of each block.
    let mut faults = flow.faults().iter().map(|&(id, _)| id).peekable();
    let mut dead = Vec::new();
    for (block, data) in cfg.blocks() {
        let end = data.instructions.end();
        let fault = faults.next_if(|&fault| fault < end);
        while faults.next_if(|&fault| fault < end).is_some() {}
        let reached = flow.reaches(block);
        dead.extend(
            data.instructions.clone().map(|id| !reached || fault.is_some_and(|fault| id > fault)),
        );
    }
    let mut run: Option<(InstructionId, InstructionId)> = None;
    for (i, dead) in dead.into_iter().enumerate() {
        let id = crate::lattice::idx(i);
        match (dead, run) {
            (true, None) => run = Some((id, id)),
            (true, Some((first, _))) => run = Some((first, id)),
            (false, Some((first, last))) => {
                lints.push(Lint { kind: LintKind::Unreachable, at: Anchor::Run { first, last } });
                run = None;
            }
            (false, None) => {}
        }
    }
    if let Some((first, last)) = run {
        lints.push(Lint { kind: LintKind::Unreachable, at: Anchor::Run { first, last } });
    }
}

/// Conditional jumps that always go one way.
fn decided_jumps(ops: &Ops, cfg: &Cfg, flow: &Flow, lints: &mut Vec<Lint>) {
    for (block, data) in cfg.blocks() {
        let Some(decision) = flow.decision(block) else { continue };
        let jump = last(data);
        let Op::Jump { when: Some(cond), .. } = ops[jump] else { continue };
        let mnemonic = cond.mnemonic();
        let acc = decision.acc;
        let kind = if decision.taken {
            LintKind::JumpAlwaysTaken { mnemonic, acc }
        } else {
            LintKind::JumpNeverTaken { mnemonic, acc }
        };
        lints.push(Lint { kind, at: Anchor::Instruction(jump) });
    }
}

/// Loops that no run can leave: components of the open edges with a cycle,
/// no edge out, and no block that can end the run. The lint goes on the
/// block a run enters the loop at first.
fn endless_loops(cfg: &Cfg, flow: &Flow, lints: &mut Vec<Lint>) {
    let open = |from: BlockId, to: BlockId| flow.is_open(cfg, from, to);
    let mut member = vec![false; cfg.len()];
    let mut rank = vec![usize::MAX; cfg.len()];
    for (r, &block) in cfg.reverse_postorder().iter().enumerate() {
        rank[index(block)] = r;
    }
    for component in cfg.components(open) {
        component.iter().for_each(|&block| member[index(block)] = true);
        let cyclic = component.len() > 1 || open(component[0], component[0]);
        let trapped = component.iter().all(|&block| {
            !flow.halts_in(cfg, block)
                && cfg.successors(block).all(|to| !open(block, to) || member[index(to)])
        });
        if cyclic && trapped {
            let head = *component
                .iter()
                .min_by_key(|&&block| rank[index(block)])
                .expect("a component has a block");
            lints.push(Lint {
                kind: LintKind::EndlessLoop,
                at: Anchor::Instruction(cfg[head].instructions.start()),
            });
        }
        component.iter().for_each(|&block| member[index(block)] = false);
    }
}

/// The first read of each register that no path has written yet.
fn reads_before_writes(ops: &Ops, cfg: &Cfg, flow: &Flow, lints: &mut Vec<Lint>) {
    let written = Written::new(ops, flow);
    let results = solve(&written, cfg, ops);
    let mut reported = vec![false; ops.registers().len()];
    results.visit(&written, cfg, ops, |id, before| {
        let Reachable::Yes(before) = before else { return };
        for slot in ops[id].reads() {
            if !before.contains(slot) && !std::mem::replace(&mut reported[index(slot)], true) {
                let register = ops[slot];
                lints.push(Lint {
                    kind: LintKind::ReadBeforeWrite { register },
                    at: Anchor::Instruction(id),
                });
            }
        }
    });
}

/// Stores into a register that no later instruction reads.
fn dead_stores(ops: &Ops, cfg: &Cfg, flow: &Flow, lints: &mut Vec<Lint>) {
    let liveness = Liveness::new(ops);
    let results = solve(&liveness, cfg, ops);
    results.visit(&liveness, cfg, ops, |id, live_after| {
        if let Op::Store(Place::Register(slot)) = ops[id]
            && !live_after.contains(slot)
            && flow.reaches(cfg.block_of(id))
        {
            lints.push(Lint {
                kind: LintKind::DeadStore { register: ops[slot] },
                at: Anchor::Instruction(id),
            });
        }
    });
}

/// Arithmetic that faults on every run that reaches it.
fn faults(ops: &Ops, flow: &Flow, lints: &mut Vec<Lint>) {
    for &(id, fault) in flow.faults() {
        let Op::Arith(arith, _) = ops[id] else { continue };
        let mnemonic = arith.mnemonic();
        let kind = match fault {
            FaultKind::DivisionByZero => LintKind::AlwaysDividesByZero { mnemonic },
            FaultKind::Overflow => LintKind::AlwaysOverflows { mnemonic },
            // `Arith::apply` fails with these two only.
            _ => continue,
        };
        lints.push(Lint { kind, at: Anchor::Instruction(id) });
    }
}

fn last(block: &crate::cfg::Block) -> InstructionId {
    block.instructions.clone().next_back().expect("a block has an instruction")
}
