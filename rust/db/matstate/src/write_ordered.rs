use crate::buffer::{Kind, PagePool, WriteBuffer, writable};
use crate::error::{Corrupt, Error};
use crate::page::PageFile;
use crate::pages::{
    sealed_chunk_roots::{ChunkRootParts, ROOTS, Scheme},
    series_root::{INLINE, OPEN_DATA_PAGES, SeriesRootPage},
    write_ordered_data::{BLOB, WriteOrdered, WriteOrderedDataPage},
};
use crate::record::{self, Record};
use datamodel::codec::Reader;

// Take whole records up to the chunk limit. A single oversized record
// occupies a sealed chunk of its own.
fn chunk_size(records: &[Record], mut length: usize, limit: usize) -> (usize, usize) {
    for (i, record) in records.iter().enumerate() {
        let end = length + record.framed_length();
        if end > limit && length != 0 {
            return (i, length);
        }
        length = end;
    }
    (records.len(), length)
}

// Only spills and compactions need staging. A spill first uses any
// space left in the previous data page.
struct Tail {
    bytes: Vec<u8>,
    starts: Vec<(usize, u64)>,
    preceding: u64,
}

impl Tail {
    fn new(
        inline: &[u8],
        start: usize,
        preceding: u64,
        records: &[Record],
        length: usize,
        gap: usize,
    ) -> Self {
        let mut bytes = vec![0; length];
        bytes[..inline.len()].copy_from_slice(inline);
        let mut starts = Vec::with_capacity(records.len() + 1);
        // The old inline bytes fit on one page, but filling the gap can
        // split them. Locate the first start on either side of that cut.
        let mut rest = Reader::new(&inline[start..]);
        while !rest.is_empty() {
            let at = inline.len() - rest.len();
            let body = rest.len_prefixed().expect("an inline record");
            starts.push((at, record::number_of(body)));
            if at >= gap {
                break;
            }
        }
        let mut at = inline.len();
        for record in records {
            starts.push((at, record.number));
            at += record.write_framed(&mut bytes[at..]);
        }
        Self {
            bytes,
            starts,
            preceding,
        }
    }

    fn data(
        &self,
        from: usize,
        to: usize,
        pool: &mut PagePool,
        buffer: &mut WriteBuffer,
    ) -> (u32, u64) {
        let at = self.starts.partition_point(|&(start, _)| start < from);
        let (offset, number) = match self.starts.get(at) {
            Some(&(start, n)) if start < to => (BLOB + start - from, n),
            _ => (
                pool.size,
                if at == 0 {
                    self.preceding
                } else {
                    self.starts[at - 1].1
                },
            ),
        };
        let mut bytes = pool.take(None);
        let mut page = WriteOrderedDataPage {
            bytes: writable(&mut bytes),
        };
        page.set_record_start(offset as u32);
        page.blob_mut()[..to - from].copy_from_slice(&self.bytes[from..to]);
        (buffer.push(Kind::Data, bytes, None), number)
    }
}

pub(crate) fn encode_root(parts: &ChunkRootParts<'_>, size: usize) -> Result<Vec<u8>, Error> {
    if parts.length() + ROOTS > size {
        return Err(Error::Capacity("chunk root page capacity"));
    }
    let mut bytes = vec![0; parts.length()];
    parts.write(&mut bytes);
    Ok(bytes)
}

pub(crate) struct Writer<'a> {
    pub pool: &'a mut PagePool,
    pub buffer: &'a mut WriteBuffer,
}

impl Writer<'_> {
    // The last page is immutable for existing readers. Replace it only
    // on the next spill, using the normal slot retirement path.
    fn fill_gap(
        &mut self,
        file: &PageFile,
        old: u32,
        gap: usize,
        tail: &Tail,
        first: &mut u64,
    ) -> Result<u32, Error> {
        let mut bytes = self.pool.take(None);
        let mut page = WriteOrderedDataPage {
            bytes: writable(&mut bytes),
        };
        file.read_into(old, page.bytes)?;
        crate::codec::checked(page.bytes).map_err(|reason| Corrupt { page: old, reason })?;
        let at = self.pool.size - gap;
        let take = gap.min(tail.bytes.len());
        if page.record_start() as usize == self.pool.size {
            // The partial page held only the end of a spanning record.
            // A partial spill always ended at a record boundary.
            page.set_record_start(at as u32);
            *first = tail.starts[0].1;
        }
        page.bytes[at..at + take].copy_from_slice(&tail.bytes[..take]);
        Ok(self.buffer.push(Kind::Data, bytes, Some(old)))
    }

    pub(crate) fn append(
        &mut self,
        file: &PageFile,
        head: &mut SeriesRootPage<&mut [u8]>,
        mut records: &[Record],
        facts: &[u8],
        force_seal: bool,
    ) -> Result<Vec<Vec<u8>>, Error> {
        let mut output = Vec::new();
        let capacity = self.pool.size - BLOB;
        let limit = OPEN_DATA_PAGES * capacity;
        let room = self.pool.size - INLINE - facts.len();
        while !records.is_empty() || force_seal || head.inline().len() > room {
            let (take, length) = chunk_size(records, head.open_byte_length() as usize, limit);
            let (batch, rest) = records.split_at(take);
            records = rest;
            let next = head.next_number();
            if head.open_first_number() == 0 {
                head.set_open_first_number(next);
            }
            head.set_next_number(next + take as u64);

            let start = head.inline_record_start();
            let gap = head.last_page_gap();
            let tail_len = length + gap - head.open_pages().len() * capacity;
            let seal = force_seal || !records.is_empty() || length >= limit;
            if !seal && tail_len <= room {
                // The private root already contains all earlier frames, including
                // any continuation at the start. Append only the new bytes.
                let mut at = head.inline().len();
                head.set_facts(facts);
                let out = head.inline_room_mut();
                for record in batch {
                    at += record.write_framed(&mut out[at..]);
                }
                head.set_inline(at, start);
                return Ok(output);
            }
            let tail = Tail::new(
                head.inline(),
                start as usize,
                next - 1,
                batch,
                tail_len,
                gap,
            );
            let mut pages: Vec<u32> = head.open_pages().iter().collect();
            let mut firsts: Vec<u64> = head.open_first_numbers().iter().collect();
            let mut offset = gap.min(tail_len);
            if offset != 0 {
                let last = pages.len() - 1;
                pages[last] = self.fill_gap(file, pages[last], gap, &tail, &mut firsts[last])?;
            }
            // Spill full pages, then a short page if the remainder cannot
            // stay inline. Only the newest external page can be short.
            while tail_len - offset > room || (seal && offset < tail_len) {
                let end = (offset + capacity).min(tail.bytes.len());
                let (page, n) = tail.data(offset, end, self.pool, self.buffer);
                pages.push(page);
                firsts.push(n);
                offset = end;
            }
            if seal {
                let dead: Vec<_> = head.open_dead().iter().collect();
                let parts = ChunkRootParts {
                    first_number: head.open_first_number(),
                    last_number: head.next_number() - 1,
                    byte_length: length as u64,
                    dead_bytes: head.open_dead_bytes(),
                    records: head.open_records() as u32,
                    pages: &pages,
                    dead: &dead,
                    scheme: WriteOrdered::ID,
                    facts: &WriteOrdered::facts_bytes(&firsts),
                };
                output.push(encode_root(&parts, self.pool.size)?);
                head.clear_open();
                if records.is_empty() {
                    break;
                }
            } else {
                let inline = &tail.bytes[offset..];
                let gap = pages.len() * capacity - (length - inline.len());
                head.set_open_data_pages(&pages, &firsts, gap);
                let start = tail
                    .starts
                    .iter()
                    .find(|&&(at, _)| at >= offset)
                    .map_or(inline.len(), |&(at, _)| at - offset);
                let old_length = head.inline().len();
                head.inline_room_mut()[..old_length].fill(0);
                head.set_inline(0, 0);
                head.set_facts(facts);
                head.inline_room_mut()[..inline.len()].copy_from_slice(inline);
                head.set_inline(inline.len(), start as u32);
                return Ok(output);
            }
        }
        head.set_facts(facts);
        Ok(output)
    }

    // A compaction may leave gaps in the record numbers. Sealed roots
    // carry the live count and both endpoints explicitly.
    pub(crate) fn compact(&mut self, mut records: &[Record]) -> Result<Vec<Vec<u8>>, Error> {
        let cap = self.pool.size - BLOB;
        let mut roots = Vec::new();
        while !records.is_empty() {
            let (take, length) = chunk_size(records, 0, cap * OPEN_DATA_PAGES);
            let tail = Tail::new(&[], 0, 0, &records[..take], length, 0);
            let (pages, firsts): (Vec<_>, Vec<_>) = (0..tail.bytes.len())
                .step_by(cap)
                .map(|from| {
                    tail.data(
                        from,
                        (from + cap).min(tail.bytes.len()),
                        self.pool,
                        self.buffer,
                    )
                })
                .unzip();
            roots.push(encode_root(
                &ChunkRootParts {
                    first_number: records[0].number,
                    last_number: records[take - 1].number,
                    byte_length: tail.bytes.len() as u64,
                    dead_bytes: 0,
                    records: take as u32,
                    pages: &pages,
                    dead: &[],
                    scheme: WriteOrdered::ID,
                    facts: &WriteOrdered::facts_bytes(&firsts),
                },
                self.pool.size,
            )?);
            records = &records[take..];
        }
        Ok(roots)
    }
}
