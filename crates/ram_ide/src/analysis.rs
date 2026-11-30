//! Snapshots of the database, for work on other threads.

use std::panic::AssertUnwindSafe;

use base_db::File;
use line_index::{LineIndex, TextRange, TextSize};
use ram_diagnostics::Diagnostic;
use salsa::{CancellationToken, Cancelled, Database as _};

use crate::completion::{self, CompletionItem};
use crate::highlight::{self, Highlight};
use crate::hover::{self, HoverResult};
use crate::navigation::{self, NavigationTarget, Reference};
use crate::prelude::*;
use crate::rename::{self, RenameError, SourceChange};
use crate::{RootDatabase, symbols};

/// The result of work that an edit, or the client, can cancel.
pub type Cancellable<T> = Result<T, Cancelled>;

/// A place in a file, as a byte offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilePosition {
    pub file: File,
    pub offset: TextSize,
}

/// The database at one revision, to read on another thread.
///
/// A write to the database cancels every snapshot: the query a snapshot is in
/// finishes, and the next one it starts returns [`Cancelled`] instead. The
/// write waits until every snapshot has been dropped. So a snapshot must not
/// live on the thread that writes, or the write waits forever.
pub struct Analysis {
    db: RootDatabase,
}

impl RootDatabase {
    /// A snapshot of the database as it is now.
    pub fn analysis(&self) -> Analysis {
        Analysis { db: self.clone() }
    }
}

impl Analysis {
    /// Cancels this snapshot alone, as `$/cancelRequest` asks. Its next query
    /// returns [`Cancelled`].
    pub fn cancellation_token(&self) -> CancellationToken {
        self.db.cancellation_token()
    }

    /// The file's text.
    pub fn text(&self, file: File) -> Cancellable<&str> {
        self.with_db(|db| file.text(db))
    }

    /// Where each line starts, to convert offsets to lines and columns.
    pub fn line_index(&self, file: File) -> Cancellable<&LineIndex> {
        self.with_db(|db| file.line_index(db))
    }

    /// Everything wrong with the file.
    pub fn diagnostics(&self, file: File) -> Cancellable<&[Diagnostic]> {
        self.with_db(|db| file.diagnostics(db))
    }

    /// The tokens to color, all of them or those that overlap `range`.
    pub fn highlight(&self, file: File, range: Option<TextRange>) -> Cancellable<Vec<Highlight>> {
        self.with_db(|db| highlight::highlight(file.parse(db).tree(), range))
    }

    /// What the user can type at `position`.
    pub fn completions(&self, position: FilePosition) -> Cancellable<Vec<CompletionItem>> {
        self.with_db(|db| completion::completions(db, position))
    }

    /// Where the label at `position` is defined.
    pub fn definition(&self, position: FilePosition) -> Cancellable<Option<NavigationTarget>> {
        self.with_db(|db| navigation::definition(db, position))
    }

    /// The definition of the label at `position`, then every use of it.
    pub fn references(&self, position: FilePosition) -> Cancellable<Vec<Reference>> {
        self.with_db(|db| navigation::references(db, position))
    }

    /// The name a rename at `position` would change, or why it cannot.
    pub fn prepare_rename(
        &self,
        position: FilePosition,
    ) -> Cancellable<Result<TextRange, RenameError>> {
        self.with_db(|db| rename::prepare_rename(db, position))
    }

    /// The edits that rename the label at `position` to `new_name`.
    pub fn rename(
        &self,
        position: FilePosition,
        new_name: &str,
    ) -> Cancellable<Result<SourceChange, RenameError>> {
        self.with_db(|db| rename::rename(db, position, new_name))
    }

    /// Every label of the file, for an outline.
    pub fn symbols(&self, file: File) -> Cancellable<Vec<NavigationTarget>> {
        self.with_db(|db| symbols::symbols(db, file))
    }

    /// What to show for the label or instruction at `position`.
    pub fn hover(&self, position: FilePosition) -> Cancellable<Option<HoverResult>> {
        self.with_db(|db| hover::hover(db, position))
    }

    /// The file's control flow graph as a Mermaid flowchart. Blocks and
    /// edges that no run takes are dashed.
    pub fn control_flow_graph(&self, file: File) -> Cancellable<String> {
        self.with_db(|db| file.cfg(db).mermaid(file.body(db), file.flow(db)).to_string())
    }

    /// Runs `f`, and turns a cancellation into a value.
    ///
    /// Salsa cancels by unwinding with a [`Cancelled`] payload, and this is
    /// the boundary where it stops: nothing above `ram_ide` sees the panic.
    /// The unwind leaves no broken state behind, because a cancelled snapshot
    /// is never queried again, so asserting unwind safety is sound.
    pub(crate) fn with_db<'a, T>(
        &'a self,
        f: impl FnOnce(&'a RootDatabase) -> T,
    ) -> Cancellable<T> {
        Cancelled::catch(AssertUnwindSafe(|| f(&self.db)))
    }
}

// A snapshot exists to move to a worker thread.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<Analysis>();
};
