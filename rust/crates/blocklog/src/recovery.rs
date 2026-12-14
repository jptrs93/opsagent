//! Recover complete groups. A single torn write can damage any number of
//! records inside the final group, including records before intact ones.
use super::{Location, Reader, TenantId, chunk_path, create_chunk, frame, invalid};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    os::unix::fs::FileExt,
    path::Path,
    sync::Arc,
};

pub(super) fn open(dir: &Path, reader: &Reader) -> io::Result<(u64, Arc<File>, u64)> {
    let mut chunks = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "log") {
            let id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or_else(|| invalid("invalid chunk name"))?;
            if path != chunk_path(dir, id) {
                return Err(invalid("noncanonical chunk name"));
            }
            chunks.push(id);
        }
    }
    chunks.sort_unstable();
    let Some(&last) = chunks.last() else {
        return Ok((1, Arc::new(create_chunk(dir, 1)?), 0));
    };
    if last != chunks.len() as u64 || chunks[0] != 1 {
        return Err(invalid("missing log chunk"));
    }
    for chunk in 1..last {
        let file = Arc::new(File::open(chunk_path(dir, chunk))?);
        if scan(&file, chunk, reader, false)? == 0 {
            return Err(invalid("empty closed chunk"));
        }
    }
    let file = Arc::new(
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(chunk_path(dir, last))?,
    );
    // An interrupted roll can leave a new chunk visible before its
    // directory entry has been synced.
    File::open(dir)?.sync_all()?;
    let end = scan(&file, last, reader, true)?;
    Ok((last, file, end))
}

#[derive(Default)]
struct Group {
    header: Vec<u8>,
    record: Vec<u8>,
    entries: Vec<(TenantId, u64, usize)>,
}

impl Group {
    fn read(&mut self, input: &mut impl Read, available: u64) -> io::Result<u64> {
        self.entries.clear();
        frame::read_frame(input, available, &mut self.header)?;
        let mut len = self.header.len() as u64;
        for (tenant, seq) in frame::entries(&self.header)? {
            frame::read_frame(input, available - len, &mut self.record)?;
            len += self.record.len() as u64;
            self.entries.push((tenant, seq, self.record.len()));
        }
        Ok(len)
    }
}

/// A confirmed backup object must contain only complete outer blocks.
/// Unlike local crash recovery, a torn tail here is an error.
pub fn validate_groups(mut bytes: &[u8]) -> io::Result<()> {
    let mut group = Group::default();
    while !bytes.is_empty() {
        let remaining = bytes.len();
        group.read(&mut bytes, remaining as u64)?;
    }
    Ok(())
}

fn scan(file: &Arc<File>, chunk: u64, reader: &Reader, active: bool) -> io::Result<u64> {
    let size = file.metadata()?.len();
    let mut input = BufReader::new(file.as_ref());
    let mut group = Group::default();
    let mut last = None;
    let mut end = 0;
    let mut index = reader.index.write().unwrap();
    while end < size {
        let len = match group.read(&mut input, size - end) {
            Ok(len) => len,
            Err(err)
                if active
                    && matches!(
                        err.kind(),
                        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                    ) =>
            {
                if later_header(file, end, size)? {
                    return Err(invalid("damaged group followed by another outer header"));
                }
                file.set_len(end)?;
                file.sync_all()?;
                break;
            }
            Err(err) => return Err(err),
        };
        let mut offset = end + group.header.len() as u64;
        for &(tenant, seq, len) in &group.entries {
            let records = index.entry(tenant).or_default();
            if seq != records.len() as u64 + 1 {
                return Err(invalid("tenant sequence gap or duplicate"));
            }
            records.push(Location {
                file: file.clone(),
                offset,
                len,
            });
            offset += len as u64;
        }
        last = Some(end);
        end += len;
        reader.physical.record(chunk, file, end);
    }
    if active {
        // A process crash can leave an entire unflushed group in the OS cache.
        // Rewrite it before telling any engine which blocks survived.
        let mut file = file.as_ref();
        if let Some(start) = last {
            let mut bytes = vec![0; (end - start) as usize];
            file.read_exact_at(&mut bytes, start)?;
            file.seek(SeekFrom::Start(start))?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        } else {
            file.seek(SeekFrom::Start(end))?;
        }
    }
    Ok(end)
}

// Only used on a failed scan. The failed frame's length cannot be trusted,
// so search for the next independently checksummed outer header.
fn later_header(file: &File, start: u64, size: u64) -> io::Result<bool> {
    let mut pos = start + frame::HEADER as u64 + 1;
    let mut buf = vec![0; 64 * 1024];
    let mut header = Vec::new();
    while pos + frame::MAGIC.len() as u64 <= size {
        let n = buf.len().min((size - pos) as usize);
        file.read_exact_at(&mut buf[..n], pos)?;
        for (i, window) in buf[..n].windows(frame::MAGIC.len()).enumerate() {
            if window != frame::MAGIC {
                continue;
            }
            let offset = pos + i as u64 - frame::HEADER as u64;
            let mut input = file;
            input.seek(SeekFrom::Start(offset))?;
            match frame::read_frame(&mut input, size - offset, &mut header) {
                Ok(()) if frame::entries(&header).is_ok() => return Ok(true),
                Err(e)
                    if !matches!(
                        e.kind(),
                        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                    ) =>
                {
                    return Err(e);
                }
                _ => {}
            }
        }
        pos += (n + 1 - frame::MAGIC.len()) as u64;
    }
    Ok(false)
}
