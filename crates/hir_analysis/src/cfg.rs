//! The control flow graph: basic blocks and the edges between them.
//!
//! A block is a run of instructions that only the first one is entered at and
//! only the last one leaves from. What leaves is a [`Terminator`], so edges are
//! data that a `match` must handle, including the jump to the end of the
//! program, which has no block of its own.
//!
//! Every walk here keeps its own stack. A long program is a long chain of
//! blocks, and recursion on it could overflow the stack of a language server
//! thread.

use std::fmt;
use std::ops::Index;

use fixedbitset::FixedBitSet;
use hir::{Body, Instruction, InstructionId};
use la_arena::{Arena, Idx, IdxRange};

use crate::flow::Flow;
use crate::lattice::{idx, index};
use crate::ops::{Cond, Op, Ops};

pub type BlockId = Idx<Block>;

/// Where an edge goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Block(BlockId),
    /// Past the last instruction. The run ends there without a fault.
    End,
}

/// How control leaves a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Terminator {
    /// `HALT`.
    Halt,
    /// A `JUMP`, or the next instruction.
    Goto(Target),
    /// `JGTZ` or `JZERO`: `taken` when the condition holds, `otherwise` when
    /// it does not.
    Branch { cond: Cond, taken: Target, otherwise: Target },
}

impl Terminator {
    /// The targets that can run when the condition is known to hold or not,
    /// or all of them when `decided` is `None`.
    pub fn targets(self, decided: Option<bool>) -> impl Iterator<Item = Target> {
        let [first, second] = match self {
            Self::Halt => [None, None],
            Self::Goto(to) => [Some(to), None],
            Self::Branch { taken, otherwise, .. } => match decided {
                None => [Some(taken), Some(otherwise)],
                Some(true) => [Some(taken), None],
                Some(false) => [Some(otherwise), None],
            },
        };
        [first, second].into_iter().flatten()
    }

    /// Whether the block can end the run without a fault.
    pub fn halts(self, decided: Option<bool>) -> bool {
        self == Self::Halt || self.targets(decided).any(|target| target == Target::End)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub instructions: IdxRange<Instruction>,
    pub terminator: Terminator,
}

/// The blocks of a body, with their edges and the order to visit them in.
#[derive(Debug, PartialEq, Eq)]
pub struct Cfg {
    blocks: Arena<Block>,
    /// Every block the first one reaches, each before its successors except
    /// along back edges.
    rpo: Vec<BlockId>,
    /// Predecessors as compressed sparse rows: block `b`'s are
    /// `predecessors[starts[b]..starts[b + 1]]`.
    starts: Vec<u32>,
    predecessors: Vec<BlockId>,
}

impl Cfg {
    pub fn new(ops: &Ops) -> Self {
        let ops: Vec<(InstructionId, Op)> = ops.iter().collect();
        let len = ops.len();
        let position = |id: InstructionId| index(id);

        // A block starts at the first instruction, at each jump target, and
        // after each instruction that does not simply fall through.
        let mut leaders = FixedBitSet::with_capacity(len + 1);
        leaders.insert(0);
        for (i, &(_, op)) in ops.iter().enumerate() {
            match op {
                Op::Jump { to, .. } => {
                    leaders.insert(to.map_or(len, position));
                    leaders.insert(i + 1);
                }
                Op::Halt => leaders.insert(i + 1),
                _ => {}
            }
        }
        let starts: Vec<usize> = leaders.ones().filter(|&i| i < len).collect();
        let block_at = |i: usize| match starts.binary_search(&i) {
            Ok(block) => Target::Block(idx(block)),
            Err(_) => Target::End,
        };
        let target = |to: Option<InstructionId>| to.map_or(Target::End, |to| block_at(index(to)));

        let mut blocks = Arena::with_capacity(starts.len());
        for (b, &start) in starts.iter().enumerate() {
            let end = starts.get(b + 1).copied().unwrap_or(len);
            let next = block_at(end);
            let terminator = match ops[end - 1].1 {
                Op::Halt => Terminator::Halt,
                Op::Jump { when: None, to } => Terminator::Goto(target(to)),
                Op::Jump { when: Some(cond), to } => {
                    Terminator::Branch { cond, taken: target(to), otherwise: next }
                }
                _ => Terminator::Goto(next),
            };
            let instructions = IdxRange::new(idx(start)..idx(end));
            blocks.alloc(Block { instructions, terminator });
        }

        let rpo = reverse_postorder(&blocks);
        let (starts, predecessors) = predecessors(&blocks);
        Self { blocks, rpo, starts, predecessors }
    }

    /// The block the run starts in. `None` for a program with no
    /// instructions.
    pub fn entry(&self) -> Option<BlockId> {
        self.blocks.iter().next().map(|(id, _)| id)
    }

    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// The blocks in source order.
    pub fn blocks(
        &self,
    ) -> impl ExactSizeIterator<Item = (BlockId, &Block)> + DoubleEndedIterator + use<'_> {
        self.blocks.iter()
    }

    /// The blocks control can go to from `block`, whatever the conditions.
    pub fn successors(&self, block: BlockId) -> impl Iterator<Item = BlockId> + use<> {
        blocks(self.blocks[block].terminator.targets(None))
    }

    pub fn predecessors(&self, block: BlockId) -> &[BlockId] {
        let b = index(block);
        &self.predecessors[self.starts[b] as usize..self.starts[b + 1] as usize]
    }

    /// Every block the entry reaches, each before its successors except along
    /// back edges.
    pub fn reverse_postorder(&self) -> &[BlockId] {
        &self.rpo
    }

    /// The block that holds an instruction.
    pub fn block_of(&self, instruction: InstructionId) -> BlockId {
        let all = IdxRange::new(idx(0)..idx(self.len()));
        let after =
            self.blocks[all].partition_point(|block| block.instructions.start() <= instruction);
        idx(after - 1)
    }

    /// The strongly connected components of the subgraph whose edges `open`
    /// allows, from the entry, sources first. This is Kosaraju's algorithm:
    /// a postorder along the edges, then a walk back along them in reverse
    /// postorder, which the predecessor rows make cheap.
    pub fn components(&self, open: impl Fn(BlockId, BlockId) -> bool) -> Vec<Vec<BlockId>> {
        let mut seen = FixedBitSet::with_capacity(self.len());
        let mut postorder = Vec::with_capacity(self.len());
        let mut stack: Vec<(BlockId, bool)> =
            self.entry().map(|entry| (entry, false)).into_iter().collect();
        while let Some((block, done)) = stack.pop() {
            if done {
                postorder.push(block);
            } else if !seen.put(index(block)) {
                stack.push((block, true));
                stack.extend(
                    self.successors(block).filter(|&to| open(block, to)).map(|to| (to, false)),
                );
            }
        }

        let mut placed = FixedBitSet::with_capacity(self.len());
        let mut components = Vec::new();
        for &root in postorder.iter().rev() {
            if placed.put(index(root)) {
                continue;
            }
            let mut component = vec![root];
            let mut todo = vec![root];
            while let Some(block) = todo.pop() {
                for &from in self.predecessors(block) {
                    if seen.contains(index(from)) && open(from, block) && !placed.put(index(from)) {
                        component.push(from);
                        todo.push(from);
                    }
                }
            }
            components.push(component);
        }
        components
    }
}

impl Cfg {
    /// The graph as a Mermaid flowchart: a node per block with its
    /// instructions, and dashed lines for the blocks and edges no run takes.
    pub fn mermaid<'a>(&'a self, body: &'a Body, flow: &'a Flow) -> impl fmt::Display + use<'a> {
        let node = |target: Target| match target {
            Target::Block(block) => format!("b{}", index(block)),
            // `end` is a Mermaid keyword.
            Target::End => "exit".to_owned(),
        };
        fmt::from_fn(move |f| {
            writeln!(f, "flowchart TD")?;
            for (block, data) in self.blocks() {
                let text: Vec<String> = data
                    .instructions
                    .clone()
                    .map(|id| body.display_instruction(id).to_string().replace('"', "#quot;"))
                    .collect();
                let class = if flow.reaches(block) { "" } else { ":::unreachable" };
                writeln!(
                    f,
                    "    {}[\"{}\"]{class}",
                    node(Target::Block(block)),
                    text.join("<br/>")
                )?;
            }
            let mut ends = false;
            for (block, data) in self.blocks() {
                let edges = match data.terminator {
                    Terminator::Halt => [None, None],
                    Terminator::Goto(to) => [Some((to, "")), None],
                    Terminator::Branch { taken, otherwise, .. } => {
                        [Some((taken, "taken")), Some((otherwise, "otherwise"))]
                    }
                };
                for (to, label) in edges.into_iter().flatten() {
                    let runs = flow.targets(self, block).any(|target| target == to);
                    let arrow = match (runs, label) {
                        (true, "") => "-->".to_owned(),
                        (true, label) => format!("-- {label} -->"),
                        (false, "") => "-.->".to_owned(),
                        (false, label) => format!("-. {label} .->"),
                    };
                    writeln!(f, "    {} {arrow} {}", node(Target::Block(block)), node(to))?;
                    ends |= to == Target::End;
                }
            }
            if ends {
                writeln!(f, "    exit([end of program])")?;
            }
            writeln!(f, "    classDef unreachable stroke-dasharray: 4 3")
        })
    }
}

impl Index<BlockId> for Cfg {
    type Output = Block;

    fn index(&self, block: BlockId) -> &Block {
        &self.blocks[block]
    }
}

/// The blocks among `targets`, without the end of the program.
pub(crate) fn blocks(targets: impl Iterator<Item = Target>) -> impl Iterator<Item = BlockId> {
    targets.filter_map(|target| match target {
        Target::Block(block) => Some(block),
        Target::End => None,
    })
}

fn reverse_postorder(blocks: &Arena<Block>) -> Vec<BlockId> {
    enum Event {
        Enter(BlockId),
        Exit(BlockId),
    }
    let mut seen = FixedBitSet::with_capacity(blocks.len());
    let mut postorder = Vec::with_capacity(blocks.len());
    let mut stack: Vec<Event> =
        blocks.iter().next().map(|(id, _)| Event::Enter(id)).into_iter().collect();
    while let Some(event) = stack.pop() {
        match event {
            Event::Enter(block) => {
                if seen.put(index(block)) {
                    continue;
                }
                stack.push(Event::Exit(block));
                stack
                    .extend(self::blocks(blocks[block].terminator.targets(None)).map(Event::Enter));
            }
            Event::Exit(block) => postorder.push(block),
        }
    }
    postorder.reverse();
    postorder
}

fn predecessors(blocks: &Arena<Block>) -> (Vec<u32>, Vec<BlockId>) {
    let successors = |block: &Block| self::blocks(block.terminator.targets(None));
    let mut starts = vec![0u32; blocks.len() + 1];
    for block in blocks.values() {
        for to in successors(block) {
            starts[index(to) + 1] += 1;
        }
    }
    for i in 1..starts.len() {
        starts[i] += starts[i - 1];
    }
    let mut next = starts.clone();
    let mut predecessors = vec![idx(0); starts[blocks.len()] as usize];
    for (from, block) in blocks.iter() {
        for to in successors(block) {
            predecessors[next[index(to)] as usize] = from;
            next[index(to)] += 1;
        }
    }
    (starts, predecessors)
}
