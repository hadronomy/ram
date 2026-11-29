//! Tests for the control flow optimizer

use super::context;
use crate::analyzers::constant_propagation::ConstantPropagationAnalysis;
use crate::analyzers::control_flow::ControlFlowAnalysis;
use crate::analyzers::control_flow_optimizer::ControlFlowOptimizer;
use crate::analyzers::data_flow::DataFlowAnalysis;
use crate::pass::AnalysisPass;

/// A conditional jump whose condition is always true, so `LOAD =20` and the
/// first `HALT` never run.
const CONSTANT_CONDITION: &str = "LOAD =10\nJGTZ loop\nLOAD =20\nHALT\nloop: LOAD =30\nHALT\n";

#[test]
fn test_control_flow_optimizer() {
    // Create a new context with the test body
    let (mut context, ids) = context(CONSTANT_CONDITION);

    // Run the control flow analysis first (dependency)
    let cf_analysis = ControlFlowAnalysis;
    let cf_result = cf_analysis.run(&mut context).unwrap();
    context.store_result::<ControlFlowAnalysis>(cf_result);

    // Run the data flow analysis (dependency for constant propagation)
    let df_analysis = DataFlowAnalysis;
    let df_result = df_analysis.run(&mut context).unwrap();
    context.store_result::<DataFlowAnalysis>(df_result);

    // Run the constant propagation analysis (dependency)
    let const_prop_analysis = ConstantPropagationAnalysis;
    let const_prop_result = const_prop_analysis.run(&mut context).unwrap();
    context.store_result::<ConstantPropagationAnalysis>(const_prop_result);

    // Run the control flow optimizer
    let optimizer = ControlFlowOptimizer;
    let result = optimizer.run(&mut context).unwrap();

    // Check that the optimizer identified the conditional jump
    assert!(!result.optimized_edges.is_empty());

    // Get the optimized CFG
    let optimized_cfg = result.cfg.lock().unwrap();

    // Check that the unreachable instructions are marked as such
    let unreachable = optimized_cfg.find_unreachable_nodes();
    assert!(!unreachable.is_empty());

    // Check that there's a path from the entry to the loop label
    let entry_node = optimized_cfg.entry_node().unwrap();
    let loop_instr_id = ids[4]; // The instruction with the loop label
    let loop_node = optimized_cfg.get_node_by_instruction(loop_instr_id).unwrap();

    assert!(optimized_cfg.has_path(entry_node, loop_node));

    // Check that there's no path to the unreachable instructions
    let unreachable_instr_id = ids[2]; // The LOAD =20 instruction
    let unreachable_node = optimized_cfg.get_node_by_instruction(unreachable_instr_id).unwrap();

    assert!(!optimized_cfg.has_path(entry_node, unreachable_node));
}
