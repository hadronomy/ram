//! Routing messages to handlers, by their LSP type.
//!
//! ```ignore
//! RequestDispatcher { req: Some(req), state }
//!     .on::<lsp::SemanticTokensRequest>(handlers::semantic_tokens)
//!     .finish();
//! ```
//!
//! Each `.on` names the request's type from `gen-lsp-types`, so the compiler
//! checks the handler's parameter and result types against the protocol.

use lsp_server::{ErrorCode, Notification, Request, Response};
use lsp_types as lsp;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::{error, warn};

use crate::error::Result;
use crate::state::{Priority, Snapshot, State, Task};

pub(crate) struct RequestDispatcher<'a, 's> {
    pub(crate) req: Option<Request>,
    pub(crate) state: &'a mut State<'s>,
}

impl RequestDispatcher<'_, '_> {
    /// Runs `handler` on a worker with a snapshot, when the request is `R`.
    ///
    /// An edit while it runs cancels it, and it answers `ContentModified`.
    /// `$/cancelRequest` cancels it too, and the main loop answers that.
    pub(crate) fn on<R>(
        &mut self,
        handler: fn(&Snapshot, R::Params) -> Result<R::Result>,
    ) -> &mut Self
    where
        R: lsp::Request<Params: DeserializeOwned + Send, Result: Serialize>,
    {
        let method = R::METHOD.as_str();
        let Some(req) = self.req.take_if(|req| req.method == method) else { return self };
        let id = req.id.clone();
        let params = match req.extract::<R::Params>(method) {
            Ok((_, params)) => params,
            Err(err) => {
                let response =
                    Response::new_err(id, ErrorCode::InvalidParams as i32, err.to_string());
                self.state.send(response);
                return self;
            }
        };
        let snapshot = self.state.snapshot();
        self.state.register(id.clone(), snapshot.analysis.cancellation_token());
        let tasks = self.state.tasks();
        self.state.spawn(Priority::Interactive, move || {
            let response = match handler(&snapshot, params) {
                Ok(result) => Response::new_ok(id, result),
                Err(err) => err.into_response(id),
            };
            // Drop the snapshot first: an edit may be waiting for it.
            drop(snapshot);
            let _ = tasks.send(Task::Response(response));
        });
        self
    }

    /// Answers a request that no `.on` took.
    pub(crate) fn finish(&mut self) {
        if let Some(req) = self.req.take() {
            warn!(method = req.method, "unknown request");
            let message = format!("ram has no handler for `{}`", req.method);
            self.state.send(Response::new_err(req.id, ErrorCode::MethodNotFound as i32, message));
        }
    }
}

pub(crate) struct NotificationDispatcher<'a, 's> {
    pub(crate) not: Option<Notification>,
    pub(crate) state: &'a mut State<'s>,
}

impl<'s> NotificationDispatcher<'_, 's> {
    /// Runs `handler` on the main loop, when the notification is `N`.
    /// Notifications change state, so they run in the order they arrive.
    pub(crate) fn on<N>(
        &mut self,
        handler: fn(&mut State<'s>, N::Params) -> Result<()>,
    ) -> &mut Self
    where
        N: lsp::Notification<Params: DeserializeOwned>,
    {
        let method = N::METHOD.as_str();
        let Some(not) = self.not.take_if(|not| not.method == method) else { return self };
        // A notification has no response, so a problem can only be logged.
        match not.extract::<N::Params>(method) {
            Ok(params) => {
                if let Err(err) = handler(self.state, params) {
                    error!(method, %err, "notification failed");
                }
            }
            Err(err) => error!(method, %err, "notification has invalid parameters"),
        }
        self
    }

    /// Ignores a notification that no `.on` took, as the protocol allows.
    pub(crate) fn finish(&mut self) {
        if let Some(not) = self.not.take() {
            tracing::debug!(method = not.method, "ignored notification");
        }
    }
}
