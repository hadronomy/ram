//! A server for an editor that opened a folder with a package in it.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use lsp_types as lsp;

use crate::support::{TestServer, document, file_uri};

/// A package of two modules in a folder of its own: `main` jumps to `print`,
/// which `io` exports.
struct Package {
    root: PathBuf,
}

impl Package {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("ram-lsp-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        // The server reports paths as the OS spells them, and a temporary
        // directory can be behind a symbolic link, as on macOS.
        let root = root.canonicalize().unwrap();
        fs::write(root.join("ram.toml"), "[package]\nname = \"p\"\n").unwrap();
        fs::write(root.join("src/main.ram"), "use io::print\n        jump print\n").unwrap();
        fs::write(root.join("src/io.ram"), PUBLIC_IO).unwrap();
        Self { root }
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

const PUBLIC_IO: &str = "pub print: write =1\n        halt\n";
const PRIVATE_IO: &str = "print: write =1\n        halt\n";

const JUMP_ADVICE: &str = "1:8: this jump goes on in module `io`";
/// A private name does not come in, so the jump that uses it fails too.
const PRIVATE: [&str; 2] = ["0:4: `print` is private to `io`", "1:13: `print` is not defined"];

fn server(package: &Package) -> TestServer {
    TestServer::with_workspace(&package.root)
}

#[test]
fn the_server_asks_to_watch_modules_and_manifests() {
    let package = Package::new("watch");
    let server = server(&package);
    // The first diagnostics come after the registration, which the server
    // sends before anything else.
    let main = server.open_file(&package.path("src/main.ram"));
    server.diagnostics_settle(&main, &[JUMP_ADVICE]);
    let registrations = server.registrations.borrow();
    let options = registrations[0].register_options.clone().unwrap();
    let globs: Vec<&str> = options["watchers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|it| it["globPattern"].as_str())
        .collect();
    assert_eq!(registrations[0].method, "workspace/didChangeWatchedFiles");
    assert_eq!(globs, ["**/*.ram", "**/ram.toml"]);
}

#[test]
fn an_open_module_sees_what_the_rest_of_its_package_exports() {
    let package = Package::new("exports");
    let server = server(&package);
    let main = server.open_file(&package.path("src/main.ram"));
    server.diagnostics_settle(&main, &[JUMP_ADVICE]);
}

#[test]
fn a_change_on_disk_reaches_the_open_modules_that_import_it() {
    let package = Package::new("disk");
    let server = server(&package);
    let main = server.open_file(&package.path("src/main.ram"));
    server.diagnostics_settle(&main, &[JUMP_ADVICE]);

    fs::write(package.path("src/io.ram"), PRIVATE_IO).unwrap();
    server.file_changed(&package.path("src/io.ram"), lsp::FileChangeType::Changed);
    server.diagnostics_settle(&main, &PRIVATE);
}

#[test]
fn a_new_module_joins_its_package() {
    let package = Package::new("created");
    fs::write(package.path("src/main.ram"), "use extra::stop\n        jump stop\n").unwrap();
    let server = server(&package);
    let main = server.open_file(&package.path("src/main.ram"));
    server.diagnostics_settle(
        &main,
        &["0:4: `extra::stop` does not exist", "1:13: `stop` is not defined"],
    );

    fs::write(package.path("src/extra.ram"), "pub stop: halt\n").unwrap();
    server.file_changed(&package.path("src/extra.ram"), lsp::FileChangeType::Created);
    server.diagnostics_settle(&main, &["1:8: this jump goes on in module `extra`"]);
}

/// The editor has the newer text of an open document, so a read from disk
/// leaves it alone. Closing the document hands the file back to the disk.
#[test]
fn an_open_document_wins_over_the_disk_until_it_closes() {
    let package = Package::new("overlay");
    let server = server(&package);
    let main = server.open_file(&package.path("src/main.ram"));
    server.diagnostics_settle(&main, &[JUMP_ADVICE]);
    let io = file_uri(&package.path("src/io.ram"));
    server.open_uri(&io, PRIVATE_IO);
    server.diagnostics_settle(&main, &PRIVATE);

    server.file_changed(&package.path("src/io.ram"), lsp::FileChangeType::Changed);
    let after_read = server.next_diagnostics(&main, Duration::from_secs(10));
    assert_eq!(after_read.unwrap(), PRIVATE);

    server.notify::<lsp::DidCloseTextDocumentNotification>(lsp::DidCloseTextDocumentParams {
        text_document: document(&io),
    });
    server.diagnostics_settle(&main, &[JUMP_ADVICE]);
}

/// A file outside every package is a package of its own, as without a
/// workspace.
#[test]
fn a_file_outside_the_packages_stands_alone() {
    let package = Package::new("lone");
    let path: &Path = &package.root.join("scratch.ram");
    fs::write(path, "STORE =1\n").unwrap();
    let server = server(&package);
    let scratch = server.open_file(path);
    server.diagnostics_settle(&scratch, &["0:0: STORE does not take immediate operands"]);
}

/// Go to definition lands in the module that defines the name, and a rename
/// edits every module that names it.
#[test]
fn navigation_and_rename_cross_modules() {
    let package = Package::new("cross");
    let server = server(&package);
    let main = server.open_file(&package.path("src/main.ram"));
    server.diagnostics_settle(&main, &[JUMP_ADVICE]);
    let io = file_uri(&package.path("src/io.ram"));
    // The `print` in `jump print`.
    let at = lsp::TextDocumentPositionParams {
        text_document: document(&main),
        position: lsp::Position { line: 1, character: 14 },
    };

    let definition = server.request::<lsp::DefinitionRequest>(lsp::DefinitionParams {
        text_document_position_params: at.clone(),
        work_done_progress_params: lsp::WorkDoneProgressParams::default(),
        partial_result_params: lsp::PartialResultParams::default(),
    });
    let Some(lsp::DefinitionResponse::Definition(lsp::Definition::Location(location))) = definition
    else {
        panic!("one location, not {definition:?}")
    };
    assert_eq!(location.uri, io);
    assert_eq!(location.range.start, lsp::Position { line: 0, character: 4 });

    let edit = server.request::<lsp::RenameRequest>(lsp::RenameParams {
        text_document_position_params: at,
        new_name: "show".to_owned(),
        work_done_progress_params: lsp::WorkDoneProgressParams::default(),
    });
    let mut changed: Vec<(String, usize)> = edit
        .unwrap()
        .changes
        .unwrap()
        .into_iter()
        .map(|(uri, edits)| (uri.0.rsplit('/').next().unwrap().to_owned(), edits.len()))
        .collect();
    changed.sort();
    assert_eq!(changed, [("io.ram".to_owned(), 1), ("main.ram".to_owned(), 2)]);
}
