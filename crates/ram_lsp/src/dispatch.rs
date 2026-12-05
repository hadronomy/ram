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

use std::any::Any;
use std::panic::{self, AssertUnwindSafe};

use lsp_server::{ErrorCode, Notification, Request, RequestId, Response};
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
    /// `$/cancelRequest` cancels it too, and the main loop answers that. A
    /// panic in the handler answers `InternalError`.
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
            let response = answer(id, method, || handler(&snapshot, params));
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

/// The response to request `id`, from what `run` returns.
///
/// A panic in `run` answers `InternalError`, so the client never waits for
/// an answer that cannot come. A handler reads only its snapshot, and salsa
/// keeps no result of a query that unwound, so the next request starts clean.
pub(crate) fn answer<T: Serialize>(
    id: RequestId,
    method: &str,
    run: impl FnOnce() -> Result<T>,
) -> Response {
    match panic::catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(result)) => Response::new_ok(id, result),
        Ok(Err(err)) => err.into_response(id),
        Err(payload) => {
            let message = panic_message(&*payload);
            error!(method, message, "request handler panicked");
            let message = format!("request handler panicked: {message}");
            Response::new_err(id, ErrorCode::InternalError as i32, message)
        }
    }
}

/// The text a panic was raised with. `panic!` gives a `&str` or a `String`.
pub(crate) fn panic_message(payload: &(dyn Any + Send)) -> &str {
    if let Some(message) = payload.downcast_ref::<&str>() {
        message
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message
    } else {
        "a payload that is not text"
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

#[cfg(test)]
mod tests {
    use lsp_server::{ErrorCode, RequestId};

    use super::answer;

    #[test]
    fn a_handler_that_panics_answers_an_internal_error() {
        let response =
            answer::<()>(RequestId::from(7), "test/panic", || panic!("a bug in a handler"));
        let error = response.response_result.expect_err("an error response");
        assert_eq!(error.code, ErrorCode::InternalError as i32);
        assert_eq!(error.message, "request handler panicked: a bug in a handler");
    }

    #[test]
    fn a_formatted_panic_keeps_its_message() {
        let response = answer::<()>(RequestId::from(7), "test/panic", || panic!("offset {}", 3));
        assert_eq!(
            response.response_result.unwrap_err().message,
            "request handler panicked: offset 3"
        );
    }
}
