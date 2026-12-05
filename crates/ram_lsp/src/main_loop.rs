//! The loop that owns the state, and the workers it feeds.

use std::num::NonZero;
use std::panic::{self, AssertUnwindSafe};
use std::thread;

use crossbeam_channel::{Receiver, select, select_biased, unbounded};
use lsp_server::{Connection, Message, Notification, Request};
use lsp_types as lsp;
use tracing::error;

use crate::dispatch::{NotificationDispatcher, RequestDispatcher, panic_message};
use crate::error::ServerError;
use crate::line_index::PositionEncoding;
use crate::state::{Job, Jobs, State, Task};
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
        let (interactive, interactive_jobs) = unbounded::<Job<'_>>();
        let (background, background_jobs) = unbounded::<Job<'_>>();
        let workers = thread::available_parallelism().map_or(2, NonZero::get).clamp(2, 4);
        for i in 0..workers {
            let interactive = interactive_jobs.clone();
            // The first worker never takes background work, so a request
            // waits at most for the requests before it, never for a check.
            let background = (i > 0).then(|| background_jobs.clone());
            thread::Builder::new()
                .name(format!("ram-worker-{i}"))
                .spawn_scoped(scope, move || work(&interactive, background.as_ref()))?;
        }
        let jobs = Jobs { interactive, background };
        let mut state = State::new(encoding, connection.sender.clone(), tasks, jobs);
        // Dropping the state drops the job senders, so the workers' loops end.
        run(&mut state, connection, &finished)
    })
}

/// Runs jobs until the main loop ends. A worker that takes both kinds takes
/// an interactive job whenever one waits.
fn work(interactive: &Receiver<Job<'_>>, background: Option<&Receiver<Job<'_>>>) {
    loop {
        let job = match background {
            None => interactive.recv(),
            Some(background) => select_biased! {
                recv(interactive) -> job => job,
                recv(background) -> job => job,
            },
        };
        // The main loop has ended, and nobody wants the work still queued.
        let Ok(job) = job else { return };
        // A panic is a bug in one check, so the worker lives on to take the
        // next job. Without this, every panic would leave one worker fewer
        // until nothing answers. A job owns or borrows only read-only state,
        // so nothing it leaves half-done is seen again.
        if let Err(payload) = panic::catch_unwind(AssertUnwindSafe(job)) {
            error!(message = panic_message(&*payload), "a job panicked");
        }
    }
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

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use crossbeam_channel::unbounded;

    use super::work;
    use crate::state::Job;

    #[test]
    fn a_worker_lives_on_after_a_job_panics() {
        let (jobs, queue) = unbounded::<Job<'_>>();
        let (done, finished) = unbounded();
        thread::scope(|scope| {
            for _ in 0..2 {
                let queue = queue.clone();
                scope.spawn(move || work(&queue, None));
            }
            for _ in 0..8 {
                jobs.send(Box::new(|| panic!("a bug in a check"))).unwrap();
            }
            jobs.send(Box::new(move || done.send(()).unwrap())).unwrap();
            let ran = finished.recv_timeout(Duration::from_secs(5));
            drop(jobs);
            assert!(ran.is_ok(), "no worker was left to run the last job");
        });
    }
}
