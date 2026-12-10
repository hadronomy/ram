//! What the main loop owns, and the snapshots it hands to workers.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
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
use crate::loader::{Load, Loaded};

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
    Loaded(Loaded),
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
    loader: Sender<Load>,
    /// The folders the client opened, where packages are looked for.
    folders: Vec<PathBuf>,
    /// The one input for each path. Reading a file again sets the text of
    /// the same input, so salsa keeps what it knows about the file.
    files: HashMap<PathBuf, File>,
    /// The packages found on disk, by root.
    packages: BTreeMap<PathBuf, Package>,
    /// A package of its own for each open document that no package on disk
    /// has.
    lone: HashMap<File, Package>,
}

impl<'s> State<'s> {
    pub(crate) fn new(
        encoding: PositionEncoding,
        folders: Vec<PathBuf>,
        client: Sender<Message>,
        tasks: Sender<Task>,
        jobs: Jobs<'s>,
        loader: Sender<Load>,
    ) -> Self {
        Self {
            db: RootDatabase::default(),
            documents: Arc::default(),
            encoding,
            queue: ReqQueue::default(),
            client,
            tasks,
            jobs,
            loader,
            folders,
            files: HashMap::new(),
            packages: BTreeMap::new(),
            lone: HashMap::new(),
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

    /// Opens a document. Its text wins over the disk's until it closes.
    pub(crate) fn open(&mut self, uri: Uri, version: i32, text: String) {
        let file = self.file_at(from_proto::path(&uri), text, true);
        Arc::make_mut(&mut self.documents).insert(uri, Document { file, version });
        self.sync_workspace();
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

    /// Closes a document. Its file gets the disk's text back, or leaves the
    /// workspace with its package when it was a package of its own.
    pub(crate) fn close(&mut self, uri: &Uri) {
        if Arc::make_mut(&mut self.documents).remove(uri).is_some() {
            self.load(Load::Read(vec![from_proto::path(uri)]));
            self.sync_workspace();
        }
    }

    /// Finds the packages of the workspace again, and reads their files.
    pub(crate) fn scan(&self) {
        if !self.folders.is_empty() {
            self.load(Load::Scan(self.folders.clone()));
        }
    }

    /// Reads what the client saw change on disk. A file that came or went,
    /// or a changed manifest, can change which files a package has, so it
    /// needs a scan. A changed module only needs its new text.
    pub(crate) fn files_changed(&self, events: &[lsp::FileEvent]) {
        let rescan = events.iter().any(|event| {
            event.kind != lsp::FileChangeType::Changed
                || from_proto::path(&event.uri).ends_with(project_model::MANIFEST)
        });
        if rescan {
            self.scan();
        } else {
            let paths = events.iter().map(|event| from_proto::path(&event.uri)).collect();
            self.load(Load::Read(paths));
        }
    }

    /// Applies what the loader read.
    pub(crate) fn loaded(&mut self, loaded: Loaded) {
        match loaded {
            Loaded::Scanned(packages) => {
                let mut found = BTreeMap::new();
                for files in packages {
                    let (path, text) = files.manifest;
                    let manifest = self.file_at(path, text, false);
                    let sources: Vec<File> = files
                        .sources
                        .into_iter()
                        .map(|(path, text)| self.file_at(path, text, false))
                        .collect();
                    // The same root has the same manifest path, so the same
                    // manifest input: only the file list can differ.
                    let package = match self.packages.get(&files.root) {
                        Some(&package) => {
                            if package.files(&self.db) != sources {
                                package.replace_files(&mut self.db, sources);
                            }
                            package
                        }
                        None => Package::with_files(
                            &self.db,
                            files.root.clone(),
                            Some(manifest),
                            sources,
                        ),
                    };
                    found.insert(files.root, package);
                }
                self.packages = found;
            }
            Loaded::Read(files) => {
                for (path, text) in files {
                    if let Some(text) = text
                        && self.files.contains_key(&path)
                    {
                        self.file_at(path, text, false);
                    }
                }
            }
        }
        self.sync_workspace();
    }

    fn load(&self, load: Load) {
        self.loader.send(load).expect("the loader outlives the state");
    }

    /// The input for `path`, with `text`. Text from disk leaves an open
    /// document alone: the editor has the newer text. `editor` marks text
    /// that comes from the editor.
    fn file_at(&mut self, path: PathBuf, text: String, editor: bool) -> File {
        let Some(&file) = self.files.get(&path) else {
            let file = File::new(&self.db, path.clone(), text);
            self.files.insert(path, file);
            return file;
        };
        let open = self.documents.values().any(|document| document.file == file);
        if (editor || !open) && file.text(&self.db) != text {
            file.set_text(&mut self.db).to(text);
        }
        file
    }

    /// Makes the workspace the packages on disk, then a package of its own
    /// for each open document outside them.
    fn sync_workspace(&mut self) {
        let db = &self.db;
        let in_packages: HashSet<File> =
            self.packages.values().flat_map(|package| package.files(db).iter().copied()).collect();
        let outside: Vec<File> = self
            .documents
            .values()
            .map(|document| document.file)
            .filter(|file| !in_packages.contains(file))
            .collect();
        self.lone.retain(|file, _| outside.contains(file));
        for file in outside {
            self.lone.entry(file).or_insert_with(|| Package::lone(db, file));
        }
        let mut lone: Vec<(File, Package)> = self.lone.iter().map(|(&f, &p)| (f, p)).collect();
        lone.sort_by(|a, b| a.0.path(db).cmp(b.0.path(db)));
        let packages =
            self.packages.values().copied().chain(lone.into_iter().map(|(_, it)| it)).collect();
        self.db.set_packages(packages);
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
    /// The open documents.
    pub(crate) fn documents(&self) -> impl Iterator<Item = &Uri> {
        self.documents.keys()
    }

    pub(crate) fn document(&self, uri: &Uri) -> Result<Document> {
        self.documents.get(uri).copied().ok_or_else(|| Error::NotOpen(uri.clone()))
    }

    /// The URI of `file`: the one the editor opened it with, or one made
    /// from its path. The editor's own spelling matters, because it matches
    /// URIs as text.
    pub(crate) fn uri(&self, file: File) -> Result<Uri> {
        let open = self.documents.iter().find(|(_, document)| document.file == file);
        match open {
            Some((uri, _)) => Ok(uri.clone()),
            None => Ok(crate::to_proto::uri(self.analysis.path(file)?)),
        }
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
