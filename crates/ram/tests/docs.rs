//! Every `ram` code block in the docs validates with no errors.
//!
//! The blocks with a `title` in one `##` section are the files of one
//! package, with its `ram.toml` when the section shows one. A `ram` block
//! without a title is a lone file. A block in a plain fence is a fragment,
//! such as one `use` line, and is not checked.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ram_diagnostics::DiagnosticKind;
use ram_ide::RootDatabase;
use ram_ide::prelude::*;

/// A fenced block with a `ram` or `toml` language.
struct Block {
    language: String,
    title: Option<String>,
    text: String,
}

/// A `##` section of a page, and its blocks in order.
struct Section {
    heading: String,
    blocks: Vec<Block>,
}

fn sections(page: &str) -> Vec<Section> {
    let mut sections = vec![Section { heading: "(top)".to_owned(), blocks: Vec::new() }];
    let mut lines = page.lines();
    while let Some(line) = lines.next() {
        if let Some(heading) = line.strip_prefix("## ") {
            sections.push(Section { heading: heading.to_owned(), blocks: Vec::new() });
            continue;
        }
        let Some(info) = line.strip_prefix("```") else { continue };
        let mut text = String::new();
        for line in lines.by_ref().take_while(|it| *it != "```") {
            text.push_str(line);
            text.push('\n');
        }
        let (language, meta) = info.split_once(' ').unwrap_or((info, ""));
        let title = meta
            .split_once("title=\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(title, _)| title.to_owned());
        if matches!(language, "ram" | "toml") {
            let block = Block { language: language.to_owned(), title, text };
            sections.last_mut().unwrap().blocks.push(block);
        }
    }
    sections
}

fn pages(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            pages(&path, found);
        } else if path.extension().is_some_and(|it| it == "mdx") {
            found.push(path);
        }
    }
}

/// The errors of every file of `package`, one line each.
fn errors(db: &RootDatabase, package: Package, at: &str) -> String {
    let mut out = String::new();
    for &file in package.manifest(db).iter().chain(package.files(db)) {
        for diagnostic in file.diagnostics(db).iter().filter(|it| it.kind == DiagnosticKind::Error)
        {
            let path = file.path(db).display();
            writeln!(out, "{at}: {path}: {}", diagnostic.message).unwrap();
        }
    }
    out
}

#[test]
fn every_example_in_the_docs_validates() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/docs/content/docs");
    let mut found = Vec::new();
    pages(&docs, &mut found);
    found.sort();
    let (mut failures, mut checked) = (String::new(), 0);
    for page in found {
        let name = page.strip_prefix(&docs).unwrap().display().to_string();
        for section in sections(&std::fs::read_to_string(&page).unwrap()) {
            let at = format!("{name} § {}", section.heading);
            let mut db = RootDatabase::default();
            let (mut manifest, mut sources) = (None, Vec::new());
            for block in section.blocks {
                let path = block.title.as_deref().map(|title| Path::new("/doc").join(title));
                match (block.language.as_str(), path) {
                    ("toml", Some(path)) => {
                        manifest = Some(File::new(&db, path, block.text));
                    }
                    ("ram", Some(path)) => sources.push(File::new(&db, path, block.text)),
                    ("ram", None) => {
                        let file = db.add_lone_file("/doc/lone.ram".into(), block.text);
                        failures += &errors(&db, file.package(&db).unwrap(), &at);
                        checked += 1;
                    }
                    _ => {}
                }
            }
            if !sources.is_empty() {
                let manifest = manifest.unwrap_or_else(|| {
                    File::new(&db, "/doc/ram.toml".into(), "[package]\nname = \"doc\"\n".into())
                });
                let package = Package::with_files(&db, "/doc".into(), Some(manifest), sources);
                db.add_package(package);
                failures += &errors(&db, package, &at);
                checked += 1;
            }
        }
    }
    assert!(checked > 0, "no `ram` blocks found under {}", docs.display());
    assert!(failures.is_empty(), "examples in the docs have errors:\n{failures}");
}
