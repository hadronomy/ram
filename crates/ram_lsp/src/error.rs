//! How a request or the server can fail.

use lsp_server::{ErrorCode, RequestId, Response};
use lsp_types::{Position, Uri};
use salsa::Cancelled;

/// Why a handler gave no result.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    /// An edit cancelled the snapshot, the client cancelled the request, or
    /// a query it waited on panicked on another thread.
    #[error(transparent)]
    Cancelled(#[from] Cancelled),

    #[error("{} is not open", .0.0)]
    NotOpen(Uri),

    #[error("line {}, character {} is outside the document", .0.line, .0.character)]
    BadPosition(Position),

    /// The request was valid, but the server cannot do what it asks.
    #[error(transparent)]
    Rename(#[from] ram_ide::RenameError),
}

pub(crate) type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    /// The error response for request `id`. A request the client cancelled
    /// gets its answer from the cancel notification instead, so this is never
    /// sent for one.
    pub(crate) fn into_response(self, id: RequestId) -> Response {
        let code = match self {
            // The client sends the request again after an edit, and the
            // answer then comes from the new text.
            Self::Cancelled(Cancelled::Local | Cancelled::PendingWrite) => {
                ErrorCode::ContentModified
            }
            // A query the request waited on panicked on another thread. The
            // same text panics again, so a retry would loop. A cancel kind
            // that salsa adds later lands here too, because an error the user
            // sees is better than a retry that never ends.
            Self::Cancelled(_) => {
                let message = "a query this request needs panicked on another thread".to_owned();
                return Response::new_err(id, ErrorCode::InternalError as i32, message);
            }
            Self::NotOpen(_) | Self::BadPosition(_) => ErrorCode::InvalidParams,
            Self::Rename(_) => ErrorCode::RequestFailed,
        };
        Response::new_err(id, code as i32, self.to_string())
    }
}

/// Why the server stopped before the client asked it to exit.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("the connection to the client failed: {0}")]
    Protocol(#[from] lsp_server::ProtocolError),

    #[error("the client sent a message the server cannot read: {0}")]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[cfg(test)]
mod tests {
    use lsp_server::{ErrorCode, RequestId};
    use salsa::Cancelled;

    use super::Error;

    fn code(cancelled: Cancelled) -> i32 {
        let response = Error::Cancelled(cancelled).into_response(RequestId::from(1));
        response.response_result.expect_err("an error response").code
    }

    #[test]
    fn only_a_cancel_an_edit_can_fix_asks_the_client_to_retry() {
        assert_eq!(code(Cancelled::PendingWrite), ErrorCode::ContentModified as i32);
        assert_eq!(code(Cancelled::Local), ErrorCode::ContentModified as i32);
        assert_eq!(code(Cancelled::PropagatedPanic), ErrorCode::InternalError as i32);
    }
}
