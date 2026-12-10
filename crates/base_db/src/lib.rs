//! The inputs of the query database, and the trait every query takes.
//!
//! [`File`] and [`Package`] are the inputs. Every other value is a query
//! result: salsa memoizes it, records what it read, and computes it again only
//! when one of those reads changed. [`File::parse`] is the first query; the
//! crates above add theirs as extension traits on the inputs.
//!
//! Nothing here reads the disk. Whoever owns the database reads files and
//! sets the inputs, so every query sees one consistent snapshot.

mod manifest;
mod package;

use std::path::PathBuf;

use ram_core::InstructionSet;
use ram_syntax::Parse;

pub use crate::manifest::{DEFAULT_ENTRY, Manifest, ManifestError};
pub use crate::package::{ModulePath, ModulePathError, Package, Workspace};

/// A source file. Setting its text starts a new revision.
#[salsa::input(debug)]
pub struct File {
    #[returns(ref)]
    pub path: PathBuf,
    #[returns(deref)]
    pub text: String,
}

/// The environment queries run in.
///
/// Files are salsa inputs. This trait holds what stays fixed for the life of
/// a database, so a query never reads state that salsa cannot track.
#[salsa::db]
pub trait Db: salsa::Database {
    /// The standard instructions, plus those of the plugins loaded at start-up.
    fn instruction_set(&self) -> &InstructionSet;
}

/// Stops the query this thread is in if a write waits for it.
///
/// Salsa looks for a waiting write only when a query starts, so a query
/// that runs long calls this in its loops to stop sooner. The unwind
/// carries [`salsa::Cancelled`] up to whoever started the outermost query.
/// Outside a query it does nothing.
pub fn checkpoint() {
    salsa::with_attached_database(salsa::Database::unwind_if_revision_cancelled);
}

#[salsa::tracked]
impl File {
    /// The syntax tree of the file. Parsing never fails.
    ///
    /// New text never parses to an equal tree, so `no_eq` skips a comparison
    /// that could only fail.
    #[salsa::tracked(returns(ref), no_eq)]
    pub fn parse(self, db: &dyn Db) -> Parse {
        ram_syntax::parse_with(self.text(db), &mut checkpoint)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use salsa::Setter as _;

    use super::*;

    #[salsa::db]
    #[derive(Clone, Default)]
    struct TestDb {
        storage: salsa::Storage<Self>,
        instruction_set: InstructionSet,
    }

    #[salsa::db]
    impl salsa::Database for TestDb {}

    #[salsa::db]
    impl Db for TestDb {
        fn instruction_set(&self) -> &InstructionSet {
            &self.instruction_set
        }
    }

    #[test]
    fn the_parse_follows_the_text() {
        let mut db = TestDb::default();
        let file = File::new(&db, "a.ram".into(), "LOAD =1\n".into());
        assert_eq!(file.parse(&db).syntax().to_string(), "LOAD =1\n");

        file.set_text(&mut db).to("HALT\n".into());
        assert_eq!(file.parse(&db).syntax().to_string(), "HALT\n");
    }

    #[test]
    fn a_package_names_its_files_by_path() {
        let mut db = TestDb::default();
        let file = |db: &TestDb, path: &str| File::new(db, path.into(), String::new());
        let (main, io, bad) =
            (file(&db, "p/src/main.ram"), file(&db, "p/src/io.ram"), file(&db, "p/src/2x.ram"));
        let manifest = file(&db, "p/ram.toml");
        let package = Package::with_files(&db, "p".into(), Some(manifest), vec![main, io, bad]);
        let paths = |db: &TestDb| -> Vec<(String, Result<String, ModulePathError>)> {
            package
                .module_paths(db)
                .iter()
                .map(|(file, path)| {
                    (
                        file.path(db).display().to_string(),
                        path.as_ref().map(ToString::to_string).map_err(Clone::clone),
                    )
                })
                .collect()
        };
        assert_eq!(
            paths(&db),
            [
                ("p/src/2x.ram".to_owned(), Err(ModulePathError::NotAName("2x".into()))),
                ("p/src/io.ram".to_owned(), Ok("io".to_owned())),
                ("p/src/main.ram".to_owned(), Ok("main".to_owned())),
            ]
        );

        let sort = file(&db, "p/src/sort/insertion.ram");
        package.replace_files(&mut db, vec![sort, main]);
        assert_eq!(
            paths(&db),
            [
                ("p/src/main.ram".to_owned(), Ok("main".to_owned())),
                ("p/src/sort/insertion.ram".to_owned(), Ok("sort::insertion".to_owned())),
            ]
        );
    }

    #[test]
    fn the_entry_comes_from_the_manifest() {
        let mut db = TestDb::default();
        let main = File::new(&db, "p/src/main.ram".into(), String::new());
        let start = File::new(&db, "p/src/start.ram".into(), String::new());
        let manifest = File::new(&db, "p/ram.toml".into(), "[package]\nname = \"p\"\n".into());
        let package = Package::with_files(&db, "p".into(), Some(manifest), vec![main, start]);
        assert_eq!(package.entry(&db), Some(main));

        manifest
            .set_text(&mut db)
            .to("[package]\nname = \"p\"\nentry = \"src/start.ram\"\n".into());
        assert_eq!(package.entry(&db), Some(start));

        manifest.set_text(&mut db).to("[package]\nname = \"p\"\nentry = \"src/gone.ram\"\n".into());
        assert_eq!(package.entry(&db), None);

        // A broken manifest still runs the default entry.
        manifest.set_text(&mut db).to("[package\n".into());
        assert_eq!(package.entry(&db), Some(main));
    }

    #[test]
    fn a_lone_file_is_the_root_module() {
        let db = TestDb::default();
        let file = File::new(&db, "dir/my-program.ram".into(), String::new());
        let package = Package::lone(&db, file);
        assert_eq!(package.root(&db), Path::new("dir"));
        assert_eq!(package.module_paths(&db), &[(file, Ok(ModulePath::root()))]);
        assert_eq!(package.entry(&db), Some(file));
    }
}
