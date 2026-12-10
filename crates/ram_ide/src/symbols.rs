//! The outline of a file: its labels.

use base_db::{Db, File};

use crate::navigation::NavigationTarget;

/// Every label, in source order. A name defined twice appears once, at its
/// first definition, as in the body.
pub(crate) fn symbols(db: &dyn Db, file: File) -> Vec<NavigationTarget> {
    let Some(module) = crate::module_of(db, file) else { return Vec::new() };
    let source_map = module.source_map(db);
    let root = file.parse(db).syntax();
    module
        .body(db)
        .labels()
        .map(|(id, label)| {
            let definition = source_map[id];
            NavigationTarget {
                file,
                name: label.name.to_string(),
                full_range: definition.range(),
                focus_range: crate::navigation::name_range(root, definition),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RootDatabase;

    #[test]
    fn lists_each_label_once() {
        let text = "start: READ 1\nloop: JGTZ loop\nstart: HALT\nend:\n";
        let mut db = RootDatabase::default();
        let file = db.add_lone_file("a.ram".into(), text.into());
        let found: Vec<(String, &str)> =
            symbols(&db, file).into_iter().map(|it| (it.name, &text[it.focus_range])).collect();
        assert_eq!(
            found,
            [("start".to_owned(), "start"), ("loop".to_owned(), "loop"), ("end".to_owned(), "end")]
        );
    }
}
