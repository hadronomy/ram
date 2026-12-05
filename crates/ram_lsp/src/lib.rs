//! The language server.
//!
//! One main loop owns the database and applies every edit, in the order the
//! client sent them. Requests run on worker threads, each with a snapshot of
//! the database. An edit cancels every snapshot, and a request whose snapshot
//! was cancelled answers `ContentModified`. `$/cancelRequest` cancels one
//! request alone. A request whose handler panics answers `InternalError`, and
//! its worker goes on to the next job.
//!
//! `ram_ide` holds the features, on byte offsets. This crate converts the
//! protocol to and from them, in `from_proto` and `to_proto`.

mod caps;
mod dispatch;
mod error;
pub mod ext;
mod from_proto;
mod handlers;
mod line_index;
mod main_loop;
mod state;
mod to_proto;

use lsp_server::Connection;
use lsp_types as lsp;

pub use crate::error::ServerError;
use crate::line_index::PositionEncoding;

/// Serves the client on stdin and stdout until it asks the server to exit.
pub fn run() -> Result<(), ServerError> {
    let (connection, io_threads) = Connection::stdio();
    serve(&connection)?;
    drop(connection);
    io_threads.join()?;
    Ok(())
}

/// Runs the handshake, then serves `connection` until the client asks the
/// server to exit.
pub fn serve(connection: &Connection) -> Result<(), ServerError> {
    let (id, params) = connection.initialize_start()?;
    let params: lsp::InitializeParams = serde_json::from_value(params)?;
    let encoding = PositionEncoding::negotiate(&params);
    let result = lsp::InitializeResult {
        capabilities: caps::server_capabilities(encoding),
        server_info: Some(lsp::ServerInfo {
            name: "ram".to_owned(),
            version: Some(env!("CARGO_PKG_VERSION").to_owned()),
        }),
    };
    connection.initialize_finish(id, serde_json::to_value(result)?)?;
    main_loop::main_loop(connection, encoding)
}
