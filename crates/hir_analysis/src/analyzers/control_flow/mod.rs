//! Control flow analysis for HIR
//!
//! This module provides control flow analysis for HIR bodies.
//! It builds a control flow graph (CFG) from a HIR body and provides
//! methods for analyzing the control flow.

use std::any::TypeId;
use std::collections::{HashMap, HashSet};

use hir::{Body, InstructionId};
use miette::Diagnostic;
use ram_core::Operand;

use crate::context::AnalysisContext;
use crate::pass::AnalysisPass;

mod graph;

pub use graph::{BasicBlock, ControlFlowGraph, EdgeKind, Node};

/// Control flow analysis pass
///
/// This pass analyzes the control flow of a HIR body and builds a control flow graph.
/// It also detects unreachable code and other control flow issues.
#[derive(Default)]
pub struct ControlFlowAnalysis;

impl AnalysisPass for ControlFlowAnalysis {
    type Output = ControlFlowGraph;

    fn name(&self) -> &'static str {
        "ControlFlowAnalysis"
    }

    fn dependencies(&self) -> Vec<TypeId> {
        vec![]
    }

    fn run(&self, ctx: &mut AnalysisContext) -> Result<Self::Output, Box<dyn Diagnostic>> {
        // Clone the body to avoid borrowing issues
        let body = ctx.body().clone();
        let mut cfg_builder = ControlFlowGraphBuilder::new(&body);
        let cfg = cfg_builder.build();

        // Check for unreachable code
        let unreachable_nodes = cfg.find_unreachable_nodes();

        // Arena order is program order, so an id's raw index is its position.
        let ids: Vec<InstructionId> = body.instructions().map(|(id, _)| id).collect();
        let mut unreachable_indices: Vec<usize> = unreachable_nodes
            .iter()
            .filter_map(|&node_idx| cfg.get_node(node_idx).instruction_id)
            .map(|id| u32::from(id.into_raw()) as usize)
            .collect();

        // Sort indices to group them by program order
        unreachable_indices.sort_unstable();

        // Group contiguous indices into ranges
        let mut unreachable_ranges: Vec<(usize, usize)> = Vec::new();

        for &idx in &unreachable_indices {
            match unreachable_ranges.last_mut() {
                // If the current index follows immediately after the end of the last range, extend it
                Some((_, end)) if *end + 1 == idx => {
                    *end = idx;
                }
                // Otherwise, start a new range
                _ => {
                    unreachable_ranges.push((idx, idx));
                }
            }
        }

        // Report one warning per contiguous block
        for (start_idx, end_idx) in unreachable_ranges {
            let start = ctx.get_instruction_span(ids[start_idx]);
            let end = ctx.get_instruction_span(ids[end_idx]);

            // Create a span that covers the entire block
            let full_span = start.start..end.end;

            ctx.warning(
                "Unreachable code",
                "This block of instructions will never be executed",
                Some(full_span),
            );
        }

        // Check for infinite loops
        let infinite_loops = cfg.find_infinite_loops();
        for loop_nodes in infinite_loops {
            let loop_instrs: Vec<_> = loop_nodes
                .iter()
                .filter_map(|&node_id| {
                    let node = cfg.get_node(node_id);
                    node.instruction_id
                })
                .collect();

            if !loop_instrs.is_empty() {
                // Use the first instruction in the loop for the warning
                let first_instr_id = loop_instrs[0];
                ctx.warning_at_instruction(
                    "Potential infinite loop detected".to_string(),
                    "This loop may not terminate".to_string(),
                    first_instr_id,
                );
            }
        }

        Ok(cfg)
    }
}

/// Builder for control flow graphs
struct ControlFlowGraphBuilder<'a> {
    /// The HIR body being analyzed
    body: &'a Body,
    /// The instructions in program order
    ids: Vec<InstructionId>,
    /// The control flow graph being built
    cfg: ControlFlowGraph,
    /// Map from instruction IDs to node indices
    instr_to_node: HashMap<InstructionId, petgraph::graph::NodeIndex>,
}

impl<'a> ControlFlowGraphBuilder<'a> {
    /// Create a new control flow graph builder
    fn new(body: &'a Body) -> Self {
        let ids = body.instructions().map(|(id, _)| id).collect();
        Self { body, ids, cfg: ControlFlowGraph::new(), instr_to_node: HashMap::new() }
    }

    /// Adds the edges of a jump. `target` is `None` for a jump to the end of
    /// the program, which has no node: the jump itself leaves the program.
    fn add_jump_edges(
        &mut self,
        node_id: petgraph::graph::NodeIndex,
        target: Option<InstructionId>,
        mnemonic: &str,
        instr_index: usize,
    ) {
        let conditional = matches!(mnemonic, "JGTZ" | "JZERO");
        if let Some(target) = target {
            let edge_kind =
                if conditional { EdgeKind::ConditionalTrue } else { EdgeKind::Unconditional };
            self.cfg.add_edge(node_id, self.instr_to_node[&target], edge_kind);
        }

        // For conditional jumps, also add a fallthrough edge
        if conditional && let Some(next) = self.ids.get(instr_index + 1) {
            let next_node_id = self.instr_to_node[next];
            self.cfg.add_edge(node_id, next_node_id, EdgeKind::ConditionalFalse);
        }
    }

    /// Build the control flow graph
    fn build(&mut self) -> ControlFlowGraph {
        // Create nodes for all instructions
        for &id in &self.ids {
            let node_id = self.cfg.add_node(Node::new(Some(id)));
            self.instr_to_node.insert(id, node_id);
        }

        // Create edges between nodes
        for i in 0..self.ids.len() {
            let id = self.ids[i];
            let instruction = &self.body[id];
            let node_id = self.instr_to_node[&id];
            let mnemonic = instruction.mnemonic.as_str();

            if matches!(mnemonic, "JUMP" | "JMP" | "JGTZ" | "JZERO") {
                if let Some(Ok(Operand::Label(label))) = instruction.operand {
                    self.add_jump_edges(node_id, self.body[label].target, mnemonic, i);
                }
            } else if mnemonic != "HALT"
                && let Some(next) = self.ids.get(i + 1)
            {
                // Add a fallthrough edge to the next instruction
                let next_node_id = self.instr_to_node[next];
                self.cfg.add_edge(node_id, next_node_id, EdgeKind::Unconditional);
            }
        }

        // Identify basic blocks
        self.identify_basic_blocks();

        self.cfg.clone()
    }

    /// Identify basic blocks in the control flow graph
    fn identify_basic_blocks(&mut self) {
        let mut current_block = Vec::new();
        let mut leaders: HashSet<InstructionId> = HashSet::new();

        // The first instruction is always a leader
        if let Some(&first) = self.ids.first() {
            leaders.insert(first);
        }

        for (i, &id) in self.ids.iter().enumerate() {
            let node_id = self.instr_to_node[&id];

            // If this node has incoming edges, it's a leader
            if !self.cfg.get_incoming_edges(node_id).is_empty() {
                leaders.insert(id);
            }

            // If this node has multiple outgoing edges, the next instruction is a leader
            if self.cfg.get_outgoing_edges(node_id).len() > 1
                && let Some(&next) = self.ids.get(i + 1)
            {
                leaders.insert(next);
            }
        }

        // Create basic blocks
        for id in &self.ids {
            let node_id = self.instr_to_node[id];

            if leaders.contains(id) && !current_block.is_empty() {
                let block = BasicBlock::new(std::mem::take(&mut current_block));
                self.cfg.add_basic_block(block);
            }
            current_block.push(node_id);
        }

        // Finish the last block
        if !current_block.is_empty() {
            let block = BasicBlock::new(current_block);
            self.cfg.add_basic_block(block);
        }
    }
}
