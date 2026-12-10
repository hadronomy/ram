//! A package of one file links to exactly its module body: the same
//! instructions and labels, in the same order. A lone file has no names to
//! link, so linking must change nothing.

use base_db::{File, Package};
use hir::{Module, PackageExt as _};
use proptest::prelude::*;
use proptest::sample::select;
use test_fixture::TestDb;

const LABELS: &[&str] = &["loop", "end", "x"];
const MNEMONICS: &[&str] = &["LOAD", "store", "ADD", "JUMP", "jgtz", "HALT", "READ", "WRITE"];
const OPERANDS: &[&str] = &[
    "", "=3", "=-7", "0", "1", "65536", "*2", "2[3]", "x[5]", "1[x]", "*loop", "=end", "loop",
    "end", "nowhere",
];

fn line() -> impl Strategy<Value = String> {
    let instruction = (prop::option::of(select(LABELS)), select(MNEMONICS), select(OPERANDS))
        .prop_map(|(label, mnemonic, operand)| {
            let label = label.map_or_default(|it| format!("{it}: "));
            format!("{label}{mnemonic} {operand}")
        });
    prop_oneof![
        6 => instruction,
        1 => select(LABELS).prop_map(|label| format!("{label}:")),
        1 => Just("# a note".to_owned()),
    ]
}

proptest! {
    #[test]
    fn a_lone_file_links_to_its_module_body(lines in prop::collection::vec(line(), 0..24)) {
        let text = lines.join("\n") + "\n";
        let db = TestDb::default();
        let file = File::new(&db, "program.ram".into(), text.clone());
        let package = Package::lone(&db, file);
        let module = Module { package, file }.body(&db).display(&db).to_string();
        prop_assert_eq!(package.linked_body(&db).display().to_string(), module);
    }
}
