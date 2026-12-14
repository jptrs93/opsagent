use super::*;
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

pub(super) struct Dir(pub PathBuf);

impl Dir {
    pub(super) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "blocklog-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn first(&self) -> PathBuf {
        chunk_path(&self.0, 1)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}

pub(super) fn record(tenant: u8, seq: u64) -> Record {
    Record::encode([tenant; 32], seq, tenant as u16, |out| {
        out.extend_from_slice(&[tenant, seq as u8])
    })
    .unwrap()
}

#[test]
fn rolls_only_between_groups_and_rebuilds_the_index() -> io::Result<()> {
    let dir = Dir::new();
    let mut log = Log::open(&dir.0, 1)?;
    assert!(Log::open(&dir.0, 1).is_err());
    let reader = log.reader();
    log.append(&[record(2, 1), record(1, 1), record(2, 2)])?;
    assert_eq!(reader.get([2; 32], 2)?.payload(), [2, 2]);
    assert_eq!(reader.head(&[1; 32]), 1);
    assert!(log.append(&[record(2, 4)]).is_err());
    assert_eq!(reader.head(&[2; 32]), 2);
    log.append(&[record(1, 2)])?;
    assert!(chunk_path(&dir.0, 2).exists());
    assert!(!chunk_path(&dir.0, 3).exists());
    drop(log);
    let mut log = Log::open(&dir.0, 4096)?;
    let reader = log.reader();
    assert_eq!(reader.head(&[2; 32]), 2);
    assert_eq!(reader.get([1; 32], 2)?.version(), 1);
    log.append(&[record(1, 3)])?;
    assert_eq!(reader.get([1; 32], 3)?.payload(), [1, 3]);
    assert_eq!(reader.get([2; 32], 1)?.payload(), [2, 1]);
    Ok(())
}

#[test]
fn every_torn_suffix_drops_the_entire_last_group() -> io::Result<()> {
    let dir = Dir::new();
    let mut log = Log::open(&dir.0, 4096)?;
    log.append(&[record(1, 1)])?;
    let end = log.end as usize;
    log.append(&[record(1, 2), record(2, 1)])?;
    drop(log);
    let bytes = fs::read(dir.first())?;
    for cut in end..bytes.len() {
        fs::write(dir.first(), &bytes[..cut])?;
        let mut log = Log::open(&dir.0, 4096)?;
        assert_eq!(log.reader.head(&[1; 32]), 1, "cut {cut}");
        assert_eq!(log.reader.head(&[2; 32]), 0);
        assert_eq!(fs::read(dir.first())?, &bytes[..end]);
        if cut == bytes.len() - 1 {
            log.append(&[record(1, 2)])?;
            assert_eq!(log.reader.get([1; 32], 2)?.payload(), [1, 2]);
        }
    }
    Ok(())
}

#[test]
fn corrupt_record_followed_by_good_record_in_same_last_group_is_torn() -> io::Result<()> {
    let dir = Dir::new();
    let mut log = Log::open(&dir.0, 4096)?;
    let group = [record(1, 1), record(2, 1)];
    log.append(&group)?;
    drop(log);
    let mut bytes = fs::read(dir.first())?;
    bytes[frame::outer_header(&group).len() + frame::HEADER] ^= 1;
    fs::write(dir.first(), bytes)?;
    let log = Log::open(&dir.0, 4096)?;
    assert_eq!(log.end, 0);
    assert_eq!(log.reader.head(&[2; 32]), 0);
    Ok(())
}

#[test]
fn damage_before_another_group_is_never_truncated() -> io::Result<()> {
    let dir = Dir::new();
    let mut log = Log::open(&dir.0, 4096)?;
    log.append(&[record(1, 1)])?;
    let end = log.end as usize;
    log.append(&[record(1, 2)])?;
    drop(log);
    let original = fs::read(dir.first())?;
    for i in 0..end {
        let mut bytes = original.clone();
        bytes[i] ^= 1;
        fs::write(dir.first(), &bytes)?;
        assert!(Log::open(&dir.0, 4096).is_err(), "byte {i}");
        assert_eq!(fs::read(dir.first())?, bytes);
    }
    Ok(())
}

#[test]
fn missing_or_torn_closed_chunk_is_fatal() -> io::Result<()> {
    let dir = Dir::new();
    let mut log = Log::open(&dir.0, 1)?;
    log.append(&[record(1, 1)])?;
    log.append(&[record(2, 1)])?;
    drop(log);
    fs::write(dir.first(), [1, 2])?;
    assert!(Log::open(&dir.0, 1).is_err());
    assert_eq!(fs::read(dir.first())?, [1, 2]);
    fs::remove_file(dir.first())?;
    assert!(Log::open(&dir.0, 1).is_err());
    Ok(())
}

#[test]
fn failed_append_cannot_advance_the_index_or_be_retried() -> io::Result<()> {
    let dir = Dir::new();
    let mut log = Log::open(&dir.0, 4096)?;
    log.append(&[record(1, 1)])?;
    log.file = Arc::new(File::open(dir.first())?);
    assert!(log.append(&[record(1, 2)]).is_err());
    assert_eq!(log.reader.head(&[1; 32]), 1);
    assert!(log.append(&[record(1, 2)]).is_err());
    Ok(())
}

#[test]
fn indexed_reads_check_the_payload_again() -> io::Result<()> {
    let dir = Dir::new();
    let mut log = Log::open(&dir.0, 4096)?;
    log.append(&[record(1, 1)])?;
    log.file.write_all_at(&[0], log.end - 5)?;
    assert_eq!(
        log.reader.get([1; 32], 1).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    Ok(())
}
