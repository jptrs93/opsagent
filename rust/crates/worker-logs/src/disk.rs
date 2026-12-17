use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    os::unix::fs::DirBuilderExt,
};
use time::{Date, OffsetDateTime};

pub(super) const DAY: i64 = 86_400_000;
pub(super) const BUCKET: i64 = 1_800_000;

pub(super) fn date(day: u32) -> io::Result<String> {
    let date = OffsetDateTime::from_unix_timestamp(i64::from(day) * 86400).map_err(error)?;
    Ok(format!(
        "{:04}{:02}{:02}",
        date.year(),
        date.month() as u8,
        date.day()
    ))
}
pub(super) fn parse_date(s: &str) -> Option<u32> {
    if s.len() != 8 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let date = Date::from_calendar_date(
        s[..4].parse().ok()?,
        s[4..6].parse::<u8>().ok()?.try_into().ok()?,
        s[6..].parse().ok()?,
    )
    .ok()?;
    (date.midnight().assume_utc().unix_timestamp() / 86400)
        .try_into()
        .ok()
}
pub(super) fn mkdir(dir: &Path) -> io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    // Persist the directory entries as well as the files we publish in them.
    let existing = dir.ancestors().skip(1).find(|path| path.is_dir());
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o750)
        .create(dir)?;
    for parent in dir.ancestors().skip(1) {
        let path = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        File::open(path)?.sync_all()?;
        if Some(parent) == existing {
            break;
        }
    }
    Ok(())
}
pub(super) fn names(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        other => other?,
    };
    let mut names = vec![];
    for e in entries {
        let e = e?;
        if !e.file_type()?.is_symlink()
            && let Ok(s) = e.file_name().into_string()
        {
            names.push(s)
        }
    }
    names.sort_unstable();
    Ok(names)
}
pub(super) fn digest(file: &mut File, size: u64) -> io::Result<[u8; 32]> {
    let mut sha = Sha256::new();
    if io::copy(file, &mut sha)? != size {
        return Err(io::Error::other("archive size mismatch"));
    }
    Ok(sha.finalize().into())
}
