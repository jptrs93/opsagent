use crate::error::CorruptReason;
use crc_fast::{CrcAlgorithm, Digest as Crc};

pub(crate) const CHECKSUM: usize = 8;

pub(crate) fn extend_checksum(checksum: u64, bytes: &[u8]) -> u64 {
    let mut digest = Crc::new_with_init_state(CrcAlgorithm::Crc64Xz, !checksum);
    digest.update(bytes);
    digest.finalize()
}

pub(crate) fn checked(page: &[u8]) -> Result<&[u8], CorruptReason> {
    let (checksum, rest) = page.split_at(CHECKSUM);
    let checksum = u64::from_le_bytes(checksum.try_into().expect("8 bytes"));
    if extend_checksum(0, rest) != checksum {
        return Err(CorruptReason::Checksum);
    }
    Ok(rest)
}
