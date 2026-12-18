//! A zip archive of text files.
use flate2::{Compression, Crc, write::DeflateEncoder};
use std::io::Write;

const DEFLATE: u16 = 8;
const NEEDS: u16 = 20;
/// 1 January 1980, the first date the format can state.
const DATE: u16 = 0x21;

pub(crate) fn archive(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut table) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let mut crc = Crc::new();
        crc.update(data);
        let mut packed = DeflateEncoder::new(Vec::new(), Compression::best());
        packed.write_all(data).unwrap();
        let packed = packed.finish().unwrap();
        let mut entry = Vec::new();
        for field in [NEEDS, 0, DEFLATE, 0, DATE] {
            entry.extend(field.to_le_bytes());
        }
        for field in [crc.sum(), packed.len() as u32, data.len() as u32] {
            entry.extend(field.to_le_bytes());
        }
        entry.extend((name.len() as u16).to_le_bytes());
        entry.extend(0u16.to_le_bytes());

        table.extend(0x0201_4b50u32.to_le_bytes());
        table.extend(NEEDS.to_le_bytes());
        table.extend(&entry);
        table.extend([0; 10]);
        table.extend((out.len() as u32).to_le_bytes());
        table.extend(name.as_bytes());

        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(&entry);
        out.extend(name.as_bytes());
        out.extend(&packed);
    }
    let (start, count) = (out.len() as u32, files.len() as u16);
    out.extend(&table);
    out.extend(0x0605_4b50u32.to_le_bytes());
    for field in [0, 0, count, count] {
        out.extend(field.to_le_bytes());
    }
    out.extend((table.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}
