//! The thread that reads the disk, so the main loop never waits on it.
//!
//! One thread does every read, in the order the main loop asked for them.
//! A slow scan therefore never lands after a later read and puts old text
//! back.

use std::path::PathBuf;

use crossbeam_channel::{Receiver, Sender};
use project_model::PackageFiles;
use tracing::warn;

use crate::state::Task;

/// What the main loop wants read.
pub(crate) enum Load {
    /// Find every package under these folders, and read all their files.
    Scan(Vec<PathBuf>),
    /// Read these files again.
    Read(Vec<PathBuf>),
}

/// What the disk said.
pub(crate) enum Loaded {
    Scanned(Vec<PackageFiles>),
    /// Each file's text, or `None` for a file that is gone.
    Read(Vec<(PathBuf, Option<String>)>),
}

/// Serves loads until the main loop drops its sender.
pub(crate) fn run(loads: &Receiver<Load>, tasks: &Sender<Task>) {
    for load in loads {
        let loaded = match load {
            Load::Scan(folders) => Loaded::Scanned(scan(&folders)),
            Load::Read(paths) => Loaded::Read(
                paths
                    .into_iter()
                    .map(|path| {
                        let text = std::fs::read_to_string(&path).ok();
                        (path, text)
                    })
                    .collect(),
            ),
        };
        if tasks.send(Task::Loaded(loaded)).is_err() {
            return;
        }
    }
}

/// The packages under `folders`. A package that cannot be read is left out
/// and logged: the rest of the workspace still works.
fn scan(folders: &[PathBuf]) -> Vec<PackageFiles> {
    let roots = folders.iter().flat_map(|folder| {
        project_model::find_packages(folder).unwrap_or_else(|error| {
            warn!(folder = %folder.display(), %error, "cannot look for packages");
            Vec::new()
        })
    });
    roots
        .filter_map(|root| {
            project_model::load_package(&root)
                .inspect_err(|error| {
                    warn!(root = %root.display(), %error, "cannot read a package");
                })
                .ok()
        })
        .collect()
}
