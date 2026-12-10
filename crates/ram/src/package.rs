//! Finds the package a command works on, and reports what is wrong with it.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use hir::Origin;
use miette::{IntoDiagnostic, Result, WrapErr, miette};
use ram_diagnostics::{Diagnostic, DiagnosticKind};
use ram_ide::RootDatabase;
use ram_ide::prelude::*;

use crate::error::convert_errors;

/// A database that holds one package: the one a command works on.
pub struct Loaded {
    pub db: RootDatabase,
    pub package: Package,
}

/// Loads the package at `path`.
///
/// A file is a lone package of its own. A directory, or no path at all for
/// the current directory, is in the package of the nearest `ram.toml` at or
/// above it.
///
/// # Errors
///
/// If `path` does not exist, no `ram.toml` is found, or a file of the
/// package cannot be read.
pub fn load(path: Option<&Path>) -> Result<Loaded> {
    let start = std::path::absolute(path.unwrap_or_else(|| Path::new(".")))
        .into_diagnostic()
        .wrap_err("cannot find the current directory")?;
    let mut db = RootDatabase::default();
    if start.is_file() {
        let text = std::fs::read_to_string(&start)
            .into_diagnostic()
            .wrap_err_with(|| format!("cannot read `{}`", display(&start)))?;
        let file = db.add_lone_file(start, text);
        let package = file.package(&db).expect("a lone file is its own package");
        return Ok(Loaded { db, package });
    }
    if !start.is_dir() {
        return Err(miette!("`{}` is not a file or a directory", display(&start)));
    }
    let root = project_model::discover(&start).ok_or_else(|| {
        miette!(
            help = "pass a `.ram` file, or create a package with `ram init`",
            "no `{}` in `{}` or a directory above it",
            project_model::MANIFEST,
            display(&start),
        )
    })?;
    let files = project_model::load_package(&root)
        .into_diagnostic()
        .wrap_err_with(|| format!("cannot read the package at `{}`", display(&root)))?;
    let package = db.add_package_files(files);
    Ok(Loaded { db, package })
}

/// `path` relative to the current directory when it is under it, so that
/// reports name `src/main.ram` and not a long absolute path.
pub fn display(path: &Path) -> String {
    let relative = std::env::current_dir().ok().and_then(|dir| {
        let relative = path.strip_prefix(&dir).ok()?;
        Some(if relative.as_os_str().is_empty() { PathBuf::from(".") } else { relative.into() })
    });
    relative.as_deref().unwrap_or(path).display().to_string()
}

/// Every file of the package that a report can name: the manifest first,
/// then the modules sorted by path.
fn files(db: &dyn Db, package: Package) -> impl Iterator<Item = File> {
    package.manifest(db).iter().chain(package.files(db)).copied()
}

/// Prints to stderr the diagnostics that `keep` accepts, file by file, each
/// against the file's own text. Returns how many of them are errors.
pub fn report(db: &dyn Db, package: Package, keep: impl Fn(&Diagnostic) -> bool) -> usize {
    let mut errors = 0;
    for file in files(db, package) {
        let diagnostics: Vec<Diagnostic> =
            file.diagnostics(db).iter().filter(|it| keep(it)).cloned().collect();
        if diagnostics.is_empty() {
            continue;
        }
        errors += diagnostics.iter().filter(|it| it.kind == DiagnosticKind::Error).count();
        let report = convert_errors(&display(file.path(db)), file.text(db), diagnostics);
        eprintln!("{:?}", miette::Error::new(report));
    }
    errors
}

/// `text` of each module, under a header with its path when there are
/// several, so that `--ast` of a lone file prints only its tree.
pub fn per_module(db: &dyn Db, package: Package, text: impl Fn(File) -> String) -> String {
    let modules = package.files(db);
    let mut out = String::new();
    for &file in modules {
        if modules.len() > 1 {
            writeln!(out, "== {} ==", display(file.path(db))).unwrap();
        }
        out.push_str(&text(file));
    }
    out
}

/// Where the linker put each module, register and label.
pub fn link_map(db: &dyn Db, package: Package) -> String {
    let (body, map) = (package.linked_body(db), package.link_map(db));
    let mut out = String::from("segments:\n");
    for segment in map.segments() {
        let (start, end) = (segment.start, segment.start + segment.len);
        let path =
            if segment.path.is_root() { "(lone file)".into() } else { segment.path.to_string() };
        writeln!(out, "  {start:>4}..{end:<4} {path} ({})", display(segment.file.path(db)))
            .unwrap();
    }
    for (id, _) in body.instructions() {
        if let Origin::End { file } = map.origin(id) {
            let index = id.into_raw().into_u32();
            writeln!(
                out,
                "  {index:>4}       HALT the linker added after {}",
                display(file.path(db))
            )
            .unwrap();
        }
    }
    if !map.registers().is_empty() {
        out.push_str("registers:\n");
    }
    for register in map.registers() {
        let pinned = if register.pinned { ", pinned" } else { "" };
        let file = display(register.file.path(db));
        writeln!(out, "  {:>4}  {} ({file}{pinned})", register.register.index(), register.name)
            .unwrap();
    }
    if body.labels().len() > 0 {
        out.push_str("labels:\n");
    }
    for (_, label) in body.labels() {
        let target = label
            .target
            .map_or_else(|| "end".to_owned(), |it| it.into_raw().into_u32().to_string());
        writeln!(out, "  {target:>4}  {}", label.name).unwrap();
    }
    out
}

/// Creates the package `name` in a new directory of that name, with a
/// program that sums its input.
///
/// # Errors
///
/// If `name` is not a name a package can have, the directory exists and is
/// not empty, or a file cannot be written.
pub fn init(name: &str) -> Result<PathBuf> {
    if !ram_syntax::is_name(name) {
        return Err(miette!(
            help = "use a letter, then letters, digits or `_`",
            "`{name}` is not a valid package name",
        ));
    }
    let root = PathBuf::from(name);
    let occupied = std::fs::read_dir(&root).is_ok_and(|mut it| it.next().is_some());
    if occupied {
        return Err(miette!("`{name}` already exists and is not empty"));
    }
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a file in the package"))
            .and_then(|()| std::fs::write(&path, text))
            .into_diagnostic()
            .wrap_err_with(|| format!("cannot write `{}`", path.display()))
    };
    write(project_model::MANIFEST, &format!("[package]\nname = \"{name}\"\n"))?;
    write("src/main.ram", MAIN)?;
    Ok(root)
}

/// The program `ram init` starts a package with.
const MAIN: &str = "\
# Reads numbers until it reads 0, then writes their sum.
reg sum

next:   read 0
        jzero done
        add sum
        store sum
        jump next
done:   write sum
        halt
";

/// How many diagnostics a report found, as a phrase: `1 error`, `2 errors`.
pub fn errors(count: usize) -> String {
    if count == 1 { "1 error".to_owned() } else { format!("{count} errors") }
}
