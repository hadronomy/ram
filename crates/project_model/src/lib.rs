//! Finds packages on disk and reads their files.
//!
//! This is the only crate that walks directories. The database never reads
//! the disk: a tool calls [`load_package`] and turns what it returns into
//! salsa inputs, so every query sees one snapshot.

use std::io;
use std::path::{Path, PathBuf};

/// The file whose directory is a package.
pub const MANIFEST: &str = "ram.toml";

/// The text of every file of a package, as read from disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageFiles {
    /// The directory that holds [`MANIFEST`].
    pub root: PathBuf,
    /// The manifest's path and text.
    pub manifest: (PathBuf, String),
    /// Each `.ram` file under `root/src`, sorted by path.
    pub sources: Vec<(PathBuf, String)>,
}

/// The nearest directory, from `start` up, that holds a [`MANIFEST`].
pub fn discover(start: &Path) -> Option<PathBuf> {
    start.ancestors().find(|dir| dir.join(MANIFEST).is_file()).map(Path::to_path_buf)
}

/// The root of every package under `folder`, sorted, skipping what
/// `.gitignore` files exclude. A package inside another is a package of its
/// own.
///
/// # Errors
///
/// If the walk fails.
pub fn find_packages(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut roots = Vec::new();
    for entry in ignore::WalkBuilder::new(folder).require_git(false).build() {
        let entry = entry.map_err(io::Error::other)?;
        let is_manifest =
            entry.file_name() == MANIFEST && entry.file_type().is_some_and(|it| !it.is_dir());
        if let Some(root) = entry.path().parent().filter(|_| is_manifest) {
            roots.push(root.to_path_buf());
        }
    }
    roots.sort();
    Ok(roots)
}

/// Reads the manifest and every `.ram` file under `src` of the package at
/// `root`.
///
/// The walk skips hidden files and what `.gitignore` files exclude, the same
/// files `git` would leave out, so a build output or editor backup under
/// `src` never becomes a module.
///
/// # Errors
///
/// If the manifest or a source file cannot be read, or the walk fails.
pub fn load_package(root: &Path) -> io::Result<PackageFiles> {
    let manifest_path = root.join(MANIFEST);
    let manifest = std::fs::read_to_string(&manifest_path)?;
    let src = root.join("src");
    let mut sources = Vec::new();
    if src.is_dir() {
        for entry in ignore::WalkBuilder::new(&src).require_git(false).build() {
            let entry = entry.map_err(io::Error::other)?;
            let path = entry.path();
            let is_file = entry.file_type().is_some_and(|it| !it.is_dir());
            if is_file && path.extension().is_some_and(|it| it == "ram") {
                sources.push((path.to_path_buf(), std::fs::read_to_string(path)?));
            }
        }
    }
    sources.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(PackageFiles { root: root.to_path_buf(), manifest: (manifest_path, manifest), sources })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("project_model-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn discover_finds_the_nearest_manifest() {
        let root = temp_dir("discover");
        fs::create_dir_all(root.join("src/sort")).unwrap();
        fs::write(root.join(MANIFEST), "").unwrap();
        assert_eq!(discover(&root.join("src/sort")), Some(root.clone()));
        assert_eq!(discover(&root), Some(root.clone()));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn find_packages_finds_every_manifest_below_a_folder() {
        let root = temp_dir("find");
        for dir in ["a", "b/nested", "ignored"] {
            fs::create_dir_all(root.join(dir)).unwrap();
            fs::write(root.join(dir).join(MANIFEST), "").unwrap();
        }
        fs::write(root.join(".gitignore"), "ignored/\n").unwrap();
        let roots = find_packages(&root).unwrap();
        let roots: Vec<_> = roots.iter().map(|it| it.strip_prefix(&root).unwrap()).collect();
        assert_eq!(roots, [Path::new("a"), Path::new("b/nested")]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn load_package_reads_sources_under_src_and_skips_ignored_files() {
        let root = temp_dir("load");
        fs::create_dir_all(root.join("src/sort")).unwrap();
        fs::write(root.join(MANIFEST), "[package]\nname = \"p\"\n").unwrap();
        fs::write(root.join("src/main.ram"), "HALT\n").unwrap();
        fs::write(root.join("src/sort/insertion.ram"), "HALT\n").unwrap();
        fs::write(root.join("src/notes.txt"), "").unwrap();
        fs::write(root.join("src/.hidden.ram"), "").unwrap();
        fs::write(root.join("src/.gitignore"), "old.ram\n").unwrap();
        fs::write(root.join("src/old.ram"), "").unwrap();
        fs::write(root.join("outside.ram"), "").unwrap();

        let files = load_package(&root).unwrap();
        let paths: Vec<_> =
            files.sources.iter().map(|(path, _)| path.strip_prefix(&root).unwrap()).collect();
        assert_eq!(paths, [Path::new("src/main.ram"), Path::new("src/sort/insertion.ram")]);
        assert_eq!(files.manifest.0, root.join(MANIFEST));
        fs::remove_dir_all(&root).unwrap();
    }
}
