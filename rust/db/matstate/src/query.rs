use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs::File;
use std::sync::Arc;

use crate::buffer::Page;
use crate::error::{Corrupt, Error};
use crate::page::{self, PageSize};
use crate::pages::{
    layout::{U32s, U64s},
    sealed_chunk_roots::ChunkRoot,
    series_root::SeriesRootPage,
    write_ordered_data::{BLOB, WriteOrdered, WriteOrderedDataPage},
};
use crate::record::{self, Record};
use datamodel::codec::Reader;

// A reader pins just the page containing the selected chunk. A sealed
// chunk's offset stays valid even when a later prune moves its root.
#[derive(Debug, Clone)]
pub struct ChunkReader {
    pub page: Page,
    pub offset: Option<usize>,
    pub file: Arc<File>,
    pub page_size: PageSize,
    pub key_length: usize,
}

impl ChunkReader {
    fn sealed(&self) -> Option<ChunkRoot<'_>> {
        self.offset.map(|at| ChunkRoot::first_in(&self.page[at..]))
    }
    pub fn pages(&self) -> U32s<'_> {
        match self.sealed() {
            Some(r) => r.pages(),
            None => SeriesRootPage::<_>::on(&self.page[..]).open_pages_view(),
        }
    }
    fn first_numbers(&self) -> U64s<'_> {
        match self.sealed() {
            Some(r) => r.of::<WriteOrdered>().facts().first_numbers,
            None => SeriesRootPage::<_>::on(&self.page[..]).first_numbers_view(),
        }
    }
    pub fn dead(&self) -> U64s<'_> {
        match self.sealed() {
            Some(r) => r.dead(),
            None => SeriesRootPage::<_>::on(&self.page[..]).dead_view(),
        }
    }
    pub fn inline(&self) -> &[u8] {
        match self.offset {
            Some(_) => &[],
            None => SeriesRootPage::<_>::on(&self.page[..]).inline_view(),
        }
    }
    pub fn byte_length(&self) -> u64 {
        match self.sealed() {
            Some(r) => r.byte_length(),
            None => SeriesRootPage::<_>::on(&self.page[..]).open_byte_length(),
        }
    }
    pub fn records(&self) -> u64 {
        match self.sealed() {
            Some(r) => r.records() as u64,
            None => SeriesRootPage::<_>::on(&self.page[..]).open_records(),
        }
    }
    pub fn read_blob(&self) -> Result<Vec<u8>, Error> {
        let mut blob = Vec::with_capacity(self.byte_length() as usize);
        let in_pages = self.byte_length() as usize - self.inline().len();
        for page in self.pages().iter() {
            let data = read_data(self, page)?;
            let used = (in_pages - blob.len()).min(data.len() - BLOB);
            blob.extend_from_slice(&data[BLOB..BLOB + used]);
        }
        blob.extend_from_slice(self.inline());
        Ok(blob)
    }

    pub(crate) fn visit(&self, mut each: impl FnMut(&[u8], bool)) -> Result<(), Error> {
        let blob = self.read_blob()?;
        let mut items = Reader::new(&blob);
        let mut dead = self.dead().iter().peekable();
        while !items.is_empty() {
            let encoded = items.len_prefixed().expect("a framed record");
            let removed = dead.next_if(|&n| n == record::number_of(encoded)).is_some();
            each(encoded, removed);
        }
        Ok(())
    }
    pub fn dead_bytes(&self) -> u64 {
        match self.sealed() {
            Some(r) => r.dead_bytes(),
            None => SeriesRootPage::<_>::on(&self.page[..]).open_dead_bytes(),
        }
    }
    pub fn read_all(&self) -> Result<Vec<Record>, Error> {
        let mut records = Vec::with_capacity(self.records() as usize);
        self.visit(|body, dead| {
            if !dead {
                records.push(record::decode(body, self.key_length));
            }
        })?;
        Ok(records)
    }
    pub fn read_range(&self, first: u64, last: u64) -> Result<Vec<Record>, Error> {
        let mut parts = Parts::new(self);
        records_in(&mut parts, first, last)
    }
    /// Read the selected record numbers in ascending order.
    pub fn read_numbers(&self, numbers: &[u64]) -> Result<Vec<Record>, Error> {
        let mut parts = Parts::new(self);
        let mut records = Vec::new();
        // A batch often removes a whole range. Walk each contiguous
        // range once and reuse data pages across disjoint ranges.
        for run in numbers_of(numbers, self).chunk_by(|a, b| b - a == 1) {
            records.extend(records_in(&mut parts, run[0], run[run.len() - 1])?);
        }
        Ok(records)
    }
}

pub fn number_range(reader: &ChunkReader) -> (u64, u64) {
    match reader.sealed() {
        Some(r) => (r.first_number(), r.last_number()),
        None => {
            let head = SeriesRootPage::<_>::on(&reader.page[..]);
            (head.open_first_number(), head.next_number() - 1)
        }
    }
}
pub fn numbers_of<'a>(numbers: &'a [u64], reader: &ChunkReader) -> &'a [u64] {
    let (first, last) = number_range(reader);
    &numbers[numbers.partition_point(|&n| n < first)..numbers.partition_point(|&n| n <= last)]
}
fn read_data(root: &ChunkReader, page: u32) -> Result<Vec<u8>, Error> {
    let bytes = page::read_at_page(
        &root.file,
        root.page_size,
        page,
        root.page_size.bytes() as usize,
    )?;
    crate::codec::checked(&bytes).map_err(|reason| Corrupt { page, reason })?;
    Ok(bytes)
}
fn records_in(parts: &mut Parts<'_>, first: u64, last: u64) -> Result<Vec<Record>, Error> {
    let root = parts.root;
    let first_numbers = root.first_numbers().numbers;
    let from_page = first_numbers.partition_point(|&n| u64::from_le_bytes(n) < first);
    let to_page = first_numbers.partition_point(|&n| u64::from_le_bytes(n) <= last);

    let mut start = None;
    // A continuation-only page repeats the number of the record that
    // began on an earlier page, possibly after other records.
    let from = from_page.saturating_sub(1);
    for number in from..to_page {
        let record_start = parts.page(number)?.record_start;
        if record_start < parts.page_size.bytes() as usize {
            start = Some(number * parts.in_a_page + record_start - BLOB);
            break;
        }
    }
    let byte_length = root.byte_length() as usize;
    let through_the_root = to_page == first_numbers.len();
    let end = if through_the_root {
        if start.is_none() && root.offset.is_none() {
            start = Some(
                parts.in_pages
                    + SeriesRootPage::<_>::on(&root.page[..]).inline_record_start() as usize,
            );
        }
        byte_length
    } else {
        to_page * parts.in_a_page
    };
    let Some(mut at) = start else {
        return Ok(Vec::new());
    };

    // Both streams are ordered. Skip deaths before the requested range
    // once, even if the first page starts with earlier records.
    let dead = root.dead();
    let skip = dead
        .numbers
        .partition_point(|&n| u64::from_le_bytes(n) < first);
    let mut dead = dead.iter().skip(skip).peekable();
    let mut found = Vec::new();
    while at < end {
        let ahead = parts.bytes(at, (at + 21).min(byte_length))?;
        let mut length = Reader::new(&ahead);
        let body_bytes = length.varint().expect("a record of a blob") as usize;
        let length_bytes = ahead.len() - length.len();
        let number = record::number_of(&ahead[length_bytes..]);
        let body_at = at + length_bytes;

        at = body_at + body_bytes;
        if number > last {
            break;
        }
        if number < first || dead.next_if_eq(&number).is_some() {
            continue;
        }
        let body = parts.bytes(body_at, body_at + body_bytes)?;
        found.push(record::decode(&body, root.key_length));
    }
    Ok(found)
}

#[derive(Debug)]
struct Parts<'a> {
    root: &'a ChunkReader,
    page_size: PageSize,
    in_a_page: usize,
    in_pages: usize,
    read: BTreeMap<usize, DataPage>,
}

#[derive(Debug)]
struct DataPage {
    record_start: usize,
    page: Vec<u8>,
}

impl<'a> Parts<'a> {
    fn new(root: &'a ChunkReader) -> Self {
        let page_size = root.page_size;
        Self {
            root,
            page_size,
            in_a_page: page_size.bytes() as usize - BLOB,
            in_pages: root.byte_length() as usize - root.inline().len(),
            read: BTreeMap::new(),
        }
    }

    fn page(&mut self, number: usize) -> Result<&DataPage, Error> {
        if !self.read.contains_key(&number) {
            let read = read_data(self.root, self.root.pages().get(number))?;
            let record_start = WriteOrderedDataPage { bytes: &read }.record_start() as usize;
            self.read.insert(
                number,
                DataPage {
                    record_start,
                    page: read,
                },
            );
        }
        Ok(&self.read[&number])
    }

    fn bytes(&mut self, from: usize, to: usize) -> Result<Cow<'_, [u8]>, Error> {
        let (in_a_page, in_pages) = (self.in_a_page, self.in_pages);
        if from >= in_pages {
            let data = self.root.inline();
            return Ok(Cow::Borrowed(&data[from - in_pages..to - in_pages]));
        }
        let in_page = |at: usize| BLOB + at % in_a_page;
        let end_of_page = (from / in_a_page + 1) * in_a_page;
        if to <= end_of_page.min(in_pages) {
            let page = &self.page(from / in_a_page)?.page;
            return Ok(Cow::Borrowed(
                &page[in_page(from)..in_page(from) + to - from],
            ));
        }
        let mut bytes = Vec::with_capacity(to - from);
        let mut at = from;
        while at < to.min(in_pages) {
            let end = to.min(in_pages).min((at / in_a_page + 1) * in_a_page);
            let page = &self.page(at / in_a_page)?.page;
            bytes.extend(&page[in_page(at)..in_page(at) + end - at]);
            at = end;
        }
        if to > in_pages {
            let data = self.root.inline();
            bytes.extend(&data[..to - in_pages]);
        }
        Ok(Cow::Owned(bytes))
    }
}
