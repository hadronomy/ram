//! The loop that owns the state, and the workers it feeds.

use std::num::NonZero;
use std::thread;

use crossbeam_channel::{Receiver, select, unbounded};
use lsp_server::{Connection, Message, Notification, Request};
use lsp_types as lsp;

use crate::dispatch::{NotificationDispatcher, RequestDispatcher};
use crate::error::ServerError;
use crate::line_index::PositionEncoding;
use crate::state::{Job, State, Task};
use crate::{ext, handlers};

/// Serves `connection` until the client asks the server to exit.
pub(crate) fn main_loop(
    connection: &Connection,
    encoding: PositionEncoding,
) -> Result<(), ServerError> {
    let (tasks, finished) = unbounded::<Task>();
    // Every worker is joined when the scope ends, so none outlives the state
    // it reads.
    thread::scope(|scope| {
        let (jobs, inbox) = unbounded::<Job<'_>>();
        let workers = thread::available_parallelism().map_or(2, NonZero::get).clamp(2, 4);
        for i in 0..workers {
            let inbox = inbox.clone();
            thread::Builder::new()
                .name(format!("ram-worker-{i}"))
                .spawn_scoped(scope, move || inbox.iter().for_each(|job| job()))?;
        }
        let mut state = State::new(encoding, connection.sender.clone(), tasks, jobs);
        // Dropping the state drops the job sender, so the workers' loops end.
        run(&mut state, connection, &finished)
    })
}

fn run(
    state: &mut State<'_>,
    connection: &Connection,
    finished: &Receiver<Task>,
) -> Result<(), ServerError> {
    loop {
        select! {
            recv(connection.receiver) -> message => {
                // The client hung up without `exit`.
                let Ok(message) = message else { return Ok(()) };
                match message {
                    Message::Request(req) => {
                        if connection.handle_shutdown(&req)? {
                            return Ok(());
                        }
                        request(state, req);
                    }
                    Message::Notification(not) => notification(state, not),
                    Message::Response(_) => {}
                }
            }
            recv(finished) -> task => match task.expect("the state holds a sender") {
                Task::Response(response) => state.respond(response),
                Task::Diagnostics(params) => handlers::diagnostics_ready(state, params),
            },
        }
    }
}

fn request(state: &mut State<'_>, req: Request) {
    RequestDispatcher { req: Some(req), state }
        .on::<lsp::SemanticTokensRequest>(handlers::semantic_tokens)
        .on::<lsp::SemanticTokensRangeRequest>(handlers::semantic_tokens_range)
        .on::<lsp::CompletionRequest>(handlers::completion)
        .on::<lsp::HoverRequest>(handlers::hover)
        .on::<lsp::DefinitionRequest>(handlers::definition)
        .on::<lsp::ReferencesRequest>(handlers::references)
        .on::<lsp::DocumentHighlightRequest>(handlers::document_highlight)
        .on::<lsp::PrepareRenameRequest>(handlers::prepare_rename)
        .on::<lsp::RenameRequest>(handlers::rename)
        .on::<lsp::DocumentSymbolRequest>(handlers::document_symbols)
        .on::<ext::ControlFlowGraph>(handlers::control_flow_graph)
        .finish();
}

fn notification(state: &mut State<'_>, not: Notification) {
    NotificationDispatcher { not: Some(not), state }
        .on::<lsp::DidOpenTextDocumentNotification>(handlers::did_open)
        .on::<lsp::DidChangeTextDocumentNotification>(handlers::did_change)
        .on::<lsp::DidCloseTextDocumentNotification>(handlers::did_close)
        .on::<lsp::CancelNotification>(handlers::cancel)
        .finish();
}
