//! Snapshots of the database, for work on other threads.

use std::panic::AssertUnwindSafe;
use std::path::Path;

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

    /// The file's path.
    pub fn path(&self, file: File) -> Cancellable<&Path> {
        self.with_db(|db| file.path(db).as_path())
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

    /// The control flow graph of the file's package as a Mermaid flowchart.
    /// Blocks and edges that no run takes are dashed. Empty for a file in no
    /// package.
    pub fn control_flow_graph(&self, file: File) -> Cancellable<String> {
        self.with_db(|db| {
            let Some(package) = file.package(db) else { return String::new() };
            package.cfg(db).mermaid(package.linked_body(db), package.flow(db)).to_string()
        })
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

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, OnceLock};

    use ram_core::InstructionSet;
    use salsa::{Event, EventKind};

    use super::*;

    /// `blocks` loops of a few lines each, so every stage has work in
    /// proportion to `blocks`.
    fn program(blocks: usize) -> String {
        let mut text = String::new();
        for i in 0..blocks {
            let _ = writeln!(text, "l{i}: READ 1\n  LOAD 1\n  JGTZ l{i}\n  WRITE 1");
        }
        text + "HALT\n"
    }

    /// A database that counts how often its queries look for a waiting
    /// write, and cancels the snapshot in `cancel` at look number `at`.
    struct Watched {
        db: RootDatabase,
        looks: Arc<AtomicUsize>,
        cancel: Arc<OnceLock<CancellationToken>>,
    }

    impl Watched {
        fn new(at: Option<usize>) -> Self {
            let looks = Arc::new(AtomicUsize::new(0));
            let cancel = Arc::new(OnceLock::<CancellationToken>::new());
            let callback = {
                let (looks, cancel) = (Arc::clone(&looks), Arc::clone(&cancel));
                move |event: Event| {
                    if let EventKind::WillCheckCancellation = event.kind {
                        let look = looks.fetch_add(1, Ordering::Relaxed) + 1;
                        if Some(look) == at
                            && let Some(token) = cancel.get()
                        {
                            token.cancel();
                        }
                    }
                }
            };
            let db = RootDatabase::with_storage(
                salsa::Storage::new(Some(Box::new(callback))),
                InstructionSet::standard(),
            );
            Self { db, looks, cancel }
        }
    }

    /// Queries to run on a file, for their effect on the database.
    type Run = fn(&RootDatabase, File);

    fn package(db: &RootDatabase, file: File) -> Package {
        file.package(db).expect("the file is a lone package")
    }

    fn module(db: &RootDatabase, file: File) -> Module {
        Module { package: package(db, file), file }
    }

    #[test]
    fn every_stage_looks_for_a_waiting_write_as_it_runs() {
        // The queries a stage reads are computed first, so the stage looks
        // the same number of times on its own account for any program,
        // unless it looks from inside its loops too.
        let stages: [(&str, Run, Run); 4] = [
            ("parse", |_, _| (), |db, file| _ = file.parse(db)),
            ("lowering", |db, file| _ = file.parse(db), |db, file| _ = module(db, file).body(db)),
            (
                "flow",
                |db, file| _ = package(db, file).cfg(db),
                |db, file| {
                    _ = package(db, file).flow(db);
                },
            ),
            (
                "lints",
                |db, file| _ = package(db, file).flow(db),
                |db, file| {
                    _ = package(db, file).lints(db);
                },
            ),
        ];
        let looks = |text: String, before: Run, stage: Run| {
            let mut watched = Watched::new(None);
            let file = watched.db.add_lone_file("a.ram".into(), text);
            before(&watched.db, file);
            let start = watched.looks.load(Ordering::Relaxed);
            stage(&watched.db, file);
            watched.looks.load(Ordering::Relaxed) - start
        };
        for (name, before, stage) in stages {
            let (small, large) =
                (looks(program(1), before, stage), looks(program(600), before, stage));
            assert!(
                large > small,
                "the {name} looks {small} times for 1 block and {large} for 600"
            );
        }
    }

    #[test]
    fn a_check_cancelled_at_any_look_leaves_the_next_one_right() {
        let text = program(3);
        let expected = {
            let mut db = RootDatabase::default();
            db.add_lone_file("a.ram".into(), text.clone()).diagnostics(&db).to_vec()
        };
        for at in 1.. {
            let mut watched = Watched::new(Some(at));
            let file = watched.db.add_lone_file("a.ram".into(), text.clone());
            let snapshot = watched.db.analysis();
            watched.cancel.set(snapshot.cancellation_token()).expect("set once");
            match snapshot.diagnostics(file) {
                Err(_) => {
                    let next = watched.db.analysis();
                    let found = next.diagnostics(file).expect("nothing cancels the next check");
                    assert_eq!(found, expected, "cancelled at look {at}");
                }
                // Past the last look: nothing cancelled the check.
                Ok(found) => {
                    assert_eq!(found, expected);
                    assert!(at > 10, "a check of {text:?} looks only {} times", at - 1);
                    break;
                }
            }
        }
    }
}
