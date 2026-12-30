use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::error::Error;
use std::fs::File;
use std::io;
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;

use clustersim::blocklog::{self, ReadError};
use datamodel::block::{self, BlockSeal, MutationKind, StreamHead};
use datamodel::codec::{self, Malformed, Reader as Fields};
use datamodel::entities::core::{NonEmptyBytes, PositiveU64};
use datamodel::materialised::BlockMeta;
use datamodel::storage;
use rusqlite::{Connection, OpenFlags};

use crate::entity::{Element, ElementKey};

const BLOCKS_OF_A_BATCH: usize = 4096;
const BYTES_OF_A_BATCH: u64 = 16 << 20;
const PLACES_READ_AHEAD: usize = 256;
const BYTES_READ_AHEAD: u64 = 1 << 20;
const KIND_AT: usize = 12;

pub(crate) fn deletes(element: &Element) -> bool {
    element.body.metadata.0[KIND_AT] == MutationKind::Delete as u8
}

type Spans = Vec<(u32, Range<usize>)>;

#[derive(Debug, Clone, Copy)]
struct Place {
    entity_id: u64,
    write_seq: u64,
    payload: u64,
    version: u32,
    idx: u32,
    length: u32,
    kind: u8,
    valued: bool,
}

#[derive(Debug)]
enum Source {
    File {
        path: PathBuf,
        file: File,
    },
    Held {
        payloads: Vec<u8>,
        blocks: Vec<(BlockMeta, Spans)>,
    },
}

#[derive(Debug)]
pub(crate) struct Log {
    pub(crate) repeats: u64,
    pub(crate) payload_bytes: u64,
    places: BTreeMap<u32, Vec<Place>>,
    by_entity: BTreeMap<u32, Vec<u32>>,
    source: Source,
    blocks: u64,
    last: BlockMeta,
    entity_ids: u64,
}

#[derive(Debug)]
pub(crate) struct Block {
    pub(crate) meta: BlockMeta,
    pub(crate) elements: Vec<(u32, Vec<Element>)>,
}

#[derive(Debug)]
pub(crate) struct Batches<'a> {
    log: &'a Log,
    repeat: u64,
    multiple: usize,
    from: From<'a>,
}

#[derive(Debug)]
enum From<'a> {
    File {
        reader: blocklog::Reader,
        seq: u64,
    },
    Held {
        blocks: std::slice::Iter<'a, (BlockMeta, Spans)>,
    },
}

#[derive(Debug)]
pub(crate) struct Ahead<'a> {
    log: &'a Log,
    entity_type: u32,
    start: u64,
    bytes: Vec<u8>,
}

impl Place {
    fn end(&self) -> u64 {
        self.payload + u64::from(self.length)
    }

    fn element(&self, value: Option<Vec<u8>>, shift: u64) -> Element {
        let mut metadata = self.write_seq.to_le_bytes().to_vec();
        metadata.extend(self.idx.to_le_bytes());
        assert_eq!(metadata.len(), KIND_AT);
        metadata.push(self.kind);
        Element {
            key: ElementKey {
                entity_id: self.entity_id + shift,
                version: self.version,
            },
            body: storage::Element {
                metadata: NonEmptyBytes(metadata),
                value: value.map(NonEmptyBytes),
            },
        }
    }
}

impl Source {
    fn read(&self, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
        match self {
            Source::File { file, .. } => file.read_exact_at(bytes, offset),
            Source::Held { payloads, .. } => {
                bytes.copy_from_slice(&payloads[offset as usize..][..bytes.len()]);
                Ok(())
            }
        }
    }
}

impl Log {
    pub(crate) fn read(source: &str, repeats: u64) -> Result<Self, Box<dyn Error>> {
        let mut places: BTreeMap<u32, Vec<Place>> = BTreeMap::new();
        let (source, blocks, last) = if source.ends_with(".blocks") {
            index_blocks(source, &mut places)?
        } else {
            read_database(source, &mut places)?
        };
        let mut by_entity = BTreeMap::new();
        for (&entity_type, of_type) in &places {
            let count = u32::try_from(of_type.len()).expect("the elements of a type in a u32");
            let mut order: Vec<u32> = (0..count).collect();
            order.sort_unstable_by_key(|&at| (of_type[at as usize].entity_id, at));
            by_entity.insert(entity_type, order);
        }
        let every = || places.values().flatten();
        let entity_ids = every().map(|place| place.entity_id + 1).max();
        let metadata = every().count() as u64 * 13;
        let values: u64 = every().map(|place| u64::from(place.length)).sum();
        Ok(Self {
            repeats,
            payload_bytes: metadata + values,
            entity_ids: entity_ids.expect("a log with an element"),
            by_entity,
            places,
            source,
            blocks,
            last,
        })
    }

    pub(crate) fn batches(&self, repeat: u64, multiple: usize) -> Result<Batches<'_>, ReadError> {
        let from = match &self.source {
            Source::File { path, .. } => From::File {
                reader: blocklog::Reader::open(path)?,
                seq: repeat * self.last.seal.write_seq,
            },
            Source::Held { blocks, .. } => From::Held {
                blocks: blocks.iter(),
            },
        };
        Ok(Batches {
            log: self,
            repeat,
            multiple,
            from,
        })
    }

    pub(crate) fn last_meta(&self) -> BlockMeta {
        self.shifted(self.last.clone(), self.repeats - 1)
    }

    fn shifted(&self, mut meta: BlockMeta, repeat: u64) -> BlockMeta {
        meta.block_seq.0 += repeat * self.last.block_seq.0;
        meta.seal.write_seq += repeat * self.last.seal.write_seq;
        meta
    }

    pub(crate) fn longest(
        &self,
        count: usize,
        holds: impl Fn(u32, u64) -> bool,
    ) -> Vec<(u32, u64)> {
        let mut longest = BinaryHeap::new();
        for (&entity_type, order) in &self.by_entity {
            let of_type = &self.places[&entity_type];
            let same =
                |a: &u32, b: &u32| of_type[*a as usize].entity_id == of_type[*b as usize].entity_id;
            for positions in order.chunk_by(same) {
                let mut held = positions.iter().map(|&at| u64::from(at));
                let mut held = held
                    .by_ref()
                    .filter(|&position| holds(entity_type, position));
                let Some(first) = held.next() else {
                    continue;
                };
                longest.push(Reverse((1 + held.count(), entity_type, first)));
                if longest.len() > count {
                    longest.pop();
                }
            }
        }
        let longest = longest.into_sorted_vec().into_iter();
        longest
            .map(|Reverse((_, entity_type, position))| (entity_type, position))
            .collect()
    }

    pub(crate) fn entity_types(&self) -> impl Iterator<Item = u32> + '_ {
        self.places.keys().copied()
    }

    pub(crate) fn series(&self) -> usize {
        self.places.len()
    }

    pub(crate) fn block_count(&self) -> u64 {
        self.blocks * self.repeats
    }

    pub(crate) fn element_count(&self) -> u64 {
        self.places.values().map(Vec::len).sum::<usize>() as u64 * self.repeats
    }

    // Some historical logs contain multiple events for a single version.
    // Only those series need the event position as an additional key part.
    pub(crate) fn repeated_versions(&self, id: u32) -> bool {
        let places = &self.places[&id];
        self.by_entity[&id].windows(2).any(|pair| {
            let a = places[pair[0] as usize];
            let b = places[pair[1] as usize];
            (a.entity_id, a.version) == (b.entity_id, b.version)
        })
    }

    pub(crate) fn elements(&self, entity_type: u32) -> u64 {
        self.places[&entity_type].len() as u64 * self.repeats
    }

    fn place(&self, entity_type: u32, position: u64) -> (Place, u64) {
        let once = &self.places[&entity_type];
        let repeat = position / once.len() as u64;
        let mut place = once[(position % once.len() as u64) as usize];
        place.write_seq += repeat * self.last.seal.write_seq;
        (place, repeat * self.entity_ids)
    }

    pub(crate) fn key(&self, entity_type: u32, position: u64) -> ElementKey {
        let (place, shift) = self.place(entity_type, position);
        ElementKey {
            entity_id: place.entity_id + shift,
            version: place.version,
        }
    }

    pub(crate) fn element(&self, entity_type: u32, position: u64) -> io::Result<Element> {
        let (place, shift) = self.place(entity_type, position);
        let value = match place.valued {
            true => {
                let mut value = vec![0; place.length as usize];
                self.source.read(place.payload, &mut value)?;
                Some(value)
            }
            false => None,
        };
        Ok(place.element(value, shift))
    }

    pub(crate) fn ahead(&self, entity_type: u32) -> Ahead<'_> {
        Ahead {
            log: self,
            entity_type,
            start: 0,
            bytes: Vec::new(),
        }
    }

    pub(crate) fn version_keys(&self, entity_type: u32, position: u64) -> Vec<(u64, ElementKey)> {
        let once = &self.places[&entity_type];
        let length = once.len() as u64;
        let entity_id = once[(position % length) as usize].entity_id;
        let order = &self.by_entity[&entity_type];
        let before = order.partition_point(|&at| once[at as usize].entity_id < entity_id);
        let first = position / length * length;
        let of_entity = order[before..]
            .iter()
            .take_while(|&&at| once[at as usize].entity_id == entity_id);
        of_entity
            .map(|&at| {
                let position = first + u64::from(at);
                (position, self.key(entity_type, position))
            })
            .collect()
    }

    // The versions of an entity must not go down in the log: the retention rule asserts it.
    pub(crate) fn positions_of_key(
        &self,
        entity_type: u32,
        key: &ElementKey,
    ) -> impl Iterator<Item = u64> + '_ {
        let once = &self.places[&entity_type];
        let repeat = key.entity_id / self.entity_ids;
        let asked = (key.entity_id % self.entity_ids, key.version);
        let of = move |at: &u32| {
            let place = &once[*at as usize];
            (place.entity_id, place.version)
        };
        let order = &self.by_entity[&entity_type];
        let before = order.partition_point(|at| of(at) < asked);
        let of_key = order[before..].iter().take_while(move |at| of(at) == asked);
        of_key.map(move |&at| repeat * once.len() as u64 + u64::from(at))
    }
}

impl Ahead<'_> {
    pub(crate) fn element(&mut self, position: u64) -> io::Result<Element> {
        let once = &self.log.places[&self.entity_type];
        let at = (position % once.len() as u64) as usize;
        let (place, shift) = self.log.place(self.entity_type, position);
        if !place.valued {
            return Ok(place.element(None, shift));
        }
        let held = self.start..self.start + self.bytes.len() as u64;
        if place.payload < held.start || place.end() > held.end {
            let ahead = &once[at..once.len().min(at + PLACES_READ_AHEAD)];
            let within =
                ahead.partition_point(|next| next.end() <= place.payload + BYTES_READ_AHEAD);
            let end = ahead[..within].last().map_or(place.end(), Place::end);
            self.bytes.resize((end - place.payload) as usize, 0);
            self.log.source.read(place.payload, &mut self.bytes)?;
            self.start = place.payload;
        }
        let value = &self.bytes[(place.payload - self.start) as usize..][..place.length as usize];
        Ok(place.element(Some(value.to_vec()), shift))
    }
}

impl Iterator for Batches<'_> {
    type Item = Result<Vec<Block>, Box<dyn Error>>;

    fn next(&mut self) -> Option<Self::Item> {
        let (log, repeat, multiple) = (self.log, self.repeat, self.multiple);
        let shift = repeat * log.entity_ids;
        let mut batch: Vec<Block> = Vec::new();
        match &mut self.from {
            From::File { reader, seq } => {
                let mut bytes = 0;
                while batch.len() < BLOCKS_OF_A_BATCH && bytes < BYTES_OF_A_BATCH
                    || !batch.len().is_multiple_of(multiple)
                {
                    let block = match reader.next() {
                        Some(Ok(block)) => block,
                        Some(Err(error)) => return Some(Err(error.into())),
                        None => break,
                    };
                    bytes += reader.last_length;
                    let (meta, elements) = elements_of(block, seq, shift);
                    batch.push(Block {
                        meta: log.shifted(meta, repeat),
                        elements,
                    });
                }
            }
            From::Held { blocks } => {
                while batch.len() < BLOCKS_OF_A_BATCH || !batch.len().is_multiple_of(multiple) {
                    let Some((meta, spans)) = blocks.next() else {
                        break;
                    };
                    let elements = spans.iter().map(|(entity_type, span)| {
                        let first = repeat * log.places[entity_type].len() as u64;
                        let elements = span
                            .clone()
                            .map(|at| log.element(*entity_type, first + at as u64));
                        Ok((*entity_type, elements.collect::<io::Result<_>>()?))
                    });
                    let elements = match elements.collect::<io::Result<_>>() {
                        Ok(elements) => elements,
                        Err(error) => return Some(Err(error.into())),
                    };
                    batch.push(Block {
                        meta: log.shifted(meta.clone(), repeat),
                        elements,
                    });
                }
            }
        }
        (!batch.is_empty()).then_some(Ok(batch))
    }
}

fn elements_of(
    block: block::Block,
    seq: &mut u64,
    shift: u64,
) -> (BlockMeta, Vec<(u32, Vec<Element>)>) {
    let mut elements: BTreeMap<u32, Vec<Element>> = BTreeMap::new();
    for event in block.writes {
        *seq += 1;
        for (idx, mutation) in (0u32..).zip(event.mutations) {
            let header = &mutation.header;
            let mut metadata = seq.to_le_bytes().to_vec();
            metadata.extend(idx.to_le_bytes());
            assert_eq!(metadata.len(), KIND_AT);
            metadata.push(header.kind as u8);
            let element = Element {
                key: ElementKey {
                    entity_id: header.entity_id + shift,
                    version: header.version,
                },
                body: storage::Element {
                    metadata: NonEmptyBytes(metadata),
                    value: mutation.body.payload.map(NonEmptyBytes),
                },
            };
            elements
                .entry(header.entity_type)
                .or_default()
                .push(element);
        }
    }
    let meta = BlockMeta {
        block_seq: block.block_seq,
        epoch: block.epoch,
        time: block.time,
        seal: block.seal,
    };
    (meta, elements.into_iter().collect())
}

fn index_blocks(
    path: &str,
    places: &mut BTreeMap<u32, Vec<Place>>,
) -> Result<(Source, u64, BlockMeta), ReadError> {
    let mut reader = blocklog::Reader::open(path.as_ref())?;
    let mut seq = 0;
    let mut last = Vec::new();
    while let Some((at, bytes)) = reader.next_bytes()? {
        let indexed = index_block(bytes, at, &mut seq, places);
        last.clear();
        last.extend_from_slice(bytes);
        indexed.map_err(|_| ReadError::Malformed { block: reader.read })?;
    }
    let malformed = |_| ReadError::Malformed { block: reader.read };
    let last = blocklog::decode_block(&last).map_err(malformed)?;
    let last = BlockMeta {
        block_seq: last.block_seq,
        epoch: last.epoch,
        time: last.time,
        seal: last.seal,
    };
    let source = Source::File {
        path: path.into(),
        file: File::open(path)?,
    };
    Ok((source, reader.read, last))
}

fn index_block(
    bytes: &[u8],
    at: u64,
    seq: &mut u64,
    places: &mut BTreeMap<u32, Vec<Place>>,
) -> Result<(), Malformed> {
    let offset_of = |part: &[u8]| at + (part.as_ptr() as usize - bytes.as_ptr() as usize) as u64;
    let mut fields = Fields::new(bytes);
    fields.varint_field(1)?;
    fields.varint_field(2)?;
    let mut events = Fields::new(codec::nonempty(fields.len_field(3)?)?);
    while !events.is_empty() {
        let mut event = Fields::new(events.len_prefixed()?);
        event.len_field(1)?;
        *seq += 1;
        let mut mutations = Fields::new(codec::nonempty(event.len_field(2)?)?);
        let mut idx = 0;
        while !mutations.is_empty() {
            let mutation = mutations.len_prefixed()?;
            let mut parts = Fields::new(mutation);
            let mut header = Fields::new(codec::nonempty(parts.len_field(1)?)?);
            let entity_type = codec::u32_of(codec::nonzero(header.varint_field(1)?)?)?;
            let kind = codec::u8_of(header.varint_field(2)?.ok_or(Malformed)?)?;
            let entity_id = codec::nonzero(header.varint_field(3)?)?;
            let version = codec::u32_of(codec::nonzero(header.varint_field(4)?)?)?;
            // Split records are already the stored body. An unsplit or
            // synthetic payload is the bytes in field 1 of that body.
            let stored = codec::nonempty(parts.len_field(2)?)?;
            let mut body = Fields::new(stored);
            let payload = match body.len_field(1)? {
                Some(bytes) => Some(bytes),
                None if body.is_empty() => None,
                None if datamodel::partitions::is_split(entity_type) => Some(stored),
                None => return Err(Malformed),
            };
            places.entry(entity_type).or_default().push(Place {
                entity_id,
                write_seq: *seq,
                payload: offset_of(payload.unwrap_or(mutation)),
                version,
                idx,
                length: codec::u32_of(payload.map_or(0, <[u8]>::len) as u64)?,
                kind,
                valued: payload.is_some(),
            });
            idx += 1;
        }
    }
    Ok(())
}

#[derive(Debug)]
struct Row {
    entity_type: u32,
    entity_id: u64,
    version: u32,
    write_seq: u64,
    idx: u32,
    kind: u8,
    payload: Option<Vec<u8>>,
}

fn read_database(
    database: &str,
    places: &mut BTreeMap<u32, Vec<Place>>,
) -> rusqlite::Result<(Source, u64, BlockMeta)> {
    let log = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut core = read_rows(&log, "core")?;
    let mut reported = read_rows(&log, "reported")?;
    let mut metas = log.prepare(
        "select block_seq, epoch, time, core_write_seq, core_hash, reported_write_seq, reported_hash
         from blocks order by block_seq",
    )?;
    let metas = metas.query_map([], |row| {
        let core_end: u64 = row.get(3)?;
        let reported_end: u64 = row.get(5)?;
        let meta = BlockMeta {
            block_seq: PositiveU64(row.get(0)?),
            epoch: row.get(1)?,
            time: row.get(2)?,
            seal: BlockSeal {
                write_seq: core_end + reported_end,
                core: StreamHead {
                    hash: row.get(4)?,
                    state_root: [0; 32],
                },
                reported: StreamHead {
                    hash: row.get(6)?,
                    state_root: [0; 32],
                },
                signature: Vec::new(),
            },
        };
        Ok((meta, core_end, reported_end))
    })?;
    let mut payloads = Vec::new();
    let mut blocks = Vec::new();
    let mut previous_reports = 0;
    for meta in metas {
        let (meta, core_end, reported_end) = meta?;
        // This legacy SQLite fixture supplies benchmark rows only.
        // Number the two lists consecutively, core first in each block.
        let mut of_block = core.remove(&meta.block_seq.0).unwrap_or_default();
        for row in &mut of_block {
            row.write_seq += previous_reports;
        }
        if let Some(reports) = reported.remove(&meta.block_seq.0) {
            for mut row in reports {
                row.write_seq += core_end;
                of_block.push(row);
            }
        }
        previous_reports = reported_end;
        of_block.sort_by_key(|row| row.entity_type);
        let spans = of_block.chunk_by(|a, b| a.entity_type == b.entity_type);
        let spans = spans.map(|rows| {
            let of_type = places.entry(rows[0].entity_type).or_default();
            let first = of_type.len();
            for row in rows {
                let payload = row.payload.as_deref();
                of_type.push(Place {
                    entity_id: row.entity_id,
                    write_seq: row.write_seq,
                    payload: payloads.len() as u64,
                    version: row.version,
                    idx: row.idx,
                    length: payload.map_or(0, <[u8]>::len) as u32,
                    kind: row.kind,
                    valued: payload.is_some(),
                });
                payloads.extend_from_slice(payload.unwrap_or(&[]));
            }
            (rows[0].entity_type, first..of_type.len())
        });
        let spans: Spans = spans.collect();
        blocks.push((meta, spans));
    }
    let (last, _) = blocks.last().expect("a log with a block");
    let (count, last) = (blocks.len() as u64, last.clone());
    Ok((Source::Held { payloads, blocks }, count, last))
}

fn read_rows(log: &Connection, stream: &str) -> rusqlite::Result<BTreeMap<u64, Vec<Row>>> {
    let mut rows = log.prepare(&format!(
        "select e.block_seq, m.write_seq, m.idx, m.entity_type, m.entity_id, m.kind, m.version, m.payload
         from {stream}_write_event_mutations m join {stream}_write_events e using (write_seq)
         order by e.block_seq, m.write_seq, m.idx"
    ))?;
    let mut by_block: BTreeMap<u64, Vec<Row>> = BTreeMap::new();
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        let of_block = by_block.entry(row.get(0)?).or_default();
        of_block.push(Row {
            entity_type: row.get(3)?,
            entity_id: row.get(4)?,
            version: row.get(6)?,
            write_seq: row.get(1)?,
            idx: row.get(2)?,
            kind: row.get(5)?,
            payload: row.get(7)?,
        });
    }
    Ok(by_block)
}
