use crate::{
    invalid,
    object::{Part, ordered},
};
use blocklog::{Log, Reader, TenantId};
use std::{
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::FileExt,
    path::Path,
};

#[derive(Clone, Copy, Debug)]
pub enum Selection {
    All,
    Single,
    Tenant(TenantId),
}

/// Pass the directory of one physical history, with any mixture of compacted
/// and original objects. A recovered log starts a new physical history.
pub fn restore(source: &Path, output: &Path, selection: Selection) -> io::Result<Vec<TenantId>> {
    restore_with(source, output, selection, |_, _| Ok(()))
}

/// The host can verify signatures and rebuild materialisations beside the log
/// before the recovered directory becomes visible.
pub fn restore_with(
    source: &Path,
    output: &Path,
    selection: Selection,
    replay: impl FnOnce(&Path, &Reader) -> io::Result<()>,
) -> io::Result<Vec<TenantId>> {
    if output.try_exists()? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "restore requires a new directory",
        ));
    }
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let restored = tempfile::tempdir_in(parent)?;
    let mut parts = vec![];
    for entry in fs::read_dir(source)? {
        let name = entry?.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| invalid("invalid backup name"))?;
        if !name.starts_with('.') {
            parts.push(Part::parse(name)?);
        }
    }
    if parts.is_empty() {
        return Err(invalid("empty backup"));
    }
    assemble(source, restored.path(), ordered(parts))?;
    let log = Log::open(restored.path(), 128 << 20)?;
    let reader = log.reader();
    let tenants = reader.tenants();
    let (selected, log) = match selection {
        Selection::All => (restored, log),
        Selection::Single if tenants.len() == 1 => (restored, log),
        Selection::Single => return Err(invalid("expected a single tenant")),
        Selection::Tenant(id) => {
            let head = reader.head(&id);
            if head == 0 {
                return Err(invalid("tenant absent from backup"));
            }
            let selected = tempfile::tempdir_in(parent)?;
            let mut new_log = Log::open(selected.path(), 128 << 20)?;
            let mut records = Vec::new();
            let mut bytes = 0;
            for seq in 1..=head {
                let record = reader.get(id, seq)?;
                bytes += record.encoded_len();
                records.push(record);
                if bytes >= 16 << 20 || records.len() == 256 || seq == head {
                    new_log.append(&records)?;
                    records.clear();
                    bytes = 0;
                }
            }
            (selected, new_log)
        }
    };
    drop(reader);
    let reader = log.reader();
    replay(selected.path(), &reader)?;
    File::open(selected.path())?.sync_all()?;
    fs::rename(selected.path(), output)?;
    File::open(parent)?.sync_all()?;
    Ok(reader.tenants())
}

fn assemble(source: &Path, target: &Path, parts: Vec<Part>) -> io::Result<()> {
    let mut chunk = 0;
    let mut chunk_start = 0;
    let mut through = 0;
    let mut file: Option<File> = None;
    for part in parts {
        let span = part.span;
        if span.start > through {
            return Err(invalid("gap in backup coverage"));
        }
        if span.chunk != chunk {
            if span.chunk != chunk + 1 || span.start != through {
                return Err(invalid("nonconsecutive backup chunks"));
            }
            if let Some(f) = file {
                f.sync_all()?;
            }
            chunk = span.chunk;
            chunk_start = through;
            file = Some(
                File::options()
                    .create_new(true)
                    .read(true)
                    .write(true)
                    .open(target.join(format!("{chunk:020}.log")))?,
            );
        }
        if span.start.checked_sub(chunk_start) != Some(span.offset) {
            return Err(invalid("inconsistent chunk offset"));
        }
        let file = file.as_mut().unwrap();
        let data = part.decode(fs::read(source.join(part.name()))?)?;
        blocklog::validate_groups(&data)?;
        let overlap = (through.min(span.end) - span.start) as usize;
        if overlap != 0 {
            let mut prior = vec![0; overlap];
            file.read_exact_at(&mut prior, span.offset)?;
            if prior != data[..overlap] {
                return Err(invalid("conflicting backup overlap"));
            }
        }
        file.write_all(&data[overlap..])?;
        through = through.max(span.end);
    }
    file.unwrap().sync_all()
}
