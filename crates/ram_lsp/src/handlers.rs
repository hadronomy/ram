//! What the server does for each request and notification.
//!
//! A request handler converts the protocol in, asks `ram_ide`, and converts
//! the answer out. It runs on a worker with a snapshot. A notification
//! handler changes the state, on the main loop.
#![expect(
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps,
    reason = "every handler has the signature its dispatcher takes"
)]

use lsp_server::RequestId;
use lsp_types::{self as lsp, Uri};
use ram_ide::ReferenceKind;

use crate::error::Result;
use crate::loader::Loaded;
use crate::state::{Priority, Snapshot, State, Task};
use crate::{from_proto, to_proto};

pub(crate) fn did_open(
    state: &mut State<'_>,
    params: lsp::DidOpenTextDocumentParams,
) -> Result<()> {
    let document = params.text_document;
    state.open(document.uri, document.version, document.text);
    publish_diagnostics(state);
    Ok(())
}

pub(crate) fn did_change(
    state: &mut State<'_>,
    params: lsp::DidChangeTextDocumentParams,
) -> Result<()> {
    let document = params.text_document;
    let uri = document.text_document_identifier.uri;
    state.change(&uri, document.version, params.content_changes)?;
    publish_diagnostics(state);
    Ok(())
}

pub(crate) fn did_close(
    state: &mut State<'_>,
    params: lsp::DidCloseTextDocumentParams,
) -> Result<()> {
    let uri = params.text_document.uri;
    state.close(&uri);
    // The editor keeps the last diagnostics it got until it gets new ones.
    state.notify::<lsp::PublishDiagnosticsNotification>(lsp::PublishDiagnosticsParams {
        uri,
        version: None,
        diagnostics: Vec::new(),
    });
    publish_diagnostics(state);
    Ok(())
}

pub(crate) fn did_change_watched_files(
    state: &mut State<'_>,
    params: lsp::DidChangeWatchedFilesParams,
) -> Result<()> {
    state.files_changed(&params.changes);
    Ok(())
}

/// Applies what the loader read, then checks the open documents again: a
/// file that is not open can still change what an open one reports.
pub(crate) fn loaded(state: &mut State<'_>, loaded: Loaded) {
    state.loaded(loaded);
    publish_diagnostics(state);
}

pub(crate) fn cancel(state: &mut State<'_>, params: lsp::CancelParams) -> Result<()> {
    let id = match params.id {
        lsp::Id::Int(id) => RequestId::from(id),
        lsp::Id::String(id) => RequestId::from(id),
    };
    state.cancel(id);
    Ok(())
}

/// Checks every open document on a worker and pushes what it finds. An edit
/// in one module can change what another reports, so each change checks
/// them all; salsa answers again from memory for those that did not change.
/// The next edit cancels the check, and the main loop drops a result for an
/// older version.
fn publish_diagnostics(state: &State<'_>) {
    let snapshot = state.snapshot();
    let tasks = state.tasks();
    state.spawn(Priority::Background, move || {
        for uri in snapshot.documents() {
            // A cancelled check has nothing to say: the edit that cancelled
            // it scheduled the next one.
            let Ok(params) = check(&snapshot, uri.clone()) else { return };
            let _ = tasks.send(Task::Diagnostics(params));
        }
    });
}

fn check(snapshot: &Snapshot, uri: Uri) -> Result<lsp::PublishDiagnosticsParams> {
    let document = snapshot.document(&uri)?;
    let line_index = snapshot.line_index(document.file)?;
    let diagnostics = snapshot.analysis.diagnostics(document.file)?;
    let diagnostics = diagnostics.iter().map(|it| to_proto::diagnostic(line_index, it)).collect();
    Ok(lsp::PublishDiagnosticsParams { uri, version: Some(document.version), diagnostics })
}

/// Publishes diagnostics a worker computed, unless the document changed or
/// closed since.
pub(crate) fn diagnostics_ready(state: &State<'_>, params: lsp::PublishDiagnosticsParams) {
    let current = state.document(&params.uri).map(|document| document.version);
    if current.is_some() && current == params.version {
        state.notify::<lsp::PublishDiagnosticsNotification>(params);
    }
}

pub(crate) fn semantic_tokens(
    snapshot: &Snapshot,
    params: lsp::SemanticTokensParams,
) -> Result<Option<lsp::SemanticTokens>> {
    let file = snapshot.file(&params.text_document.uri)?;
    let highlights = snapshot.analysis.highlight(file, None)?;
    Ok(Some(to_proto::semantic_tokens(snapshot.line_index(file)?, &highlights)))
}

pub(crate) fn semantic_tokens_range(
    snapshot: &Snapshot,
    params: lsp::SemanticTokensRangeParams,
) -> Result<Option<lsp::SemanticTokens>> {
    let file = snapshot.file(&params.text_document.uri)?;
    let line_index = snapshot.line_index(file)?;
    let range = from_proto::text_range(line_index, params.range)?;
    let highlights = snapshot.analysis.highlight(file, Some(range))?;
    Ok(Some(to_proto::semantic_tokens(line_index, &highlights)))
}

pub(crate) fn completion(
    snapshot: &Snapshot,
    params: lsp::CompletionParams,
) -> Result<Option<lsp::CompletionResponse>> {
    let position = snapshot.file_position(&params.text_document_position_params)?;
    let items = snapshot.analysis.completions(position)?;
    Ok(Some(items.into_iter().map(to_proto::completion_item).collect::<Vec<_>>().into()))
}

pub(crate) fn definition(
    snapshot: &Snapshot,
    params: lsp::DefinitionParams,
) -> Result<Option<lsp::DefinitionResponse>> {
    let position = snapshot.file_position(&params.text_document_position_params)?;
    let Some(target) = snapshot.analysis.definition(position)? else { return Ok(None) };
    let line_index = snapshot.line_index(target.file)?;
    let location = lsp::Location {
        uri: snapshot.uri(target.file)?,
        range: to_proto::range(line_index, target.focus_range),
    };
    Ok(Some(lsp::Definition::Location(location).into()))
}

pub(crate) fn references(
    snapshot: &Snapshot,
    params: lsp::ReferenceParams,
) -> Result<Option<Vec<lsp::Location>>> {
    let position = snapshot.file_position(&params.text_document_position_params)?;
    let include_declaration = params.context.include_declaration;
    let mut locations = Vec::new();
    for reference in snapshot.analysis.references(position)? {
        if include_declaration || reference.kind == ReferenceKind::Use {
            let line_index = snapshot.line_index(reference.file)?;
            locations.push(lsp::Location {
                uri: snapshot.uri(reference.file)?,
                range: to_proto::range(line_index, reference.range),
            });
        }
    }
    Ok(Some(locations))
}

pub(crate) fn document_highlight(
    snapshot: &Snapshot,
    params: lsp::DocumentHighlightParams,
) -> Result<Option<Vec<lsp::DocumentHighlight>>> {
    let position = snapshot.file_position(&params.text_document_position_params)?;
    let line_index = snapshot.line_index(position.file)?;
    let highlights = snapshot
        .analysis
        .references(position)?
        .into_iter()
        .filter(|reference| reference.file == position.file)
        .map(|reference| lsp::DocumentHighlight {
            range: to_proto::range(line_index, reference.range),
            kind: Some(match reference.kind {
                ReferenceKind::Definition => lsp::DocumentHighlightKind::Write,
                ReferenceKind::Use => lsp::DocumentHighlightKind::Read,
            }),
        })
        .collect();
    Ok(Some(highlights))
}

pub(crate) fn prepare_rename(
    snapshot: &Snapshot,
    params: lsp::PrepareRenameParams,
) -> Result<Option<lsp::PrepareRenameResult>> {
    let position = snapshot.file_position(&params.text_document_position_params)?;
    let range = snapshot.analysis.prepare_rename(position)??;
    Ok(Some(to_proto::range(snapshot.line_index(position.file)?, range).into()))
}

pub(crate) fn rename(
    snapshot: &Snapshot,
    params: lsp::RenameParams,
) -> Result<Option<lsp::WorkspaceEdit>> {
    let position = snapshot.file_position(&params.text_document_position_params)?;
    let change = snapshot.analysis.rename(position, &params.new_name)??;
    let mut changes = std::collections::HashMap::new();
    for file in change.files {
        let line_index = snapshot.line_index(file.file)?;
        let edits = file
            .edits
            .into_iter()
            .map(|edit| lsp::TextEdit {
                range: to_proto::range(line_index, edit.range),
                new_text: edit.new_text,
            })
            .collect();
        changes.insert(snapshot.uri(file.file)?, edits);
    }
    Ok(Some(lsp::WorkspaceEdit { changes: Some(changes), ..lsp::WorkspaceEdit::default() }))
}

pub(crate) fn document_symbols(
    snapshot: &Snapshot,
    params: lsp::DocumentSymbolParams,
) -> Result<Option<lsp::DocumentSymbolResponse>> {
    let file = snapshot.file(&params.text_document.uri)?;
    let line_index = snapshot.line_index(file)?;
    let symbols = snapshot
        .analysis
        .symbols(file)?
        .into_iter()
        .map(|target| to_proto::document_symbol(line_index, target))
        .collect::<Vec<_>>();
    Ok(Some(symbols.into()))
}

pub(crate) fn hover(snapshot: &Snapshot, params: lsp::HoverParams) -> Result<Option<lsp::Hover>> {
    let position = snapshot.file_position(&params.text_document_position_params)?;
    let Some(hover) = snapshot.analysis.hover(position)? else { return Ok(None) };
    let line_index = snapshot.line_index(position.file)?;
    Ok(Some(lsp::Hover {
        contents: lsp::Contents::MarkupContent(lsp::MarkupContent {
            kind: lsp::MarkupKind::Markdown,
            value: hover.markdown,
        }),
        range: Some(to_proto::range(line_index, hover.range)),
    }))
}

pub(crate) fn control_flow_graph(
    snapshot: &Snapshot,
    params: lsp::TextDocumentIdentifier,
) -> Result<String> {
    let file = snapshot.file(&params.uri)?;
    Ok(snapshot.analysis.control_flow_graph(file)?)
}
