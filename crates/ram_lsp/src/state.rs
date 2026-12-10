//! What the main loop owns, and the snapshots it hands to workers.

use std::collections::HashMap;
use std::sync::Arc;

use crossbeam_channel::Sender;
use lsp_server::{Message, Notification, ReqQueue, Response};
use lsp_types::{self as lsp, Uri};
use ram_ide::prelude::*;
use ram_ide::{Analysis, FilePosition, RootDatabase};
use salsa::CancellationToken;

use crate::error::{Error, Result};
use crate::from_proto;
use crate::line_index::{LineIndex, PositionEncoding};

/// Work for a worker thread. It may borrow from the scope that runs the
/// workers, so it need not be `'static`.
pub(crate) type Job<'s> = Box<dyn FnOnce() + Send + 's>;

/// How soon a job must run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Priority {
    /// A request the editor waits for, often while the user types.
    Interactive,
    /// Work nobody waits for, such as diagnostics.
    Background,
}

/// The queues the workers take jobs from, one per [`Priority`].
pub(crate) struct Jobs<'s> {
    pub(crate) interactive: Sender<Job<'s>>,
    pub(crate) background: Sender<Job<'s>>,
}

/// What a worker sends back to the main loop.
pub(crate) enum Task {
    Response(Response),
    Diagnostics(lsp::PublishDiagnosticsParams),
}

/// A document the editor has open.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Document {
    pub(crate) file: File,
    pub(crate) version: i32,
}

/// Everything the main loop owns. It is the only code that writes to the
/// database, so edits apply in the order the client sent them.
pub(crate) struct State<'s> {
    db: RootDatabase,
    /// Shared with snapshots. An edit copies the table only while a snapshot
    /// still holds the old one.
    documents: Arc<HashMap<Uri, Document>>,
    encoding: PositionEncoding,
    /// The requests not answered yet, with the token that cancels each one.
    queue: ReqQueue<CancellationToken, ()>,
    client: Sender<Message>,
    tasks: Sender<Task>,
    jobs: Jobs<'s>,
}

impl<'s> State<'s> {
    pub(crate) fn new(
        encoding: PositionEncoding,
        client: Sender<Message>,
        tasks: Sender<Task>,
        jobs: Jobs<'s>,
    ) -> Self {
        Self {
            db: RootDatabase::default(),
            documents: Arc::default(),
            encoding,
            queue: ReqQueue::default(),
            client,
            tasks,
            jobs,
        }
    }

    /// The database and the documents as they are now.
    pub(crate) fn snapshot(&self) -> Snapshot {
        Snapshot {
            analysis: self.db.analysis(),
            documents: Arc::clone(&self.documents),
            encoding: self.encoding,
        }
    }

    /// Runs `job` on a worker, before every background job if it is
    /// interactive.
    pub(crate) fn spawn(&self, priority: Priority, job: impl FnOnce() + Send + 's) {
        let queue = match priority {
            Priority::Interactive => &self.jobs.interactive,
            Priority::Background => &self.jobs.background,
        };
        queue.send(Box::new(job)).expect("the workers outlive the state");
    }

    /// A sender for workers to report back on.
    pub(crate) fn tasks(&self) -> Sender<Task> {
        self.tasks.clone()
    }

    pub(crate) fn send(&self, message: impl Into<Message>) {
        // The client hung up; the main loop sees that on its next receive.
        let _ = self.client.send(message.into());
    }

    pub(crate) fn notify<N: lsp::Notification>(&self, params: N::Params) {
        self.send(Notification::new(N::METHOD.as_str().to_owned(), params));
    }

    /// Remembers that request `id` runs, and how to stop it.
    pub(crate) fn register(&mut self, id: lsp_server::RequestId, token: CancellationToken) {
        self.queue.incoming.register(id, token);
    }

    /// Answers a request, unless it was answered already.
    pub(crate) fn respond(&mut self, response: Response) {
        if self.queue.incoming.complete(&response.id).is_some() {
            self.send(response);
        }
    }

    /// Stops request `id` and answers it now, if it still runs.
    pub(crate) fn cancel(&mut self, id: lsp_server::RequestId) {
        if let Some(token) = self.queue.incoming.complete(&id) {
            token.cancel();
            let response = Response::new_err(
                id,
                lsp_server::ErrorCode::RequestCanceled as i32,
                "canceled by the client".to_owned(),
            );
            self.send(response);
        }
    }

    pub(crate) fn document(&self, uri: &Uri) -> Option<Document> {
        self.documents.get(uri).copied()
    }

    /// Opens a document as a package of its own.
    pub(crate) fn open(&mut self, uri: Uri, version: i32, text: String) {
        let file = self.db.add_lone_file(uri.0.clone().into(), text);
        Arc::make_mut(&mut self.documents).insert(uri, Document { file, version });
    }

    /// Applies the client's changes to an open document. Waits until every
    /// snapshot has seen the cancellation and dropped.
    pub(crate) fn change(
        &mut self,
        uri: &Uri,
        version: i32,
        changes: Vec<lsp::TextDocumentContentChangeEvent>,
    ) -> Result<()> {
        let Some(document) = self.document(uri) else { return Err(Error::NotOpen(uri.clone())) };
        let mut text = document.file.text(&self.db).to_owned();
        for change in changes {
            from_proto::apply_change(&mut text, self.encoding, change)?;
        }
        document.file.set_text(&mut self.db).to(text);
        Arc::make_mut(&mut self.documents).insert(uri.clone(), Document { version, ..document });
        Ok(())
    }

    pub(crate) fn close(&mut self, uri: &Uri) {
        // The file's input stays in the database, which never deletes inputs,
        // but its package leaves the workspace.
        if let Some(document) = Arc::make_mut(&mut self.documents).remove(uri)
            && let Some(package) = document.file.package(&self.db)
        {
            self.db.remove_package(package);
        }
    }
}

/// The database at one revision and the documents as one request saw them.
/// An edit cancels it.
pub(crate) struct Snapshot {
    pub(crate) analysis: Analysis,
    documents: Arc<HashMap<Uri, Document>>,
    encoding: PositionEncoding,
}

// A snapshot exists to move to a worker thread.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<Snapshot>();
};

impl Snapshot {
    pub(crate) fn document(&self, uri: &Uri) -> Result<Document> {
        self.documents.get(uri).copied().ok_or_else(|| Error::NotOpen(uri.clone()))
    }

    pub(crate) fn file(&self, uri: &Uri) -> Result<File> {
        self.document(uri).map(|document| document.file)
    }

    pub(crate) fn line_index(&self, file: File) -> Result<LineIndex<'_>> {
        Ok(LineIndex {
            text: self.analysis.text(file)?,
            index: self.analysis.line_index(file)?,
            encoding: self.encoding,
        })
    }

    pub(crate) fn file_position(
        &self,
        params: &lsp::TextDocumentPositionParams,
    ) -> Result<FilePosition> {
        let file = self.file(&params.text_document.uri)?;
        let offset = from_proto::offset(self.line_index(file)?, params.position)?;
        Ok(FilePosition { file, offset })
    }
}
