//! How a request or the server can fail.

use lsp_server::{ErrorCode, RequestId, Response};
use lsp_types::{Position, Uri};
use salsa::Cancelled;

/// Why a handler gave no result.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    /// An edit cancelled the snapshot, or the client cancelled the request.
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
            Self::Cancelled(_) => ErrorCode::ContentModified,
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
