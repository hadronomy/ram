//! The inputs of the query database, and the trait every query takes.
//!
//! A [`File`] is the only input. Every other value is a query result: salsa
//! memoizes it, records what it read, and computes it again only when one of
//! those reads changed. [`File::parse`] is the first query; the crates above
//! add theirs as `FileExt` traits on [`File`].

use std::path::PathBuf;

use ram_core::InstructionSet;
use ram_syntax::Parse;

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
}
