use std::sync::Arc;

use hir::{Body, BodySourceMap};
use hir_analysis::{AnalysisContext, AnalysisPipeline};
use ram_diagnostics::{Diagnostic, convert_errors};
use ram_syntax::Parse;

/// Everything `parse_program` finds out about a program.
pub struct Checked {
    pub parse: Parse,
    pub body: Arc<Body>,
    pub source_map: Arc<BodySourceMap>,
    pub pipeline: AnalysisPipeline,
    pub context: AnalysisContext,
    pub errors: Vec<miette::Error>,
}

/// Parses, lowers and analyzes RAM assembly code.
pub fn parse_program(source: &str) -> Checked {
    let parse = ram_syntax::parse(source);
    let mut errors: Vec<Diagnostic> = parse.errors().iter().map(Diagnostic::from).collect();

    let (body, source_map) = hir::lower(parse.tree());
    errors.extend(source_map.diagnostics().iter().map(Diagnostic::from));
    let (body, source_map) = (Arc::new(body), Arc::new(source_map));

    let mut pipeline = AnalysisPipeline::new();

    pipeline.register::<hir_analysis::analyzers::InstructionValidationAnalysis>().ok();
    pipeline.register::<hir_analysis::analyzers::ControlFlowAnalysis>().ok();
    pipeline.register::<hir_analysis::analyzers::DataFlowAnalysis>().ok();
    pipeline.register::<hir_analysis::analyzers::ConstantPropagationAnalysis>().ok();
    pipeline.register::<hir_analysis::analyzers::ControlFlowOptimizer>().ok();

    // Run the analysis pipeline
    let analysis_context = match pipeline.analyze(Arc::clone(&body), Arc::clone(&source_map)) {
        Ok(context) => {
            // Add any diagnostics from the analysis to our errors
            errors.extend(context.diagnostics().clone());
            context
        }
        Err(err) => {
            // If analysis fails, add a diagnostic about it
            let span = parse.syntax().text_range().into();
            errors.push(Diagnostic::error(
                format!("Analysis failed: {}", err),
                "Check your program for semantic errors".to_string(),
                span,
            ));
            // Create an empty context since analysis failed
            AnalysisContext::new(Arc::default(), Arc::default())
        }
    };

    // Convert the errors into miette errors
    let miette_errors = if errors.is_empty() {
        // No errors, return an empty vector
        Vec::new()
    } else {
        // Convert the errors to miette errors
        let parser_error = convert_errors(source, errors);
        vec![miette::Error::new(parser_error)]
    };

    Checked { parse, body, source_map, pipeline, context: analysis_context, errors: miette_errors }
}
