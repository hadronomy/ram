//! `ram.toml`, the file that makes a directory a package.
//!
//! ```toml
//! [package]
//! name = "sorting"
//! entry = "src/main.ram"   # the default, may be left out
//! ```

use std::ops::Range;
use std::path::{Path, PathBuf};

use ram_syntax::{TextRange, TextSize};
use serde::Deserialize;
use smol_str::SmolStr;
use toml::Spanned;

use crate::{Db, File, ModulePath};

/// The entry of a package whose `ram.toml` names none.
pub const DEFAULT_ENTRY: &str = "src/main.ram";

/// What a valid `ram.toml` says, with the range of each value so that later
/// errors about it point at the key that set it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub name: SmolStr,
    pub name_range: TextRange,
    /// Relative to the package root.
    pub entry: PathBuf,
    /// `None` when the entry is the default.
    pub entry_range: Option<TextRange>,
}

/// Why `ram.toml` is not a valid manifest. The first error only: TOML
/// parsing stops at it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ManifestError {
    pub message: String,
    pub range: TextRange,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    package: RawPackage,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPackage {
    name: Spanned<String>,
    entry: Option<Spanned<String>>,
}

#[salsa::tracked]
impl File {
    /// The file read as a `ram.toml`.
    #[salsa::tracked(returns(ref))]
    pub fn manifest(self, db: &dyn Db) -> Result<Manifest, ManifestError> {
        parse(self.text(db))
    }
}

/// # Errors
///
/// If `text` is not TOML, has keys other than `package.name` and
/// `package.entry`, or one of them has a value no package can have.
pub fn parse(text: &str) -> Result<Manifest, ManifestError> {
    let raw: RawManifest = toml::from_str(text).map_err(|error| ManifestError {
        message: error.message().trim_end().to_owned(),
        range: error.span().map_or_else(|| range(0..text.len()), range),
    })?;
    let RawPackage { name, entry } = raw.package;

    if !ram_syntax::is_name(name.get_ref()) {
        return Err(ManifestError {
            message: format!(
                "`{}` is not a valid package name: use a letter, then letters, digits or `_`",
                name.get_ref()
            ),
            range: range(name.span()),
        });
    }

    let entry_range = entry.as_ref().map(|entry| range(entry.span()));
    let entry = entry.map_or_else(|| PathBuf::from(DEFAULT_ENTRY), |it| it.into_inner().into());
    // A made-up root is enough to check the shape of a relative path.
    let root = Path::new("/package");
    if entry.is_absolute() || ModulePath::of(&root.join("src"), &root.join(&entry)).is_err() {
        return Err(ManifestError {
            message: format!(
                "the entry `{}` must be a `.ram` file under `src`, with a module path",
                entry.display()
            ),
            range: entry_range.unwrap_or_else(|| range(0..text.len())),
        });
    }

    Ok(Manifest { name: name.get_ref().into(), name_range: range(name.span()), entry, entry_range })
}

fn range(range: Range<usize>) -> TextRange {
    let offset =
        |offset: usize| TextSize::try_from(offset).expect("ram.toml is shorter than 4 GiB");
    TextRange::new(offset(range.start), offset(range.end))
}

#[cfg(test)]
mod tests {
    use expect_test::{Expect, expect};

    use super::*;

    /// The manifest or the error, with the text each range covers.
    fn check(text: &str, expected: &Expect) {
        let at = |range: TextRange| &text[range];
        let actual = match parse(text) {
            Ok(manifest) => format!(
                "name {:?} at {:?}\nentry {:?} at {:?}\n",
                manifest.name,
                at(manifest.name_range),
                manifest.entry.display().to_string(),
                manifest.entry_range.map(at),
            ),
            Err(error) => format!("error {:?}\nat {:?}\n", error.message, at(error.range)),
        };
        expected.assert_eq(&actual);
    }

    #[test]
    fn the_entry_defaults_to_main() {
        check(
            "[package]\nname = \"sorting\"\n",
            &expect![[r#"
                name "sorting" at "\"sorting\""
                entry "src/main.ram" at None
            "#]],
        );
        check(
            "[package]\nname = \"sorting\"\nentry = \"src/app/start.ram\"\n",
            &expect![[r#"
                name "sorting" at "\"sorting\""
                entry "src/app/start.ram" at Some("\"src/app/start.ram\"")
            "#]],
        );
    }

    #[test]
    fn errors_point_at_the_key() {
        check(
            "[package]\nname = \"my-sort\"\n",
            &expect![[r#"
                error "`my-sort` is not a valid package name: use a letter, then letters, digits or `_`"
                at "\"my-sort\""
            "#]],
        );
        check(
            "[package]\nname = \"s\"\nentry = \"lib/main.ram\"\n",
            &expect![[r#"
                error "the entry `lib/main.ram` must be a `.ram` file under `src`, with a module path"
                at "\"lib/main.ram\""
            "#]],
        );
        check(
            "[package]\nname = \"s\"\nversion = \"1\"\n",
            &expect![[r#"
                error "unknown field `version`, expected `name` or `entry`"
                at "version"
            "#]],
        );
        check(
            "[package]\nname = 4\n",
            &expect![[r#"
                error "invalid type: integer `4`, expected a string"
                at "4"
            "#]],
        );
    }

    #[test]
    fn broken_toml_and_missing_keys_are_errors() {
        check(
            "[package\nname = \"s\"\n",
            &expect![[r#"
                error "unclosed table, expected `]`"
                at ""
            "#]],
        );
        check(
            "[package]\n",
            &expect![[r#"
                error "missing field `name`"
                at "[package]"
            "#]],
        );
        check(
            "",
            &expect![[r#"
                error "missing field `package`"
                at ""
            "#]],
        );
    }
}
