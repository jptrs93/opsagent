//! Both the outer header and individual tenant records use the same frame.
//! Only the outer header describes the grouping of a particular disk write.
use crate::{TenantId, invalid};
use crc_fast::{CrcAlgorithm, checksum};
use std::io::{self, Read};

pub(crate) const HEADER: usize = 10;
pub(crate) const OVERHEAD: usize = HEADER + 4;
pub(crate) const MAGIC: &[u8; 8] = b"BLKGROUP";
pub(crate) const ENTRY: usize = 32 + 8;
pub(crate) const GROUP_BASE: usize = OVERHEAD + MAGIC.len();
const FORMAT: u16 = 0;

fn crc(data: &[u8]) -> [u8; 4] {
    (checksum(CrcAlgorithm::Crc32Iscsi, data) as u32).to_le_bytes()
}

fn frame(version: u16, bytes: &mut Vec<u8>) -> io::Result<()> {
    let len = u32::try_from(bytes.len() - HEADER).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "block exceeds the frame length",
        )
    })?;
    bytes[..2].copy_from_slice(&version.to_le_bytes());
    bytes[2..6].copy_from_slice(&len.to_le_bytes());
    let header_crc = crc(&bytes[..6]);
    bytes[6..HEADER].copy_from_slice(&header_crc);
    bytes.extend_from_slice(&crc(&bytes[HEADER..]));
    Ok(())
}

/// Encoded and checksummed by the submitting thread.
#[derive(Debug)]
pub struct Record {
    pub(crate) tenant: TenantId,
    pub(crate) seq: u64,
    pub(crate) bytes: Vec<u8>,
}

impl Record {
    pub fn encode(
        tenant: TenantId,
        seq: u64,
        version: u16,
        encode: impl FnOnce(&mut Vec<u8>),
    ) -> io::Result<Self> {
        let mut bytes = vec![0; HEADER];
        encode(&mut bytes);
        frame(version, &mut bytes)?;
        Ok(Self { tenant, seq, bytes })
    }

    pub fn encoded_len(&self) -> usize {
        self.bytes.len()
    }

    pub fn version(&self) -> u16 {
        u16::from_le_bytes(self.bytes[..2].try_into().unwrap())
    }

    pub fn payload(&self) -> &[u8] {
        &self.bytes[HEADER..self.bytes.len() - 4]
    }

    pub(crate) fn group_bytes(&self) -> usize {
        ENTRY + self.bytes.len()
    }
}

pub(crate) fn outer_header(records: &[Record]) -> Vec<u8> {
    let mut header = Vec::with_capacity(GROUP_BASE + ENTRY * records.len());
    header.resize(HEADER, 0);
    header.extend_from_slice(MAGIC);
    for record in records {
        header.extend_from_slice(&record.tenant);
        header.extend_from_slice(&record.seq.to_le_bytes());
    }
    frame(FORMAT, &mut header).unwrap();
    header
}

// The caller supplies an independent end from the file size or the index.
// A corrupt length must never control allocation before the header is checked.
pub(crate) fn read_frame(
    input: &mut impl Read,
    available: u64,
    bytes: &mut Vec<u8>,
) -> io::Result<()> {
    bytes.resize(HEADER, 0);
    input.read_exact(bytes)?;
    if crc(&bytes[..6]) != bytes[6..] {
        return Err(invalid("bad frame header checksum"));
    }
    let len = u32::from_le_bytes(bytes[2..6].try_into().unwrap()) as usize;
    if (len + OVERHEAD) as u64 > available {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    bytes.resize(len + OVERHEAD, 0);
    input.read_exact(&mut bytes[HEADER..])?;
    if crc(&bytes[HEADER..HEADER + len]) != bytes[HEADER + len..] {
        return Err(invalid("bad frame payload checksum"));
    }
    Ok(())
}

pub(crate) fn entries(header: &[u8]) -> io::Result<impl Iterator<Item = (TenantId, u64)> + '_> {
    let body = &header[HEADER..header.len() - 4];
    let entries = body
        .strip_prefix(MAGIC)
        .ok_or_else(|| invalid("missing outer header magic"))?;
    if header[..2] != FORMAT.to_le_bytes() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "unknown outer header format",
        ));
    }
    if entries.is_empty() || !entries.len().is_multiple_of(ENTRY) {
        return Err(invalid("invalid outer header entries"));
    }
    Ok(entries.as_chunks::<ENTRY>().0.iter().map(|e| {
        (
            e[..32].try_into().unwrap(),
            u64::from_le_bytes(e[32..].try_into().unwrap()),
        )
    }))
}

pub(crate) fn verify(bytes: &[u8]) -> io::Result<()> {
    let len = bytes.len() - OVERHEAD;
    if crc(&bytes[..6]) != bytes[6..HEADER] || bytes[2..6] != (len as u32).to_le_bytes() {
        return Err(invalid("corrupt indexed frame header"));
    }
    if crc(&bytes[HEADER..HEADER + len]) != bytes[HEADER + len..] {
        return Err(invalid("corrupt indexed frame payload"));
    }
    Ok(())
}
