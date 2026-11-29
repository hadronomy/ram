use std::sync::Arc;

use dashmap::DashMap;
use hir::body::Body;
use hir_analysis::analyzers::constant_propagation::ConstantPropagationAnalysis;
use hir_analysis::analyzers::control_flow_optimizer::ControlFlowOptimizer;
use hir_analysis::{
    AnalysisPipeline, ControlFlowAnalysis, DataFlowAnalysis, InstructionValidationAnalysis,
};
use ram_diagnostics::DiagnosticCollection;
use ram_syntax::{Parse, ast};
use tower_lsp_server::ls_types::Uri;

/// A file ID for the LSP database
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileId(pub u32);

/// LSP database for the RAM language server
#[derive(Debug, Default)]
pub struct LspDatabase {
    /// Map from FileId to file content
    files: DashMap<FileId, String>,
    /// Map from URL to FileId
    uri_to_file: DashMap<Uri, FileId>,
    /// Map from FileId to URL
    file_to_uri: DashMap<FileId, Uri>,
    /// Map from FileId to diagnostics
    diagnostics: DashMap<FileId, DiagnosticCollection>,
    /// Map from FileId to its parse
    parses: DashMap<FileId, Parse>,
}

#[allow(dead_code)]
impl LspDatabase {
    /// Create a new LSP database
    pub fn new() -> Self {
        Self::default()
    }

    /// Get the file ID for a URL
    pub fn file_id_for_uri(&self, uri: &Uri) -> Option<FileId> {
        self.uri_to_file.get(uri).map(|id| *id)
    }

    /// Get the URL for a file ID
    pub fn uri_for_file_id(&self, file_id: FileId) -> Option<Uri> {
        self.file_to_uri.get(&file_id).map(|uri| uri.clone())
    }

    /// Get the text of a file
    pub fn file_text(&self, file_id: FileId) -> Option<String> {
        self.files.get(&file_id).map(|text| text.clone())
    }

    /// Add or update a file in the database
    pub fn add_file(&mut self, uri: Uri, text: &str) -> FileId {
        // Check if we already have this file
        if let Some(file_id) = self.file_id_for_uri(&uri) {
            // Update the file text
            self.files.insert(file_id, text.to_string());
            // Update the syntax tree and diagnostics
            self.update_file_analysis(file_id, text);
            file_id
        } else {
            // Create a new file ID
            let file_id = FileId(self.uri_to_file.len() as u32);

            // Add the file to the database
            self.files.insert(file_id, text.to_string());

            // Add the URL mappings
            self.uri_to_file.insert(uri.clone(), file_id);
            self.file_to_uri.insert(file_id, uri);

            // Update the syntax tree and diagnostics
            self.update_file_analysis(file_id, text);

            file_id
        }
    }

    /// Remove a file from the database
    pub fn remove_file(&mut self, uri: &Uri) {
        if let Some(file_id) = self.file_id_for_uri(uri) {
            self.files.remove(&file_id);
            self.uri_to_file.remove(uri);
            self.file_to_uri.remove(&file_id);
            self.diagnostics.remove(&file_id);
            self.parses.remove(&file_id);
        }
    }

    /// Update the syntax tree and diagnostics for a file
    fn update_file_analysis(&mut self, file_id: FileId, text: &str) {
        let parse = ram_syntax::parse(text);
        let mut diagnostic_collection = DiagnosticCollection::new();
        for error in parse.errors() {
            diagnostic_collection.add(error.into());
        }

        // Semantic analysis only runs on text without syntax errors.
        if !diagnostic_collection.has_errors() {
            let body = Self::lower(parse.tree());
            let mut pipeline = AnalysisPipeline::new();
            pipeline.register::<InstructionValidationAnalysis>().ok();
            pipeline.register::<ControlFlowAnalysis>().ok();
            pipeline.register::<DataFlowAnalysis>().ok();
            pipeline.register::<ConstantPropagationAnalysis>().ok();
            pipeline.register::<ControlFlowOptimizer>().ok();
            if let Ok(context) = pipeline.analyze(Arc::new(body)) {
                diagnostic_collection.extend(context.diagnostics().clone());
            }
        }

        self.parses.insert(file_id, parse);
        self.diagnostics.insert(file_id, diagnostic_collection);
    }

    /// Lowers a file to a HIR body, or to an empty one if lowering fails.
    fn lower(file: ast::SourceFile<'_>) -> Body {
        let file_id = base_db::input::FileId(0);
        let def_id = hir::ids::DefId { file_id, local_id: hir::ids::LocalDefId(0) };
        let item_tree = hir_def::item_tree::ItemTree::lower(file, file_id);
        hir::lower::lower_program(file, def_id, file_id, &item_tree).unwrap_or_else(|error| {
            tracing::error!("Failed to lower program to HIR: {error:?}");
            Body::default()
        })
    }

    /// Get the diagnostics for a file
    pub fn diagnostics_for_file(&self, file_id: FileId) -> Option<DiagnosticCollection> {
        self.diagnostics.get(&file_id).map(|d| d.clone())
    }

    /// The parse of a file. Cloning a `Parse` is cheap.
    pub fn parse_for_file(&self, file_id: FileId) -> Option<Parse> {
        self.parses.get(&file_id).map(|parse| parse.clone())
    }
}
