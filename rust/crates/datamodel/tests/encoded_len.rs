use datamodel::block::{BlockSeal, StreamHead};
use datamodel::entities::core::{NonEmptyBytes, PositiveU32, PositiveU64};
use datamodel::materialised::BlockMeta;
use datamodel::storage::{
    ChunkIndex, ChunkRoot, ChunkScheme, Element, EntitySeriesFacts, PrunedCount, Root, Series,
    SeriesHead, SeriesRoot, StateFacts, VersionRange, WriteOrderedFacts, WrittenPages,
};

const EDGES: [u64; 12] = [
    0,
    1,
    127,
    128,
    16_383,
    16_384,
    2_097_151,
    2_097_152,
    268_435_455,
    268_435_456,
    u32::MAX as u64,
    u64::MAX,
];
const SIZES: [usize; 8] = [0, 1, 2, 126, 127, 128, 16_383, 16_384];

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    fn u64(&mut self) -> u64 {
        match self.below(3) {
            0 => EDGES[self.below(EDGES.len() as u64) as usize],
            1 => self.next() >> self.below(64),
            _ => self.below(300),
        }
    }

    fn u32(&mut self) -> u32 {
        self.u64().min(u64::from(u32::MAX)) as u32
    }

    fn i64(&mut self) -> i64 {
        let value = (self.u64() >> 1) as i64;
        if self.below(2) == 0 { value } else { -value }
    }

    fn size(&mut self) -> usize {
        match self.below(4) {
            0 => SIZES[self.below(SIZES.len() as u64) as usize],
            _ => self.below(40) as usize,
        }
    }

    fn bytes(&mut self) -> Vec<u8> {
        let byte = self.next() as u8;
        vec![byte; self.size()]
    }

    fn array(&mut self) -> [u8; 32] {
        match self.below(3) {
            0 => [0; 32],
            _ => [self.next() as u8 | 1; 32],
        }
    }

    fn optional<T>(&mut self, value: impl FnOnce(&mut Self) -> T) -> Option<T> {
        (self.below(3) > 0).then(|| value(self))
    }

    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.size()).map(|_| item(self)).collect()
    }

    fn one_byte_numbers(&mut self) -> Vec<u32> {
        (0..self.size()).map(|_| self.below(128) as u32).collect()
    }

    fn pages(&mut self) -> Vec<u32> {
        match self.below(2) {
            0 => self.one_byte_numbers(),
            _ => self.list(Self::u32),
        }
    }

    fn chunk_index(&mut self) -> ChunkIndex {
        ChunkIndex {
            chunks: self.pages(),
            chunk_indexes: self.pages(),
        }
    }

    fn facts(&mut self) -> WriteOrderedFacts {
        WriteOrderedFacts {
            first_numbers: self.list(Self::u64),
            data_record_start: self.u32(),
            dead_bytes: self.u64(),
        }
    }

    fn chunk_root(&mut self) -> ChunkRoot {
        ChunkRoot {
            scheme: ChunkScheme::WriteOrdered,
            records: PositiveU32(self.u32()),
            byte_length: PositiveU64(self.u64()),
            data: self.optional(|random| NonEmptyBytes(random.bytes())),
            data_ext_pages: self.pages(),
            scheme_facts: self.optional(|random| NonEmptyBytes(random.bytes())),
            range: self.optional(|random| NonEmptyBytes(random.bytes())),
        }
    }

    fn head(&mut self) -> SeriesHead {
        SeriesHead {
            key_length: self.u32(),
            next_number: PositiveU64(self.u64()),
            facts: self.optional(|random| NonEmptyBytes(random.bytes())),
            chunk_index: self.chunk_index(),
        }
    }

    fn written(&mut self) -> WrittenPages {
        WrittenPages {
            pages: self.pages(),
            checksum: self.u64(),
        }
    }

    fn root(&mut self) -> Root {
        Root {
            root_seq: PositiveU64(self.u64()),
            format: self.u32(),
            page_size: PositiveU32(self.u32()),
            facts: self.optional(|random| NonEmptyBytes(random.bytes())),
            series: self.list(|random| Series {
                id: random.u32(),
                table: random.u32(),
            }),
            written: self.optional(Self::written),
        }
    }

    fn stream_head(&mut self) -> StreamHead {
        StreamHead {
            write_seq: self.u64(),
            hash: self.array(),
            state_root: self.array(),
        }
    }

    fn block_meta(&mut self) -> BlockMeta {
        BlockMeta {
            block_seq: PositiveU64(self.u64()),
            epoch: self.u64(),
            time: self.i64(),
            seal: BlockSeal {
                core: self.stream_head(),
                reported: self.stream_head(),
                signature: NonEmptyBytes(self.bytes()),
            },
        }
    }

    fn series_facts(&mut self) -> EntitySeriesFacts {
        EntitySeriesFacts {
            group_hash: self.optional(|random| NonEmptyBytes(random.bytes())),
            next_entity_id: self.optional(|random| PositiveU64(random.u64())),
            pruned: PrunedCount {
                entities: self.u64(),
                versions: self.u64(),
            },
        }
    }
}

macro_rules! the_length_is_of_the_encoding {
    ($value:expr) => {{
        let value = $value;
        let mut bytes = Vec::new();
        value.encode(&mut bytes);
        assert_eq!(value.encoded_len(), bytes.len(), "{value:?}");
    }};
}

#[test]
fn the_encoded_length_of_a_value_is_the_length_of_its_encoding() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for _ in 0..400 {
        the_length_is_of_the_encoding!(random.chunk_index());
        the_length_is_of_the_encoding!(random.facts());
        the_length_is_of_the_encoding!(random.chunk_root());
        the_length_is_of_the_encoding!(random.head());
        the_length_is_of_the_encoding!(SeriesRoot {
            head: random.head(),
            chunk: random.optional(Random::chunk_root),
        });
        the_length_is_of_the_encoding!(random.written());
        the_length_is_of_the_encoding!(random.root());
        the_length_is_of_the_encoding!(random.series_facts());
        the_length_is_of_the_encoding!(Element {
            metadata: NonEmptyBytes(random.bytes()),
            value: random.optional(|random| NonEmptyBytes(random.bytes())),
        });
        the_length_is_of_the_encoding!(random.stream_head());
        the_length_is_of_the_encoding!(random.block_meta());
        the_length_is_of_the_encoding!(StateFacts {
            block: random.block_meta(),
            versions: random.list(|random| VersionRange {
                first_block: PositiveU64(random.u64()),
                data_model_version: random.u32(),
            }),
        });
    }
}

#[test]
fn the_encoded_length_holds_where_a_length_takes_another_byte() {
    for count in [127, 128, 16_383, 16_384] {
        let index = ChunkIndex {
            chunks: vec![7; count],
            chunk_indexes: vec![300; count / 2],
        };
        the_length_is_of_the_encoding!(&index);
        let chunk = ChunkRoot {
            scheme: ChunkScheme::WriteOrdered,
            records: PositiveU32(count as u32),
            byte_length: PositiveU64(count as u64),
            data: Some(NonEmptyBytes(vec![1; count])),
            data_ext_pages: vec![9; count],
            scheme_facts: Some(NonEmptyBytes(vec![2; count])),
            range: Some(NonEmptyBytes(vec![3; 16])),
        };
        the_length_is_of_the_encoding!(&chunk);
        for facts in [count - 9, count - 8, count - 7] {
            let series = SeriesRoot {
                head: SeriesHead {
                    key_length: count as u32,
                    next_number: PositiveU64(count as u64),
                    facts: Some(NonEmptyBytes(vec![4; facts])),
                    chunk_index: index.clone(),
                },
                chunk: Some(chunk.clone()),
            };
            the_length_is_of_the_encoding!(&series);
            the_length_is_of_the_encoding!(&series.head);
        }
    }
}
