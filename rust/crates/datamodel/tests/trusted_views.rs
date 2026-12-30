//! A trusted index reads bytes without checking them. Only code that reads
//! this process's own output or its store may build one.
use std::{collections::BTreeSet, fs, path::Path};

const ALLOWED: &[&str] = &[
    "datamodel/src/authored.rs",
    "datamodel/src/operations.rs",
    "datamodel/src/redacted.rs",
    "datamodel/src/views.rs",
    "datamodel/src/views/domain.rs",
    "engine/src/lib.rs",
    "engine/src/store.rs",
    "engine/src/writer.rs",
];

fn scan(dir: &Path, crates: &Path, found: &mut BTreeSet<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if path.is_dir() {
            if !matches!(name, "tests" | "integration" | "target") {
                scan(&path, crates, found);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" {
            let text = fs::read_to_string(&path).unwrap();
            if text.contains("::trusted(") || text.contains("::trusted_ref(") {
                found.insert(path.strip_prefix(crates).unwrap().to_str().unwrap().into());
            }
        }
    }
}

#[test]
fn only_the_listed_files_index_bytes_without_validation() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(crates).unwrap() {
        let src = entry.unwrap().path().join("src");
        if src.is_dir() {
            scan(&src, crates, &mut found);
        }
    }
    let allowed: BTreeSet<String> = ALLOWED.iter().map(|v| (*v).into()).collect();
    assert_eq!(found, allowed);
}
