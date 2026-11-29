use std::collections::HashSet;

use super::context;
use crate::analyzers::control_flow::ControlFlowAnalysis;
use crate::analyzers::data_flow::DataFlowAnalysis;
use crate::analyzers::instruction_validation::InstructionValidationAnalysis;
use crate::pass::AnalysisPass;

const LOOP: &str = "LOOP: LOAD =10\nADD =20\nSTORE 30\nJUMP LOOP\n";

#[test]
fn test_control_flow_analysis() {
    let (mut context, ids) = context(LOOP);

    // Run the control flow analysis
    let analysis = ControlFlowAnalysis;
    let result = analysis.run(&mut context).unwrap();

    // Check that the graph has nodes for all instructions
    let node_indices = result.node_indices();
    assert_eq!(node_indices.len(), 4);

    // Check that the nodes have the correct instruction IDs
    let mut found_instrs = HashSet::new();
    for node_idx in node_indices {
        if let Some(instr_id) = result.get_node(node_idx).instruction_id {
            found_instrs.insert(instr_id);
        }
    }

    assert_eq!(found_instrs, ids.iter().copied().collect());

    // Check that there's a path from JUMP to LOAD (the label target)
    let jump_node_idx = result.get_node_by_instruction(ids[3]).unwrap();
    let load_node_idx = result.get_node_by_instruction(ids[0]).unwrap();

    assert!(result.has_path(jump_node_idx, load_node_idx));
}

#[test]
fn test_data_flow_analysis() {
    // Create a new context with the test body
    let (mut context, _) = context(LOOP);

    // Run the control flow analysis first (dependency)
    let cf_analysis = ControlFlowAnalysis;
    let cf_result = cf_analysis.run(&mut context).unwrap();

    // Store the result in the context
    context.store_result::<ControlFlowAnalysis>(cf_result);

    // Run the data flow analysis
    let analysis = DataFlowAnalysis;
    let result = analysis.run(&mut context).unwrap();

    // Check that the graph has nodes for all instructions
    assert!(result.node_count() > 0);

    // Check that there are no uninitialized reads
    let uninitialized = result.find_uninitialized_reads();
    assert!(uninitialized.is_empty());
}

#[test]
fn test_instruction_validation() {
    let (mut valid, _) = context(LOOP);
    InstructionValidationAnalysis.run(&mut valid).unwrap();
    assert!(!valid.has_errors());

    let (mut invalid, _) = context("INVALID\n");
    InstructionValidationAnalysis.run(&mut invalid).unwrap();
    assert!(invalid.has_errors());
}

#[test]
fn a_conditional_jump_to_the_end_falls_through() {
    let (mut context, ids) = context("LOAD =0\nJZERO done\nWRITE =1\ndone:\n");
    let cfg = ControlFlowAnalysis.run(&mut context).unwrap();
    let write = cfg.get_node_by_instruction(ids[2]).unwrap();
    assert!(!cfg.find_unreachable_nodes().contains(&write));
    assert!(!context.diagnostics().iter().any(|it| it.message == "Unreachable code"));
}
