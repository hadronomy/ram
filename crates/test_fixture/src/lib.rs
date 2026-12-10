//! Packages written as one text, for tests.
//!
//! A fixture is a list of files, each after a `//- path` line:
//!
//! ```text
//! //- ram.toml
//! [package]
//! name = "sorting"
//! //- src/main.ram
//! use io::count
//! ```
//!
//! A fixture without a `ram.toml` is a lone file. Paths are relative to the
//! package root, which is `/package`.

use std::path::{Path, PathBuf};

use base_db::{Db, File, Package, Workspace};
use ram_core::InstructionSet;

/// The root of every fixture package.
pub const ROOT: &str = "/package";

/// A database with the standard instruction set and nothing else.
#[salsa::db]
#[derive(Clone)]
pub struct TestDb {
    storage: salsa::Storage<Self>,
    instruction_set: InstructionSet,
}

impl Default for TestDb {
    fn default() -> Self {
        let db = Self {
            storage: salsa::Storage::default(),
            instruction_set: InstructionSet::standard(),
        };
        Workspace::new(&db, Vec::new());
        db
    }
}

#[salsa::db]
impl salsa::Database for TestDb {}

#[salsa::db]
impl Db for TestDb {
    fn instruction_set(&self) -> &InstructionSet {
        &self.instruction_set
    }
}

/// The files of a fixture, as paths relative to the root and their text.
///
/// # Panics
///
/// If text comes before the first `//-` line.
pub fn files(fixture: &str) -> Vec<(PathBuf, String)> {
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    for line in fixture.split_inclusive('\n') {
        if let Some(path) = line.strip_prefix("//- ") {
            files.push((PathBuf::from(path.trim()), String::new()));
        } else {
            let (_, text) = files.last_mut().expect("a fixture starts with a `//- path` line");
            text.push_str(line);
        }
    }
    files
}

/// The package a fixture describes, added to the workspace.
pub fn package(db: &mut TestDb, fixture: &str) -> Package {
    let package = package_alone(db, fixture);
    let workspace = Workspace::get(db);
    let mut packages = workspace.packages(db).to_vec();
    packages.push(package);
    workspace.replace_packages(db, packages);
    package
}

fn package_alone(db: &TestDb, fixture: &str) -> Package {
    let root = Path::new(ROOT);
    let mut manifest = None;
    let mut sources = Vec::new();
    for (path, text) in files(fixture) {
        let file = File::new(db, root.join(&path), text);
        if path == Path::new("ram.toml") {
            manifest = Some(file);
        } else {
            sources.push(file);
        }
    }
    match manifest {
        Some(_) => Package::with_files(db, root.to_path_buf(), manifest, sources),
        None => {
            let [file] = sources[..] else { panic!("a fixture without ram.toml has one file") };
            Package::lone(db, file)
        }
    }
}

/// A file's path relative to the fixture root, for test output.
pub fn relative(db: &dyn Db, file: File) -> String {
    let path = file.path(db);
    path.strip_prefix(ROOT).unwrap_or(path).display().to_string()
}
