//! The files the editor has open, and the database that checks them.

use std::collections::HashMap;

use ram_ide::RootDatabase;
use ram_ide::prelude::*;
use tower_lsp_server::ls_types::Uri;

/// The open files, each a salsa input of one database. An edit sets a file's
/// text, and the next query sees only what that edit changed.
#[derive(Default)]
pub(crate) struct Workspace {
    pub(crate) db: RootDatabase,
    files: HashMap<Uri, File>,
}

impl Workspace {
    /// Opens `uri` with `text`, or replaces the text of a file already open.
    pub(crate) fn set_text(&mut self, uri: &Uri, text: String) -> File {
        if let Some(&file) = self.files.get(uri) {
            file.set_text(&mut self.db).to(text);
            return file;
        }
        let file = File::new(&self.db, uri.path().as_str().into(), text);
        self.files.insert(uri.clone(), file);
        file
    }

    pub(crate) fn file(&self, uri: &Uri) -> Option<File> {
        self.files.get(uri).copied()
    }

    /// Forgets a closed file. Its input stays in the database, which never
    /// deletes inputs, so opening it again gets a new one.
    pub(crate) fn close(&mut self, uri: &Uri) {
        self.files.remove(uri);
    }
}

/// Lists the open files; the database has no useful `Debug` output.
impl std::fmt::Debug for Workspace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workspace").field("files", &self.files.keys()).finish_non_exhaustive()
    }
}
