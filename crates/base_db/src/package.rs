//! Packages, and the module path of each file in one.

use std::fmt;
use std::path::{Component, Path, PathBuf};

use salsa::{Durability, Setter as _};
use smol_str::SmolStr;

use crate::{DEFAULT_ENTRY, Db, File};

/// A directory with a `ram.toml`, or one lone file.
///
/// Its fields change only when files are created, deleted or moved, never
/// while someone types, so they are set with [`Durability::MEDIUM`]. A query
/// that reads only medium inputs is not checked again after a keystroke.
#[salsa::input(debug)]
pub struct Package {
    /// The directory that holds `ram.toml`, or the lone file's directory.
    #[returns(ref)]
    pub root: PathBuf,
    /// `ram.toml`, or `None` for a lone file.
    pub manifest: Option<File>,
    /// Every `.ram` file under `src/`, sorted by path. A lone file is the
    /// only file of its package.
    #[returns(deref)]
    pub files: Vec<File>,
}

impl Package {
    /// A package with medium durability and its files sorted by path. Use it
    /// instead of `Package::new`.
    pub fn with_files(
        db: &dyn Db,
        root: PathBuf,
        manifest: Option<File>,
        mut files: Vec<File>,
    ) -> Self {
        sort_by_path(db, &mut files);
        Self::builder(root, manifest, files).durability(Durability::MEDIUM).new(db)
    }

    /// A package of the one file `file`, as `ram run lone.ram` sees it.
    pub fn lone(db: &dyn Db, file: File) -> Self {
        let root = file.path(db).parent().map_or_else(PathBuf::new, Path::to_path_buf);
        Self::with_files(db, root, None, vec![file])
    }

    /// Replaces the file list after files were created, deleted or moved,
    /// at the same durability [`Package::with_files`] gives.
    pub fn replace_files(self, db: &mut dyn Db, mut files: Vec<File>) {
        sort_by_path(db, &mut files);
        self.set_files(db).with_durability(Durability::MEDIUM).to(files);
    }

    /// The directory whose files are the package's modules.
    pub fn src(self, db: &dyn Db) -> PathBuf {
        self.root(db).join("src")
    }
}

/// Every package the tools know about. There is one per database: the
/// command line tool sets the package it runs, and the language server every
/// package of the workspace, plus a lone package for each open file outside
/// them.
#[salsa::input(singleton, debug)]
pub struct Workspace {
    #[returns(deref)]
    pub packages: Vec<Package>,
}

impl Workspace {
    /// Replaces the package list, at medium durability: packages come and go
    /// far less often than text changes.
    pub fn replace_packages(self, db: &mut dyn Db, packages: Vec<Package>) {
        self.set_packages(db).with_durability(Durability::MEDIUM).to(packages);
    }
}

#[salsa::tracked]
impl File {
    /// The package the file is a module of, or `None` when no package of the
    /// workspace has it. A file in two packages belongs to the first.
    #[salsa::tracked(returns(copy))]
    pub fn package(self, db: &dyn Db) -> Option<Package> {
        let workspace = Workspace::try_get(db)?;
        workspace.packages(db).iter().copied().find(|package| package.files(db).contains(&self))
    }
}

fn sort_by_path(db: &dyn Db, files: &mut [File]) {
    files.sort_by(|a, b| a.path(db).cmp(b.path(db)));
}

#[salsa::tracked]
impl Package {
    /// The file where the program starts: the manifest's entry, or the lone
    /// file. A broken manifest gives the default entry. `None` when no file
    /// of the package is at that path.
    #[salsa::tracked(returns(copy))]
    pub fn entry(self, db: &dyn Db) -> Option<File> {
        let Some(manifest) = self.manifest(db) else { return self.files(db).first().copied() };
        let entry = match manifest.manifest(db) {
            Ok(manifest) => self.root(db).join(&manifest.entry),
            Err(_) => self.root(db).join(DEFAULT_ENTRY),
        };
        self.files(db).iter().copied().find(|file| *file.path(db) == entry)
    }

    /// The module path of every file, in the order of [`Package::files`].
    #[salsa::tracked(returns(ref))]
    pub fn module_paths(self, db: &dyn Db) -> Vec<(File, Result<ModulePath, ModulePathError>)> {
        let files = self.files(db);
        if self.manifest(db).is_none() {
            // Nothing can import a lone file, so its module needs no name.
            return files.iter().map(|&file| (file, Ok(ModulePath::root()))).collect();
        }
        let src = self.src(db);
        files.iter().map(|&file| (file, ModulePath::of(&src, file.path(db)))).collect()
    }
}

/// Where a module sits in its package: `src/sort/insertion.ram` is
/// `sort::insertion`. The empty path is a lone file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModulePath(Box<[SmolStr]>);

impl ModulePath {
    pub fn root() -> Self {
        Self(Box::default())
    }

    /// The module path of `file`, relative to the `src` directory.
    ///
    /// Each directory and the file name without `.ram` must be a name that
    /// a `use` path can spell, so `src/2x.ram` and `src/my-lib/a.ram` have
    /// no module path.
    ///
    /// # Errors
    ///
    /// If `file` is not under `src`, does not end in `.ram`, or has a part
    /// that is not a name.
    pub fn of(src: &Path, file: &Path) -> Result<Self, ModulePathError> {
        let relative = file.strip_prefix(src).map_err(|_| ModulePathError::OutsideSrc)?;
        if relative.extension().is_none_or(|it| it != "ram") {
            return Err(ModulePathError::NotRam);
        }
        let parts = relative.with_extension("");
        parts
            .components()
            .map(|component| {
                let Component::Normal(part) = component else {
                    return Err(ModulePathError::OutsideSrc);
                };
                match part.to_str() {
                    Some(name) if ram_syntax::is_name(name) => Ok(SmolStr::new(name)),
                    _ => Err(ModulePathError::NotAName(part.to_string_lossy().into())),
                }
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub fn segments(&self) -> &[SmolStr] {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }
}

impl FromIterator<SmolStr> for ModulePath {
    fn from_iter<I: IntoIterator<Item = SmolStr>>(segments: I) -> Self {
        Self(segments.into_iter().collect())
    }
}

/// Prints the path as a `use` line spells it: `sort::insertion`.
impl fmt::Display for ModulePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, segment) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("::")?;
            }
            f.write_str(segment)?;
        }
        Ok(())
    }
}

/// Why a file in a package has no module path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ModulePathError {
    #[error("the file is not under the package's `src` directory")]
    OutsideSrc,
    #[error("the file name does not end in `.ram`")]
    NotRam,
    #[error("`{0}` is not a name, so no `use` path can reach this file")]
    NotAName(SmolStr),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> Result<String, ModulePathError> {
        ModulePath::of(Path::new("pkg/src"), Path::new(text)).map(|it| it.to_string())
    }

    #[test]
    fn directories_and_the_file_name_make_the_path() {
        assert_eq!(path("pkg/src/main.ram"), Ok("main".to_owned()));
        assert_eq!(path("pkg/src/sort/insertion.ram"), Ok("sort::insertion".to_owned()));
        // A file and a directory may share a name.
        assert_eq!(path("pkg/src/sort.ram"), Ok("sort".to_owned()));
        // `mod` is no keyword, so it is a module name like any other.
        assert_eq!(path("pkg/src/mod.ram"), Ok("mod".to_owned()));
    }

    #[test]
    fn every_part_must_be_a_name() {
        for (file, part) in [
            ("pkg/src/2x.ram", "2x"),
            ("pkg/src/my-lib/a.ram", "my-lib"),
            ("pkg/src/use.ram", "use"),
            ("pkg/src/a.b.ram", "a.b"),
            ("pkg/src/_a.ram", "_a"),
            ("pkg/src/é.ram", "é"),
        ] {
            assert_eq!(path(file), Err(ModulePathError::NotAName(part.into())), "{file}");
        }
    }

    #[test]
    fn files_outside_src_or_without_ram_have_no_path() {
        assert_eq!(path("pkg/main.ram"), Err(ModulePathError::OutsideSrc));
        assert_eq!(path("pkg/src/notes.txt"), Err(ModulePathError::NotRam));
        assert_eq!(path("pkg/src/main"), Err(ModulePathError::NotRam));
    }
}
