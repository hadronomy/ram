use std::sync::Arc;

use base_db::input::FileId;
use hir::body::Body;
use hir::ids::DefId;
use hir_analysis::{AnalysisContext, AnalysisPipeline};
use hir_def::item_tree::ItemTree;
use ram_diagnostics::{Diagnostic, convert_errors};
use ram_syntax::Parse;

/// Create a parser for RAM assembly language.
///
/// This function returns a parser that can be used to parse RAM assembly code.
/// It returns a tuple containing:
/// - The parse result
/// - The lowered body
/// - The analysis pipeline
/// - The analysis context
/// - Any errors encountered during parsing or analysis
pub fn parser() -> impl FnOnce(&str) -> (Parse, Body, AnalysisPipeline, AnalysisContext, Vec<miette::Error>)
{
    |source| parse_program(source)
}

/// Parses, lowers and analyzes RAM assembly code.
pub fn parse_program(
    source: &str,
) -> (Parse, Body, AnalysisPipeline, AnalysisContext, Vec<miette::Error>) {
    let parse = ram_syntax::parse(source);
    let mut errors: Vec<Diagnostic> = parse.errors().iter().map(Diagnostic::from).collect();

    let file_id = FileId(0);
    let item_tree = ItemTree::lower(parse.tree(), file_id);
    let body = match hir::lower::lower_program(parse.tree(), DefId::default(), file_id, &item_tree)
    {
        Ok(body) => body,
        Err(error) => {
            let span = error.range().map_or(0..0, Into::into);
            errors.push(Diagnostic::error(error.to_string(), String::new(), span));
            Body::default()
        }
    };

    let mut pipeline = AnalysisPipeline::new();

    pipeline.register::<hir_analysis::analyzers::InstructionValidationAnalysis>().ok();
    pipeline.register::<hir_analysis::analyzers::ControlFlowAnalysis>().ok();
    pipeline.register::<hir_analysis::analyzers::DataFlowAnalysis>().ok();
    pipeline.register::<hir_analysis::analyzers::ConstantPropagationAnalysis>().ok();
    pipeline.register::<hir_analysis::analyzers::ControlFlowOptimizer>().ok();

    // Run the analysis pipeline
    let analysis_context = match pipeline.analyze(Arc::new(body.clone())) {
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
            AnalysisContext::from(Body::default())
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

    (parse, body, pipeline, analysis_context, miette_errors)
}
