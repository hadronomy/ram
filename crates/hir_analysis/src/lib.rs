//! Semantic analysis for RAM HIR
//!
//! This crate provides semantic analysis capabilities for the RAM High-level
//! Intermediate Representation (HIR). It includes type checking, control flow
//! analysis, data flow analysis, and other semantic validations.
//!
//! The main components of this crate are:
//!
//! * [`AnalysisContext`] - Stores and provides access to analysis results.
//! * [`AnalysisPass`] - Trait for implementing analysis passes.
//! * [`AnalysisPipeline`] - Manages the registration and execution of analysis passes.
//! * [`AnalysisError`] - Error types for the HIR analysis.
//!
//! # Example
//!
//! ```rust
//! use hir_analysis::{AnalysisPipeline, AnalysisPass, AnalysisContext, AnalysisError};
//! use std::sync::Arc;
//! use std::any::TypeId;
//! use miette::Diagnostic;
//!
//! // Define an analysis pass
//! #[derive(Default)]
//! struct MyPass;
//!
//! impl AnalysisPass for MyPass {
//!     type Output = Vec<String>;
//!
//!     fn name(&self) -> &'static str {
//!         "MyPass"
//!     }
//!
//!     fn dependencies(&self) -> Vec<TypeId> {
//!         vec![]
//!     }
//!
//!     fn run(&self, ctx: &mut AnalysisContext) -> Result<Self::Output, Box<dyn Diagnostic>> {
//!         // Perform analysis
//!         Ok(vec!["result".to_string()])
//!     }
//! }
//!
//! let mut pipeline = AnalysisPipeline::new();
//! pipeline.register::<MyPass>().unwrap();
//!
//! let (body, source_map) = hir::lower(ram_syntax::parse("HALT\n").tree());
//! let context = pipeline.analyze(Arc::new(body), Arc::new(source_map)).unwrap();
//! assert_eq!(*context.get_result::<MyPass>().unwrap(), ["result"]);
//! ```

pub mod analyzers;
pub mod cfg;
pub mod context;
pub mod dataflow;
pub mod error;
pub mod export;
pub mod flow;
pub mod lattice;
pub mod ops;
pub mod pass;
pub mod pipeline;

// Re-export main components
pub use analyzers::constant_propagation::{
    BranchTaken, ConstantPropagationAnalysis, ConstantPropagationResult,
};
pub use analyzers::control_flow::{ControlFlowAnalysis, ControlFlowGraph};
pub use analyzers::control_flow_optimizer::{ControlFlowOptimizer, OptimizedControlFlowGraph};
pub use analyzers::data_flow::{DataFlowAnalysis, DataFlowGraph};
pub use analyzers::instruction_validation::InstructionValidationAnalysis;
pub use context::AnalysisContext;
pub use error::AnalysisError;
pub use export::{ExportFormat, ExportOptions};
pub use pass::AnalysisPass;
pub use pipeline::AnalysisPipeline;

#[cfg(test)]
mod tests;
