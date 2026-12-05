//! A client that drives the real server through an in-memory connection.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use lsp_server::{Connection, Message, Notification, Request, RequestId, Response};
use lsp_types as lsp;
use serde::de::DeserializeOwned;
use serde_json::json;

const TIMEOUT: Duration = Duration::from_secs(30);

pub struct TestServer {
    client: Connection,
    server: Option<JoinHandle<Result<(), ram_lsp::ServerError>>>,
    next_id: Cell<i32>,
    /// Notifications that arrived while the client waited for a response.
    notifications: RefCell<VecDeque<Notification>>,
    /// Responses that arrived while the client waited for something else.
    responses: RefCell<Vec<Response>>,
    pub capabilities: lsp::ServerCapabilities,
}

impl TestServer {
    /// A server for a client that counts columns in UTF-16, the default.
    pub fn new() -> Self {
        Self::with_encodings(None)
    }

    /// A server for a client that offers `encodings`.
    pub fn with_encodings(encodings: Option<&[&str]>) -> Self {
        let (server, client) = Connection::memory();
        let server = thread::Builder::new()
            .name("ram-lsp".to_owned())
            .spawn(move || ram_lsp::serve(&server))
            .unwrap();
        let mut test = Self {
            client,
            server: Some(server),
            next_id: Cell::new(1),
            notifications: RefCell::default(),
            responses: RefCell::default(),
            capabilities: lsp::ServerCapabilities::default(),
        };
        let capabilities = json!({ "general": { "positionEncodings": encodings } });
        let result: lsp::InitializeResult = test.raw_request(
            "initialize",
            json!({ "processId": null, "rootUri": null, "capabilities": capabilities }),
        );
        test.capabilities = result.capabilities;
        test.notify::<lsp::InitializedNotification>(lsp::InitializedParams {});
        test
    }

    pub fn notify<N: lsp::Notification>(&self, params: N::Params) {
        let not = Notification::new(N::METHOD.as_str().to_owned(), params);
        self.client.sender.send(not.into()).unwrap();
    }

    /// Sends a request without waiting for its response.
    pub fn send<R: lsp::Request>(&self, params: R::Params) -> RequestId {
        self.send_raw(R::METHOD.as_str(), serde_json::to_value(params).unwrap())
    }

    /// Sends a request and returns its result. Panics on an error response.
    pub fn request<R: lsp::Request>(&self, params: R::Params) -> R::Result {
        let id = self.send::<R>(params);
        let response = self.response(&id);
        match response.response_result {
            Ok(result) => serde_json::from_value(result).unwrap(),
            Err(err) => panic!("{} failed: {}", R::METHOD.as_str(), err.message),
        }
    }

    pub fn raw_request<T: DeserializeOwned>(&self, method: &str, params: serde_json::Value) -> T {
        let id = self.send_raw(method, params);
        serde_json::from_value(self.response(&id).response_result.unwrap()).unwrap()
    }

    fn send_raw(&self, method: &str, params: serde_json::Value) -> RequestId {
        let id = RequestId::from(self.next_id.replace(self.next_id.get() + 1));
        let req = Request::new(id.clone(), method.to_owned(), params);
        self.client.sender.send(req.into()).unwrap();
        id
    }

    /// Waits for the response to request `id`.
    pub fn response(&self, id: &RequestId) -> Response {
        if let Some(i) = self.responses.borrow().iter().position(|response| &response.id == id) {
            return self.responses.borrow_mut().remove(i);
        }
        loop {
            match self.receive() {
                Message::Response(response) if &response.id == id => return response,
                Message::Response(response) => self.responses.borrow_mut().push(response),
                Message::Notification(not) => self.notifications.borrow_mut().push_back(not),
                Message::Request(req) => panic!("unexpected request from the server: {req:?}"),
            }
        }
    }

    /// The next response, whichever request it answers.
    pub fn next_response(&self) -> Response {
        if !self.responses.borrow().is_empty() {
            return self.responses.borrow_mut().remove(0);
        }
        loop {
            match self.receive() {
                Message::Response(response) => return response,
                Message::Notification(not) => self.notifications.borrow_mut().push_back(not),
                Message::Request(req) => panic!("unexpected request from the server: {req:?}"),
            }
        }
    }

    /// Waits for the next notification of type `N`.
    pub fn notification<N: lsp::Notification>(&self) -> N::Params {
        let method = N::METHOD.as_str();
        loop {
            let next = {
                let mut queue = self.notifications.borrow_mut();
                let at = queue.iter().position(|not| not.method == method);
                at.and_then(|at| queue.remove(at))
            };
            if let Some(not) = next {
                return serde_json::from_value(not.params).unwrap();
            }
            match self.receive() {
                Message::Notification(not) => self.notifications.borrow_mut().push_back(not),
                Message::Response(response) => self.responses.borrow_mut().push(response),
                Message::Request(req) => panic!("unexpected request from the server: {req:?}"),
            }
        }
    }

    /// The documents whose diagnostics arrived but were not read yet.
    pub fn unread_diagnostics(&self) -> Vec<lsp::Uri> {
        let method = <lsp::PublishDiagnosticsNotification as lsp::Notification>::METHOD.as_str();
        self.notifications
            .borrow()
            .iter()
            .filter(|not| not.method == method)
            .map(|not| {
                serde_json::from_value::<lsp::PublishDiagnosticsParams>(not.params.clone())
                    .unwrap()
                    .uri
            })
            .collect()
    }

    fn receive(&self) -> Message {
        self.client.receiver.recv_timeout(TIMEOUT).expect("the server answers within 30 s")
    }

    /// Opens `text` as `name`, version 1, and returns its URI.
    pub fn open(&self, name: &str, text: &str) -> lsp::Uri {
        let uri = lsp::Uri(format!("file:///{name}"));
        self.notify::<lsp::DidOpenTextDocumentNotification>(lsp::DidOpenTextDocumentParams {
            text_document: lsp::TextDocumentItem {
                uri: uri.clone(),
                language_id: lsp::LanguageKind::Custom("ram".into()),
                version: 1,
                text: text.to_owned(),
            },
        });
        uri
    }

    /// Sends changes as `version`.
    pub fn change(
        &self,
        uri: &lsp::Uri,
        version: i32,
        changes: Vec<lsp::TextDocumentContentChangeEvent>,
    ) {
        self.notify::<lsp::DidChangeTextDocumentNotification>(lsp::DidChangeTextDocumentParams {
            text_document: lsp::VersionedTextDocumentIdentifier {
                version,
                text_document_identifier: lsp::TextDocumentIdentifier { uri: uri.clone() },
            },
            content_changes: changes,
        });
    }

    /// Waits for diagnostics of `uri`, and returns them as `line: message`.
    pub fn diagnostics(&self, uri: &lsp::Uri) -> (Option<i32>, Vec<String>) {
        loop {
            let params = self.notification::<lsp::PublishDiagnosticsNotification>();
            if &params.uri == uri {
                let lines = params
                    .diagnostics
                    .iter()
                    .map(|it| {
                        let message = match &it.message {
                            lsp::Message::String(message) => message.clone(),
                            lsp::Message::MarkupContent(markup) => markup.value.clone(),
                        };
                        let first = message.lines().next().unwrap_or_default().to_owned();
                        format!("{}:{}: {first}", it.range.start.line, it.range.start.character)
                    })
                    .collect();
                return (params.version, lines);
            }
        }
    }
}

pub fn whole(text: &str) -> lsp::TextDocumentContentChangeEvent {
    lsp::TextDocumentContentChangeWholeDocument { text: text.to_owned() }.into()
}

pub fn edit(start: (u32, u32), end: (u32, u32), text: &str) -> lsp::TextDocumentContentChangeEvent {
    let position = |(line, character)| lsp::Position { line, character };
    #[expect(deprecated, reason = "the protocol keeps `range_length` for old clients")]
    let change = lsp::TextDocumentContentChangePartial {
        range: lsp::Range { start: position(start), end: position(end) },
        range_length: None,
        text: text.to_owned(),
    };
    change.into()
}

pub fn document(uri: &lsp::Uri) -> lsp::TextDocumentIdentifier {
    lsp::TextDocumentIdentifier { uri: uri.clone() }
}

impl Drop for TestServer {
    /// Shuts the server down the way an editor does, and checks that it ends.
    fn drop(&mut self) {
        if thread::panicking() {
            return;
        }
        let id = self.send_raw("shutdown", json!(null));
        self.response(&id);
        self.notify::<lsp::ExitNotification>(());
        self.server.take().unwrap().join().unwrap().unwrap();
    }
}
