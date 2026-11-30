//! Tests for the HIR analysis

use std::sync::Arc;

use hir::InstructionId;

use crate::context::AnalysisContext;

pub mod analyzers;
pub mod control_flow_optimizer;
pub mod diagnostics;
mod flow;
pub mod pipeline;

/// A context for the body of `text`, and its instructions in program order.
fn context(text: &str) -> (AnalysisContext, Vec<InstructionId>) {
    let (body, source_map) = hir::lower(ram_syntax::parse(text).tree());
    let ids = body.instructions().map(|(id, _)| id).collect();
    (AnalysisContext::new(Arc::new(body), Arc::new(source_map)), ids)
}
