use std::fmt;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write as _};
use std::path::Path;

pub use datamodel::block_codec::*;
use datamodel::{block::Block, codec};

pub const MAGIC: &[u8; 8] = b"CSIMBLK1";

#[derive(Debug)]
pub struct Writer {
    file: BufWriter<File>,
    buffer: Vec<u8>,
    pub bytes: u64,
}

impl Writer {
    pub fn create(path: &Path) -> io::Result<Writer> {
        let mut file = BufWriter::with_capacity(1 << 20, File::create_new(path)?);
        file.write_all(MAGIC)?;
        Ok(Writer {
            file,
            buffer: Vec::new(),
            bytes: MAGIC.len() as u64,
        })
    }

    pub fn write(&mut self, block: &Block) -> io::Result<()> {
        self.buffer.clear();
        let mut body = Vec::new();
        encode_block(block, &mut body);
        codec::put_len_prefixed(&mut self.buffer, &body);
        self.file.write_all(&self.buffer)?;
        self.bytes += self.buffer.len() as u64;
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<u64> {
        self.file.flush()?;
        self.file.get_ref().sync_all()?;
        Ok(self.bytes)
    }
}

#[derive(Debug)]
pub enum ReadError {
    Io(io::Error),
    NotABlockLog,
    Malformed { block: u64 },
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Io(error) => write!(f, "{error}"),
            ReadError::NotABlockLog => write!(f, "the file is not a block log of the simulator"),
            ReadError::Malformed { block } => write!(f, "block {block} of the file is malformed"),
        }
    }
}

impl std::error::Error for ReadError {}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        ReadError::Io(error)
    }
}

#[derive(Debug)]
pub struct Reader {
    file: BufReader<File>,
    buffer: Vec<u8>,
    position: u64,
    pub read: u64,
    pub last_length: u64,
}

impl Reader {
    pub fn open(path: &Path) -> Result<Reader, ReadError> {
        let mut file = BufReader::with_capacity(1 << 20, File::open(path)?);
        let mut magic = [0; 8];
        file.read_exact(&mut magic)?;
        if &magic != MAGIC {
            return Err(ReadError::NotABlockLog);
        }
        Ok(Reader {
            file,
            buffer: Vec::new(),
            position: MAGIC.len() as u64,
            read: 0,
            last_length: 0,
        })
    }

    pub fn next_bytes(&mut self) -> Result<Option<(u64, &[u8])>, ReadError> {
        let Some(length) = self.length()? else {
            return Ok(None);
        };
        self.buffer.resize(length, 0);
        self.file.read_exact(&mut self.buffer)?;
        self.read += 1;
        self.last_length = length as u64;
        let at = self.position;
        self.position += length as u64;
        Ok(Some((at, &self.buffer)))
    }

    fn length(&mut self) -> Result<Option<usize>, ReadError> {
        let mut value = 0u64;
        for at in 0..10 {
            let mut byte = [0];
            if self.file.read(&mut byte)? == 0 {
                if at == 0 {
                    return Ok(None);
                }
                return Err(ReadError::Malformed {
                    block: self.read + 1,
                });
            }
            self.position += 1;
            value |= u64::from(byte[0] & 0x7f) << (7 * at);
            if byte[0] & 0x80 == 0 {
                return Ok(Some(value as usize));
            }
        }
        Err(ReadError::Malformed {
            block: self.read + 1,
        })
    }
}

impl Iterator for Reader {
    type Item = Result<Block, ReadError>;

    fn next(&mut self) -> Option<Self::Item> {
        let decoded = match self.next_bytes() {
            Ok(Some((_, bytes))) => decode_block(bytes),
            Ok(None) => return None,
            Err(error) => return Some(Err(error)),
        };
        let block = self.read;
        Some(decoded.map_err(|_| ReadError::Malformed { block }))
    }
}

#[cfg(test)]
mod tests {
    use datamodel::block::*;
    use datamodel::codec::Malformed;
    use datamodel::entities::core::{NonEmptyBytes, PositiveU64};

    use super::*;

    fn block() -> Block {
        let mutation = |kind, id, payload: Option<Vec<u8>>| Mutation {
            header: MutationHeader {
                entity_type: 2,
                kind,
                entity_id: id,
                version: 3,
                source_id: 0,
            },
            body: MutationBody { payload },
        };
        Block {
            block_seq: PositiveU64(7),
            epoch: 1,
            core: Some(StreamBlock {
                events: vec![
                    WriteEvent {
                        header: EventHeader {
                            author_kind: AuthorKind::User,
                            author: 4,
                            session: Some(EventHeaderSession::AgentSessionId(9)),
                            author_time: 1_799_020_800_000,
                            operation_id: datamodel::operation_id::client::ENTITY_WRITES,
                        },
                        mutations: vec![
                            mutation(MutationKind::Update, 5, Some(vec![8, 5])),
                            mutation(MutationKind::Delete, 6, None),
                        ],
                        signature: Some(NonEmptyBytes(vec![1; 64])),
                    },
                    WriteEvent {
                        header: EventHeader {
                            author_kind: AuthorKind::Node,
                            author: 1,
                            session: None,
                            author_time: -3,
                            operation_id: 0,
                        },
                        mutations: vec![mutation(MutationKind::Create, 8, Some(Vec::new()))],
                        signature: None,
                    },
                ],
            }),
            reported: None,
            time: 1_799_020_800_005,
            seal: BlockSeal {
                core: StreamHead {
                    write_seq: 12,
                    hash: [3; 32],
                    state_root: [0; 32],
                },
                reported: StreamHead {
                    write_seq: 0,
                    hash: [0; 32],
                    state_root: [0; 32],
                },
                signature: NonEmptyBytes(vec![2; 64]),
            },
        }
    }

    #[test]
    fn a_block_is_read_back_as_it_was_encoded_and_bytes_that_are_not_canonical_are_refused() {
        let block = block();
        let mut bytes = Vec::new();
        encode_block(&block, &mut bytes);
        assert_eq!(decode_block(&bytes), Ok(block.clone()));
        let mut extra = bytes.clone();
        extra.push(0);
        assert_eq!(decode_block(&extra), Err(Malformed));
        assert_eq!(decode_block(&bytes[..bytes.len() - 1]), Err(Malformed));
    }

    #[test]
    fn the_hash_of_a_stream_follows_from_its_events_and_changes_with_any_of_them() {
        let block = block();
        let events = &block.core.as_ref().expect("core").events;
        let hash = stream_hash(&[0; 32], CORE_FIELD, 7, block.time, events);
        assert_eq!(
            hash,
            stream_hash(&[0; 32], CORE_FIELD, 7, block.time, events)
        );
        assert_ne!(
            hash,
            stream_hash(&[1; 32], CORE_FIELD, 7, block.time, events)
        );
        assert_ne!(
            hash,
            stream_hash(&[0; 32], REPORTED_FIELD, 7, block.time, events)
        );
        let mut changed = events.clone();
        changed[1].mutations[0].body.payload = Some(vec![1]);
        assert_ne!(
            hash,
            stream_hash(&[0; 32], CORE_FIELD, 7, block.time, &changed)
        );
        let mut unsigned = events.clone();
        unsigned[0].signature = None;
        assert_ne!(event_hash(&events[0]), event_hash(&unsigned[0]));
    }

    #[test]
    fn a_file_of_blocks_is_read_back_in_order_and_another_file_is_refused() {
        let directory =
            std::env::temp_dir().join(format!("clustersim-blocklog-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("a directory");
        let path = directory.join("log.blocks");
        let _ = std::fs::remove_file(&path);
        let mut writer = Writer::create(&path).expect("created");
        let mut second = block();
        second.block_seq = PositiveU64(8);
        writer.write(&block()).expect("written");
        writer.write(&second).expect("written");
        let bytes = writer.finish().expect("finished");
        assert_eq!(bytes, std::fs::metadata(&path).expect("a file").len());
        let read: Vec<Block> = Reader::open(&path)
            .expect("opened")
            .collect::<Result<_, _>>()
            .expect("read");
        assert_eq!(read, [block(), second.clone()]);
        let file = std::fs::read(&path).expect("read");
        let mut reader = Reader::open(&path).expect("opened");
        let mut read = Vec::new();
        while let Some((at, bytes)) = reader.next_bytes().expect("read") {
            assert_eq!(&file[at as usize..][..bytes.len()], bytes);
            let length = bytes.len() as u64;
            read.push(decode_block(bytes).expect("a block"));
            assert_eq!(reader.last_length, length);
        }
        assert_eq!((reader.read, read), (2, vec![block(), second]));
        let other = directory.join("other");
        std::fs::write(&other, b"SQLite format 3\0").expect("written");
        assert!(matches!(Reader::open(&other), Err(ReadError::NotABlockLog)));
        std::fs::remove_dir_all(&directory).expect("removed");
    }
}
