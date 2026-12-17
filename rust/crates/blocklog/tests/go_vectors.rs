//! The Go block log (backend/storage/blocklog) writes the same bytes for the
//! same groups. Its test reads the file this test checks.
use blocklog::{Log, Record};
use std::{fs, path::PathBuf};

fn record(tenant: u8, seq: u64) -> Record {
    Record::encode([tenant; 32], seq, tenant as u16, |out| {
        out.extend_from_slice(&[tenant, seq as u8])
    })
    .unwrap()
}

fn pinned() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../backend/storage/blocklog/testdata/rust-chunk.hex")
}

#[test]
fn go_log_bytes() {
    let dir = std::env::temp_dir().join(format!("blocklog-go-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut log = Log::open(&dir, 128 << 20).unwrap();
    log.append(&[record(2, 1), record(1, 1), record(2, 2)])
        .unwrap();
    log.append(&[record(1, 2)]).unwrap();
    drop(log);
    let bytes = fs::read(dir.join(format!("{:020}.log", 1))).unwrap();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    if std::env::var_os("BLOCKLOG_WRITE_VECTOR").is_some() {
        fs::write(pinned(), format!("{hex}\n")).unwrap();
    }
    let reader = Log::open(&dir, 128 << 20).unwrap().reader();
    assert_eq!(reader.head(&[1; 32]), 2);
    assert_eq!(reader.get([2; 32], 2).unwrap().payload(), [2, 2]);
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(hex, fs::read_to_string(pinned()).unwrap().trim());
}
