//! Requests ram adds to the protocol.

use lsp_types as lsp;

/// `ram/controlFlowGraph`: the document's control flow graph, as a Mermaid
/// flowchart for the editor to draw.
#[derive(Debug)]
pub enum ControlFlowGraph {}

impl lsp::Request for ControlFlowGraph {
    const METHOD: lsp::LspRequestMethod<'static> =
        lsp::LspRequestMethod::Custom("ram/controlFlowGraph");
    const MESSAGE_DIRECTION: lsp::MessageDirection = lsp::MessageDirection::ClientToServer;
    type Params = lsp::TextDocumentIdentifier;
    type Result = String;
}
