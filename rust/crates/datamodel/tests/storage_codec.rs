use datamodel::codec::{self, Malformed};
use datamodel::entities::core::{NonEmptyBytes, PositiveU32, PositiveU64};
use datamodel::storage::{
    ChunkIndex, ChunkRoot, ChunkScheme, EntitySeriesFacts, PrunedCount, SeriesHead, SeriesRoot,
};

fn chunk_root() -> ChunkRoot {
    ChunkRoot {
        scheme: ChunkScheme::WriteOrdered,
        records: PositiveU32(7),
        byte_length: PositiveU64(70_000),
        data: Some(NonEmptyBytes(vec![1, 2, 3])),
        data_ext_pages: vec![2, 300, 70_000],
        scheme_facts: Some(NonEmptyBytes(vec![0x10, 3])),
        range: Some(NonEmptyBytes(vec![0, 9])),
    }
}

fn encoded(root: &ChunkRoot) -> Vec<u8> {
    let mut bytes = Vec::new();
    root.encode(&mut bytes);
    bytes
}

#[test]
fn a_value_is_decoded_as_it_was_encoded() {
    let root = chunk_root();
    assert_eq!(ChunkRoot::decode(&encoded(&root)), Ok(root.clone()));
    let series = SeriesRoot {
        head: SeriesHead {
            key_length: 12,
            next_number: PositiveU64(4),
            facts: Some(NonEmptyBytes(vec![9; 32])),
            chunk_index: ChunkIndex {
                chunks: vec![5, 300],
                chunk_indexes: vec![70_000],
            },
        },
        chunk: Some(root),
    };
    let mut bytes = Vec::new();
    series.encode(&mut bytes);
    assert_eq!(SeriesRoot::decode(&bytes), Ok(series));
}

#[test]
fn a_chunk_index_with_no_reference_is_left_out_of_its_head() {
    let head = SeriesHead {
        key_length: 12,
        next_number: PositiveU64(4),
        facts: None,
        chunk_index: ChunkIndex {
            chunks: Vec::new(),
            chunk_indexes: Vec::new(),
        },
    };
    let mut bytes = Vec::new();
    head.encode(&mut bytes);
    assert_eq!(bytes, [0x08, 12, 0x10, 4]);
    assert_eq!(SeriesHead::decode(&bytes), Ok(head));
    assert_eq!(
        SeriesHead::decode(&[0x08, 12, 0x10, 4, 0x22, 0]),
        Err(Malformed)
    );
}

#[test]
fn a_field_at_its_zero_value_is_left_out_and_an_absent_field_is_its_zero_value() {
    let root = ChunkRoot {
        data: None,
        data_ext_pages: Vec::new(),
        scheme_facts: None,
        range: None,
        ..chunk_root()
    };
    assert_eq!(encoded(&root), [0x08, 1, 0x10, 7, 0x18, 0xf0, 0xa2, 0x04]);
    assert_eq!(ChunkRoot::decode(&encoded(&root)), Ok(root));
}

#[test]
fn a_field_written_at_its_zero_value_is_refused() {
    let mut bytes = encoded(&chunk_root());
    let at = bytes
        .iter()
        .position(|&byte| byte == 0x10)
        .expect("the field 2");
    bytes[at + 1] = 0;
    assert_eq!(ChunkRoot::decode(&bytes), Err(Malformed));
}

#[test]
fn an_enum_that_is_left_out_or_has_a_case_not_declared_is_refused() {
    assert_eq!(ChunkRoot::decode(&[0x10, 7]), Err(Malformed));
    assert_eq!(ChunkRoot::decode(&[0x08, 2, 0x10, 7]), Err(Malformed));
}

#[test]
fn a_tag_that_is_not_declared_is_refused() {
    let mut bytes = encoded(&chunk_root());
    codec::put_varint_field(&mut bytes, 8, 1);
    assert_eq!(ChunkRoot::decode(&bytes), Err(Malformed));
}

#[test]
fn an_optional_record_that_is_present_and_empty_is_not_absent() {
    let facts = EntitySeriesFacts {
        group_hash: None,
        next_entity_id: None,
        pruned: PrunedCount {
            entities: 0,
            versions: 0,
        },
    };
    let mut bytes = Vec::new();
    facts.encode(&mut bytes);
    assert_eq!(bytes, []);
    assert_eq!(EntitySeriesFacts::decode(&[]), Ok(facts));
    assert_eq!(EntitySeriesFacts::decode(&[0x1a, 0]), Err(Malformed));
}
