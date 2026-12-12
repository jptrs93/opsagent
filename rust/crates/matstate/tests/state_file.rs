use matstate::pages::{layout, root_slot::RootSlotPage};
use matstate::{Changes, Database, DeadShare, Error, PageSize, Record, SeriesSpec, Step};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    os::unix::fs::FileExt,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

const SIZE: usize = 4096;
const TABLE: &[SeriesSpec] = &[
    SeriesSpec {
        id: 1,
        key_length: 4,
    },
    SeriesSpec {
        id: 2,
        key_length: 4,
    },
];
struct Db(PathBuf);
impl Db {
    fn path() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "matstate-refactor-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        Db(path)
    }
    fn new() -> (Self, Database) {
        let db = Self::path();
        let state = Database::create(&db.0, size(), TABLE).unwrap();
        (db, state)
    }
    fn open(&self) -> Database {
        Database::open(&self.0, size(), TABLE).unwrap()
    }
}
impl Drop for Db {
    fn drop(&mut self) {
        fs::remove_file(&self.0).unwrap();
    }
}
fn size() -> PageSize {
    PageSize::new(SIZE as u32).unwrap()
}
fn add(s: &mut Database<impl matstate::Indexes>, id: u32, key: u32, bytes: &[u8]) {
    let mut w = s.begin_write();
    w.apply(
        id,
        Changes {
            adds: &[(&key.to_be_bytes(), bytes)],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
}
fn patch(s: &mut Database, key: u32, bytes: &[u8]) -> Record {
    let mut w = s.begin_write();
    let old = w
        .apply(
            1,
            Changes {
                patches: &[(&key.to_be_bytes(), bytes)],
                ..Default::default()
            },
        )
        .unwrap();
    let record = old.patched[0].clone();
    w.commit(vec![]).unwrap();
    record
}
fn prune(s: &mut Database<impl matstate::Indexes>, keys: &[u32]) -> Vec<Record> {
    let keys: Vec<_> = keys.iter().map(|k| k.to_be_bytes()).collect();
    let refs: Vec<_> = keys.iter().map(|k| k.as_slice()).collect();
    let mut w = s.begin_write();
    let old = w
        .apply(
            1,
            Changes {
                prunes: &refs,
                ..Default::default()
            },
        )
        .unwrap();
    let records = old.pruned.clone();
    w.commit(vec![]).unwrap();
    records
}
fn records(s: &Database, id: u32) -> Vec<Record> {
    s.scan(id).flat_map(Result::unwrap).collect()
}
fn roundtrip(db: &Db, s: &mut Database) {
    s.sync().unwrap();
    let other = db.open();
    assert_eq!(s.state.free, other.state.free);
    assert_eq!(s.state.cache.pages, other.state.cache.pages);
    assert_eq!(s.indexes, other.indexes);
    assert_eq!(s.state.root_seq, other.state.root_seq);
    assert_eq!(s.state.facts, other.state.facts);
    for &id in s.state.series.keys() {
        assert_eq!(records(s, id), records(&other, id));
        assert_eq!(s.state.series[&id].records, other.state.series[&id].records);
        assert_eq!(s.state.series[&id].leaves, other.state.series[&id].leaves);
    }
}
#[test]
fn one_call_applies_adds_prunes_and_full_replacements() {
    let (db, mut s) = Db::new();
    add(&mut s, 1, 1, b"first");
    add(&mut s, 1, 2, b"second");
    add(&mut s, 1, 3, b"third");
    let mut w = s.begin_write();
    let old = w
        .apply(
            1,
            Changes {
                adds: &[(&4u32.to_be_bytes(), b"added")],
                prunes: &[&3u32.to_be_bytes(), &1u32.to_be_bytes()],
                patches: &[(&2u32.to_be_bytes(), b"replacement")],
            },
        )
        .unwrap();
    assert_eq!(
        old.pruned.iter().map(|r| &r.bytes[..]).collect::<Vec<_>>(),
        [b"third", b"first"]
    );
    assert_eq!(old.patched[0].bytes, b"second");
    let replaced = old.patched[0].number;
    w.set_facts(1, b"one".to_vec());
    w.apply(
        2,
        Changes {
            adds: &[(&2u32.to_be_bytes(), b"separate")],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(b"both".to_vec()).unwrap();
    assert_eq!(
        records(&s, 1)
            .iter()
            .map(|r| r.bytes.as_slice())
            .collect::<Vec<_>>(),
        [&b"added"[..], b"replacement"]
    );
    assert_eq!(records(&s, 2)[0].bytes, b"separate");
    assert_eq!(s.state.head(1).facts(), b"one");
    assert!(
        s.indexes[&1]
            .range(&s.state, replaced, replaced)
            .unwrap()
            .is_empty()
    );
    assert_eq!(s.indexes[&1].find(&2u32.to_be_bytes()).count(), 1);
    roundtrip(&db, &mut s);
}

#[test]
#[should_panic(expected = "one change per key")]
fn a_batch_cannot_both_patch_and_prune_a_key() {
    let (_db, mut s) = Db::new();
    s.begin_write()
        .apply(
            1,
            Changes {
                patches: &[(b"same", b"new")],
                prunes: &[b"same"],
                adds: &[],
            },
        )
        .unwrap();
}

#[test]
#[should_panic(expected = "a prune or patch of a held key")]
fn a_patch_requires_a_previous_value() {
    let (_db, mut s) = Db::new();
    patch(&mut s, 4, b"new");
}

#[test]
#[should_panic(expected = "one call per series")]
fn a_write_cannot_submit_a_second_batch_for_a_series() {
    let (_db, mut s) = Db::new();
    let mut w = s.begin_write();
    w.apply(1, Changes::default()).unwrap();
    w.apply(1, Changes::default()).unwrap();
}

#[test]
fn unwritten_versions_share_a_reservation_while_readers_keep_their_bytes() {
    let (db, mut s) = Db::new();
    add(&mut s, 1, 1, b"original");
    let page = s.state.series[&1].page;
    let (readers, mark) = s.state.init_query(1, |r| r.collect());
    for n in 1..=100 {
        patch(&mut s, 1, &[n]);
        assert_eq!(s.state.series[&1].page, page);
    }
    assert_eq!(s.state.cache.unwritten.len(), 1);
    assert!(s.state.unsynced.pages.is_empty());
    assert!(db.open().state.series.is_empty());
    s.sync().unwrap();
    assert_eq!(readers[0].read_all().unwrap()[0].bytes, b"original");
    s.state.finish_query(mark);
    assert_eq!(records(&db.open(), 1)[0].bytes, [100]);
    assert!(s.state.cache.unwritten.is_empty());
}

#[test]
fn old_data_waits_for_both_the_reader_and_the_durable_root() {
    let (db, mut s) = Db::new();
    let value = vec![3; SIZE * 37];
    add(&mut s, 1, 1, &value);
    s.sync().unwrap();
    let (readers, mark) = s.state.init_query(1, |r| r.collect());
    let (_, other) = s.state.init_query(2, |r| r.collect());
    patch(&mut s, 1, b"replacement");
    s.sync().unwrap();
    let held = s.state.free.free_count;
    add(&mut s, 2, 1, &vec![5; SIZE * 39]);
    s.sync().unwrap();
    assert_eq!(readers[0].read_all().unwrap()[0].bytes, value);
    assert!(held < s.state.file.page_count);
    assert!(!s.state.series[&1].orphans.is_empty());
    s.state.finish_query(mark);
    assert!(s.state.series[&1].orphans.is_empty());
    s.state.finish_query(other);
    let (_, mark) = s.state.init_query(1, |r| r.collect());
    prune(&mut s, &[1]);
    s.state.finish_query(mark);
    assert!(!s.state.series[&1].orphans.is_empty());
    roundtrip(&db, &mut s);
    assert!(s.state.series[&1].orphans.is_empty());
}

#[test]
fn aborted_and_failed_writes_leave_the_index_and_allocator_unchanged() {
    let (db, mut s) = Db::new();
    add(&mut s, 1, 7, b"before");
    s.sync().unwrap();
    let before = (
        s.state.root_seq,
        s.state.free.clone(),
        s.indexes.clone(),
        s.state.cache.pages.clone(),
    );
    let value = vec![2; SIZE * 4];
    for fail in [false, true] {
        if fail {
            s.state.file.file = Arc::new(File::open(&db.0).unwrap());
        }
        let mut w = s.begin_write();
        w.apply(
            1,
            Changes {
                patches: &[(&7u32.to_be_bytes(), &value)],
                ..Default::default()
            },
        )
        .unwrap();
        if fail {
            assert!(matches!(w.commit(vec![1]), Err(Error::Io(_))));
        } else {
            drop(w);
        }
        assert_eq!(
            before,
            (
                s.state.root_seq,
                s.state.free.clone(),
                s.indexes.clone(),
                s.state.cache.pages.clone()
            )
        );
    }
    assert_eq!(records(&db.open(), 1)[0].bytes, b"before");
}

#[test]
fn a_metadata_prune_leaves_the_blob_pages_untouched() {
    let (db, mut s) = Db::new();
    let mut w = s.begin_write();
    let keys: Vec<_> = (0..100u32).map(u32::to_be_bytes).collect();
    let value = vec![7; 2500];
    let adds: Vec<_> = keys
        .iter()
        .map(|k| (k.as_slice(), value.as_slice()))
        .collect();
    w.apply(
        1,
        Changes {
            adds: &adds,
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    s.sync().unwrap();
    let pages = |s: &Database| {
        s.state
            .chunks(1)
            .flat_map(|c| c.pages().iter().collect::<Vec<_>>())
            .collect::<Vec<_>>()
    };
    let before = pages(&s);
    prune(&mut s, &[2, 12, 77]);
    assert!(s.state.unsynced.pages.is_empty());
    assert_eq!(pages(&s), before);
    assert_eq!(records(&s, 1).len(), 97);
    assert_eq!(s.state.chunks(1).map(|r| r.dead().len()).sum::<usize>(), 3);
    roundtrip(&db, &mut s);
}

#[test]
fn a_batch_overflowing_the_open_dead_list_seals_then_compacts() {
    let (db, mut s) = Db::new();
    let keys: Vec<_> = (0..200u32).map(u32::to_be_bytes).collect();
    let adds: Vec<_> = keys.iter().map(|k| (k.as_slice(), &b"x"[..])).collect();
    let mut w = s.begin_write();
    w.apply(
        1,
        Changes {
            adds: &adds,
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    prune(&mut s, &(0..110).collect::<Vec<_>>());
    let before = records(&s, 1);
    assert_eq!(before.len(), 90);
    assert_eq!(s.state.chunks(1).next().unwrap().dead().len(), 110);
    let (readers, mark) = s.state.init_query(1, |r| r.collect());
    let done = s.compact(&mut DeadShare::default()).unwrap();
    assert_eq!(done.steps, 1);
    assert!(done.bytes_given_back > 0);
    assert!(s.state.chunks(1).next().unwrap().dead().is_empty());
    assert_eq!(records(&s, 1), before);
    s.sync().unwrap();
    assert_eq!(readers[0].read_all().unwrap(), before);
    s.state.finish_query(mark);
    assert_eq!(db.open().state.free, s.state.free);
}

#[test]
fn a_record_beginning_after_another_and_spanning_several_pages_is_found() {
    let (db, mut s) = Db::new();
    let value = vec![9; SIZE * 5];
    let mut w = s.begin_write();
    w.apply(
        1,
        Changes {
            adds: &[(b"aaa1", b"one"), (b"aaa2", &value), (b"aaa3", b"three")],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    let reader = s.state.chunks(1).next().unwrap();
    assert_eq!(reader.read_range(2, 2).unwrap()[0].bytes, value);
    assert_eq!(reader.read_numbers(&[1, 2, 3]).unwrap(), records(&s, 1));
    roundtrip(&db, &mut s);
}

#[test]
fn an_inline_append_preserves_the_continuation_before_the_first_record() {
    let (db, mut s) = Db::new();
    let large = vec![7; SIZE];
    add(&mut s, 1, 1, &large);
    let head = s.state.head(1);
    let continuation = head.inline().to_vec();
    assert!(!continuation.is_empty());
    assert_eq!(head.inline_record_start() as usize, continuation.len());

    add(&mut s, 1, 2, b"two");
    add(&mut s, 1, 3, b"three");
    let head = s.state.head(1);
    assert_eq!(head.inline_record_start() as usize, continuation.len());
    assert!(head.inline().starts_with(&continuation));
    assert_eq!(head.open_pages().len(), 1);

    // Spill the continuation and both inline records onto the next data page.
    add(&mut s, 1, 4, &large);
    let head = s.state.head(1);
    assert_eq!(head.open_first_numbers().iter().collect::<Vec<_>>(), [1, 2]);
    let chunk = s.state.chunks(1).next().unwrap();
    let all = chunk.read_all().unwrap();
    assert_eq!(all[0].bytes, large);
    assert_eq!(all[1].bytes, b"two");
    assert_eq!(all[2].bytes, b"three");
    assert_eq!(all[3].bytes, large);
    assert_eq!(chunk.read_range(3, 4).unwrap(), all[2..]);
    roundtrip(&db, &mut s);
}

#[test]
fn ranges_skip_earlier_deaths_and_advance_past_consecutive_deaths() {
    let (db, mut s) = Db::new();
    for key in 1..=10 {
        add(&mut s, 1, key, b"value");
    }
    prune(&mut s, &[1, 3, 4, 7, 9, 10]);
    let chunk = s.state.chunks(1).next().unwrap();
    let numbers = |records: Vec<Record>| records.into_iter().map(|r| r.number).collect::<Vec<_>>();
    assert_eq!(numbers(chunk.read_all().unwrap()), [2, 5, 6, 8]);
    assert_eq!(numbers(chunk.read_range(3, 9).unwrap()), [5, 6, 8]);
    assert_eq!(numbers(chunk.read_range(5, 7).unwrap()), [5, 6]);
    assert!(chunk.read_range(7, 7).unwrap().is_empty());
    assert_eq!(
        numbers(chunk.read_numbers(&[2, 4, 5, 7, 8, 9]).unwrap()),
        [2, 5, 8]
    );
    roundtrip(&db, &mut s);
}

#[test]
fn growth_of_series_facts_spills_inline_records_without_sealing() {
    let (db, mut s) = Db::new();
    add(&mut s, 1, 1, &vec![3; 2000]);
    let mut w = s.begin_write();
    w.set_facts(1, vec![7; 1600]);
    w.commit(vec![]).unwrap();
    assert!(s.state.head(1).inline().is_empty());
    assert_eq!(s.state.head(1).open_first_number(), 1);
    assert_eq!(s.state.head(1).open_pages().len(), 1);
    assert!(s.state.head(1).last_page_gap() > 0);
    assert_eq!(s.state.head(1).facts(), vec![7; 1600]);
    assert_eq!(records(&s, 1)[0].bytes, vec![3; 2000]);
    roundtrip(&db, &mut s);
}

#[test]
fn a_short_page_is_replaced_only_on_the_next_spill() {
    let (db, mut s) = Db::new();
    // The second page contains only zeros, both payload and unused space.
    let large = vec![0; SIZE + 3000];
    add(&mut s, 1, 1, &large);
    roundtrip(&db, &mut s);
    let mut s = db.open();
    let head = s.state.head(1);
    let old = head.open_pages().get(1);
    let gap = head.last_page_gap();
    assert!(gap > 0);
    assert_eq!(head.open_first_numbers().get(1), 1);
    assert!(head.inline().is_empty());

    add(&mut s, 1, 2, &[2; 2000]);
    assert_eq!(s.state.head(1).open_pages().get(1), old);
    assert_eq!(s.state.head(1).last_page_gap(), gap);
    assert!(s.state.unsynced.pages.is_empty());
    roundtrip(&db, &mut s);
    let (before, mark) = s.state.init_query(1, |r| r.collect());
    let expected = before[0].read_all().unwrap();
    assert_eq!(expected[0].bytes, large);

    // Record 2 now starts inside the old gap and continues inline.
    add(&mut s, 1, 3, &[3; 1100]);
    let head = s.state.head(1);
    assert_ne!(head.open_pages().get(1), old);
    assert_eq!(head.last_page_gap(), 0);
    assert_eq!(head.open_first_numbers().get(1), 2);
    assert!(head.inline_record_start() > 0);
    s.sync().unwrap();
    assert_eq!(before[0].read_all().unwrap(), expected);
    assert!(!s.state.series[&1].orphans.is_empty());
    s.state.finish_query(mark);
    let current = s.state.chunks(1).next().unwrap();
    assert_eq!(current.read_range(1, 2).unwrap(), expected);
    assert_eq!(current.read_range(3, 3).unwrap()[0].bytes, [3; 1100]);
    roundtrip(&db, &mut s);
}

#[test]
fn small_appends_fill_chunks_across_repeated_spills() {
    let (db, mut s) = Db::new();
    for n in 1..=100 {
        add(&mut s, 1, n, &[n as u8; 1500]);
    }
    let chunks = s.state.chunks(1).collect::<Vec<_>>();
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].pages().len(), 32);
    assert_eq!(chunks[1].offset, None);
    let all = records(&s, 1);
    assert_eq!(all.len(), 100);
    for n in 1..=100 {
        let key = u32::to_be_bytes(n);
        let r = s.indexes[&1].get(&s.state, &key).unwrap().unwrap();
        assert_eq!(r.bytes, [n as u8; 1500]);
        assert_eq!(r, all[n as usize - 1]);
    }
    roundtrip(&db, &mut s);
}

#[test]
fn repeated_prunes_split_a_full_leaf_by_bytes() {
    use matstate::pages::sealed_chunk_roots::SealedChunkRootsPage;
    let (db, mut s) = Db::new();
    // Each large record starts a new chunk. The first four chunks
    // each have 31 data pages and share one sealed roots page.
    let large = vec![1; 30 * SIZE];
    for group in 0..5 {
        let first = group * 200;
        let keys: Vec<_> = (first..first + 200).map(u32::to_be_bytes).collect();
        let mut adds: Vec<_> = keys.iter().map(|k| (k.as_slice(), &b"x"[..])).collect();
        adds[0].1 = &large;
        let mut w = s.begin_write();
        w.apply(
            1,
            Changes {
                adds: &adds,
                ..Default::default()
            },
        )
        .unwrap();
        w.commit(vec![]).unwrap();
    }
    assert_eq!(s.state.series[&1].leaves.len(), 1);
    // Grow just the first two roots. The closest split by byte size
    // puts the first root on one page and the other three on another.
    prune(&mut s, &(1..=199).chain(201..=301).collect::<Vec<_>>());
    assert_eq!(s.state.series[&1].leaves.len(), 1);
    for key in 302..=330 {
        prune(&mut s, &[key]);
    }
    let groups: Vec<_> = s.state.series[&1]
        .leaves
        .values()
        .map(|n| {
            let leaf = SealedChunkRootsPage {
                bytes: &s.state.cache.pages[n][..],
            };
            (leaf.count(), leaf.used())
        })
        .collect();
    assert_eq!(groups.len(), 2);
    assert_eq!((groups[0].0, groups[1].0), (1, 3));
    assert!(groups[0].1.abs_diff(groups[1].1) < SIZE / 10);
    assert_eq!(records(&s, 1).len(), 671);
    roundtrip(&db, &mut s);
}

#[test]
fn a_bad_page_of_the_last_write_falls_back_to_the_previous_root() {
    let (db, mut s) = Db::new();
    add(&mut s, 1, 1, b"old");
    s.sync().unwrap();
    patch(&mut s, 1, &vec![7; SIZE * 3]);
    s.sync().unwrap();
    let page = s.state.chunks(1).next().unwrap().pages().get(0);
    s.state
        .file
        .file
        .write_all_at(&[4], page as u64 * SIZE as u64 + 23)
        .unwrap();
    assert!(matches!(
        s.indexes[&1].last(&s.state, &1u32.to_be_bytes()),
        Err(Error::Corrupt(_))
    ));
    assert_eq!(records(&db.open(), 1)[0].bytes, b"old");
}

#[test]
fn a_large_write_syncs_data_before_publishing_an_empty_written_list() {
    let (db, mut s) = Db::new();
    let value = vec![5; SIZE * 64];
    let keys: Vec<_> = (0..17u32).map(u32::to_be_bytes).collect();
    let adds: Vec<_> = keys
        .iter()
        .map(|k| (k.as_slice(), value.as_slice()))
        .collect();
    let mut w = s.begin_write();
    w.apply(
        1,
        Changes {
            adds: &adds,
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    assert!(s.state.unsynced.pages.len() > 1000);
    roundtrip(&db, &mut s);
    let root = RootSlotPage {
        bytes: s.state.file.read_page(s.state.slot.page()).unwrap(),
    };
    assert!(root.written().is_empty());
    assert!(layout::checksum_holds(&root.bytes));
}

#[test]
fn mixed_batches_match_an_independent_model_across_reopens() {
    let (db, mut s) = Db::new();
    let mut held = BTreeMap::<u32, (u64, Vec<u8>)>::new();
    let mut order = 0;
    let mut seed = 71821u64;
    let mut random = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as u32
    };
    for round in 0..180 {
        let mut adds = vec![];
        let mut patches = vec![];
        let mut prunes = vec![];
        let mut touched = std::collections::BTreeSet::new();
        for _ in 0..9 {
            let key = random() % 120;
            if !touched.insert(key) {
                continue;
            }
            let length = match random() % 8 {
                0 => SIZE * 3 + 1,
                1 => SIZE - 12,
                2 => 8000,
                _ => (random() % 1000) as usize,
            };
            let bytes = vec![round as u8; length];
            if !held.contains_key(&key) {
                adds.push((key.to_be_bytes(), bytes));
            } else if random() % 2 == 0 {
                prunes.push(key.to_be_bytes());
            } else {
                patches.push((key.to_be_bytes(), bytes));
            }
        }
        let mut w = s.begin_write();
        let old = w
            .apply(
                1,
                Changes {
                    adds: &adds
                        .iter()
                        .map(|(k, v)| (k.as_slice(), v.as_slice()))
                        .collect::<Vec<_>>(),
                    patches: &patches
                        .iter()
                        .map(|(k, v)| (k.as_slice(), v.as_slice()))
                        .collect::<Vec<_>>(),
                    prunes: &prunes.iter().map(|k| k.as_slice()).collect::<Vec<_>>(),
                },
            )
            .unwrap();
        for r in old.pruned.iter().chain(&old.patched) {
            let k = u32::from_be_bytes(r.key.as_slice().try_into().unwrap());
            assert_eq!(held.remove(&k).unwrap().1, r.bytes);
        }
        for (key, bytes) in adds.into_iter().chain(patches) {
            order += 1;
            held.insert(u32::from_be_bytes(key), (order, bytes));
        }
        w.set_facts(1, vec![round as u8; round % 129]);
        w.commit(vec![round as u8]).unwrap();
        if round % 3 == 0 {
            s.compact(&mut DeadShare {
                due_per_cent: 17,
                ..DeadShare::default()
            })
            .unwrap();
        }
        if round % 15 == 0 {
            roundtrip(&db, &mut s);
            s = db.open();
        }
        let mut expected: Vec<_> = held.iter().collect();
        expected.sort_by_key(|(_, v)| v.0);
        let got = records(&s, 1);
        assert_eq!(got.len(), held.len());
        for ((key, (_, bytes)), r) in expected.into_iter().zip(got) {
            assert_eq!(r.key, key.to_be_bytes());
            assert_eq!(&r.bytes, bytes);
            let (_, n) = s.indexes[&1].find(&r.key).next().unwrap();
            assert_eq!(s.indexes[&1].range(&s.state, n, n).unwrap()[0], r);
        }
    }
    roundtrip(&db, &mut s);
}

#[test]
fn a_shrinking_leaf_merges_at_three_quarters_without_rewriting_data() {
    let (db, mut s) = Db::new();
    let large = vec![1; SIZE * 32];
    for key in 0..12 {
        add(&mut s, 1, key, &large);
    }
    s.sync().unwrap();
    let leaves = |s: &Database| s.state.series[&1].leaves.len();
    assert_eq!(leaves(&s), 3);
    let (before, mark) = s.state.init_query(1, |r| r.collect());
    prune(&mut s, &[0]);
    assert_eq!(leaves(&s), 3);
    // Also remove the entire middle leaf, making the outer two neighbours.
    prune(&mut s, &[1, 4, 5, 6, 7]);
    assert_eq!(leaves(&s), 1);
    assert!(s.state.unsynced.pages.is_empty());
    for (was, now) in before[2..4]
        .iter()
        .chain(&before[8..])
        .zip(s.state.chunks(1))
    {
        assert_eq!(was.pages(), now.pages());
    }
    s.sync().unwrap();
    assert_eq!(before[0].read_all().unwrap()[0].bytes, large);
    s.state.finish_query(mark);
    assert_eq!(records(&s, 1).len(), 6);
    roundtrip(&db, &mut s);
}

#[test]
fn dead_bytes_include_framing_and_survive_sealing_and_reopen() {
    let (db, mut s) = Db::new();
    for n in 1..=100 {
        add(&mut s, 1, n, &[1; 4]);
    }
    // A short frame is 1 length byte + 1 number byte + 4 key + 4 value.
    // The larger value needs two bytes for its frame length.
    add(&mut s, 1, 101, &[2; 2000]);
    patch(&mut s, 101, b"new");
    prune(&mut s, &[3]);
    assert_eq!(s.state.head(1).open_dead_bytes(), 2007 + 10);
    let seq = s.state.root_seq;
    assert_eq!(s.compact(&mut DeadShare::default()).unwrap().steps, 0);
    assert_eq!(s.state.root_seq, seq);
    prune(&mut s, &(4..=66).collect::<Vec<_>>());
    prune(&mut s, &[1]);
    let expected = records(&s, 1);
    roundtrip(&db, &mut s);
    let mut reopened = db.open();
    let dead = 2007 + 65 * 10;
    assert_eq!(reopened.state.chunks(1).next().unwrap().dead_bytes(), dead);
    let done = reopened.compact(&mut DeadShare::default()).unwrap();
    assert_eq!(done.bytes_given_back, dead);
    assert_eq!(reopened.state.chunks(1).next().unwrap().dead_bytes(), 0);
    assert_eq!(records(&reopened, 1), expected);
    roundtrip(&db, &mut reopened);
}

#[test]
fn the_default_strategy_combines_small_sealed_chunks_and_keeps_the_tail_open() {
    let (db, mut s) = Db::new();
    for i in 0..2 {
        add(&mut s, 1, i as u32, b"sealed");
        let mut c = s.begin_compaction();
        c.run(1, &[Step { chunks: i..i + 1 }]).unwrap();
        c.commit().unwrap();
    }
    add(&mut s, 1, 2, b"inline");
    let expected = records(&s, 1);
    let mut separate = DeadShare {
        merge_per_cent: 0,
        ..Default::default()
    };
    assert_eq!(s.compact(&mut separate).unwrap().steps, 0);
    let done = s.compact(&mut DeadShare::default()).unwrap();
    assert_eq!((done.chunks_read, done.chunks_written), (2, 1));
    assert_eq!(s.state.head(1).open_first_number(), 3);
    assert_eq!(records(&s, 1), expected);
    roundtrip(&db, &mut s);
}

#[test]
fn dead_share_reassesses_after_twenty_more_removals_per_series() {
    let (db, mut s) = Db::new();
    for key in 1..=60 {
        add(&mut s, 1, key, b"record");
    }
    let mut c = s.begin_compaction();
    c.run(1, &[Step { chunks: 0..1 }]).unwrap();
    c.commit().unwrap();

    let mut strategy = DeadShare::default();
    assert_eq!(s.compact(&mut strategy).unwrap().steps, 0);
    assert_eq!(strategy.last_assessed[&1], 0);

    // One third dead. An assessment advances the count even without a rewrite.
    prune(&mut s, &(1..=20).collect::<Vec<_>>());
    assert_eq!(s.compact(&mut strategy).unwrap().steps, 0);
    assert_eq!(strategy.last_assessed[&1], 20);

    // Now more than half dead, but only 19 new removals since the last pass.
    prune(&mut s, &(21..=39).collect::<Vec<_>>());
    add(&mut s, 2, 1, b"other series");
    assert_eq!(s.compact(&mut strategy).unwrap().steps, 0);
    assert_eq!(strategy.last_assessed[&1], 20);
    assert_eq!(strategy.last_assessed[&2], 0);
    patch(&mut s, 40, b"new");
    let expected = records(&s, 1);
    assert_eq!(s.compact(&mut strategy).unwrap().steps, 1);
    assert_eq!(strategy.last_assessed[&1], 40);
    assert_eq!(s.compact(&mut strategy).unwrap().steps, 0);
    assert_eq!(records(&s, 1), expected);
    roundtrip(&db, &mut s);
}

#[test]
fn open_prunes_trigger_assessment_when_an_append_seals_the_chunk() {
    let (db, mut s) = Db::new();
    let mut strategy = DeadShare {
        minimum_new_prunes: 1,
        ..Default::default()
    };
    add(&mut s, 1, 1, &[1; 2000]);
    add(&mut s, 1, 2, b"survivor");
    prune(&mut s, &[1]);
    assert_eq!(s.compact(&mut strategy).unwrap().steps, 0);
    assert_eq!(strategy.last_assessed[&1], 0);

    add(&mut s, 1, 3, &vec![3; SIZE * 32]);
    assert_eq!(s.compact(&mut strategy).unwrap().steps, 1);
    assert_eq!(strategy.last_assessed[&1], 1);
    roundtrip(&db, &mut s);
}

#[test]
fn every_pass_visits_all_stored_series_even_after_an_empty_plan() {
    struct Visit(Vec<(u32, usize)>);
    impl matstate::Strategy for Visit {
        fn steps(&mut self, view: &matstate::SeriesView<'_>) -> Vec<Step> {
            self.0.push((view.series, view.chunks().len()));
            Vec::new()
        }
    }

    let (db, mut s) = Db::new();
    add(&mut s, 1, 1, &vec![1; SIZE * 32]);
    add(&mut s, 1, 2, b"inline");
    add(&mut s, 2, 1, b"only open");
    s.sync().unwrap();
    let mut s = db.open();
    let seq = s.state.root_seq;
    for _ in 0..2 {
        let mut visit = Visit(Vec::new());
        assert_eq!(s.compact(&mut visit).unwrap().steps, 0);
        assert_eq!(visit.0, [(1, 2), (2, 1)]);
        assert_eq!(s.state.root_seq, seq);
    }
}

#[test]
fn a_strategy_can_spread_work_over_successive_calls() {
    struct OnePair;
    impl matstate::Strategy for OnePair {
        fn steps(&mut self, view: &matstate::SeriesView<'_>) -> Vec<Step> {
            if view.chunks().len() >= 2 {
                vec![Step { chunks: 0..2 }]
            } else {
                Vec::new()
            }
        }
    }

    let (db, mut s) = Db::new();
    for i in 0..3 {
        add(&mut s, 1, i as u32, b"sealed");
        let mut c = s.begin_compaction();
        c.run(1, &[Step { chunks: i..i + 1 }]).unwrap();
        c.commit().unwrap();
    }
    let expected = records(&s, 1);
    assert_eq!(s.compact(&mut OnePair).unwrap().steps, 1);
    assert_eq!(s.compact(&mut OnePair).unwrap().steps, 1);
    assert_eq!(s.compact(&mut OnePair).unwrap().steps, 0);
    assert_eq!(records(&s, 1), expected);
    roundtrip(&db, &mut s);
}

#[test]
fn a_chunk_index_can_replace_and_drop_its_oldest_leaves() {
    let (db, mut s) = Db::new();
    // Each large record forms a sealed chunk. A half-full leaf holds four.
    let value = vec![2; 32 * SIZE];
    for group in 0..17u32 {
        let keys: Vec<_> = (group * 16..(group + 1) * 16)
            .map(u32::to_be_bytes)
            .collect();
        let adds: Vec<_> = keys
            .iter()
            .map(|key| (key.as_slice(), value.as_slice()))
            .collect();
        let mut w = s.begin_write();
        w.apply(
            1,
            Changes {
                adds: &adds,
                ..Default::default()
            },
        )
        .unwrap();
        w.commit(vec![]).unwrap();
    }
    s.sync().unwrap();
    let before = s.state.head(1).index_pages().get(0);
    assert_eq!(db.open().state.free, s.state.free);
    prune(&mut s, &[0]);
    let after = s.state.head(1).index_pages().get(0);
    assert_ne!(before, after);
    prune(&mut s, &[1]);
    assert_eq!(s.state.head(1).index_pages().get(0), after);
    prune(&mut s, &(2..16).collect::<Vec<_>>());
    assert_eq!(s.state.head(1).root_pages().len(), 64);
    assert!(s.state.head(1).index_pages().is_empty());
    roundtrip(&db, &mut s);
    prune(&mut s, &(16..256).collect::<Vec<_>>());
    assert!(s.state.head(1).index_pages().is_empty());
    assert_eq!(s.state.series[&1].records, 16);
    roundtrip(&db, &mut s);
}

#[test]
fn a_run_can_cross_a_leaf_and_the_open_chunk_without_changing_the_index() {
    let (db, mut s) = Db::new();
    let value = vec![1; SIZE * 20];
    let mut w = s.begin_write();
    w.apply(
        1,
        Changes {
            adds: &[(b"abc1", &value), (b"abc2", &value), (b"abc3", b"x")],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    s.sync().unwrap();
    let index = s.indexes.clone();
    let expected = records(&s, 1);
    let before = s.state.free.clone();
    let count = s.state.chunks(1).count();
    assert!(count >= 2);
    for abort in [true, false] {
        let mut c = s.begin_compaction();
        c.run(1, &[Step { chunks: 0..count }]).unwrap();
        if abort {
            drop(c);
            assert_eq!(s.state.free, before);
        } else {
            c.commit().unwrap();
        }
        assert_eq!(s.indexes, index);
        assert_eq!(records(&s, 1), expected);
    }
    roundtrip(&db, &mut s);
}

#[test]
fn more_deaths_than_a_single_root_holds_rewrites_the_live_records() {
    let (db, mut s) = Db::new();
    let keys: Vec<_> = (0..750u32).map(u32::to_be_bytes).collect();
    let adds: Vec<_> = keys.iter().map(|key| (key.as_slice(), &b"x"[..])).collect();
    let mut w = s.begin_write();
    w.apply(
        1,
        Changes {
            adds: &adds,
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    prune(&mut s, &(0..600).collect::<Vec<_>>());
    assert_eq!(records(&s, 1).len(), 150);
    roundtrip(&db, &mut s);
}

#[test]
fn a_file_rejects_a_mismatched_series_table() {
    let (db, mut s) = Db::new();
    add(&mut s, 1, 9, b"abc");
    s.sync().unwrap();
    for table in [
        &[][..],
        &[SeriesSpec {
            id: 1,
            key_length: 5,
        }][..],
    ] {
        assert!(matches!(
            Database::open(&db.0, size(), table),
            Err(Error::SeriesTable { series: 1, .. })
        ));
    }
}

#[test]
fn a_series_that_loses_its_last_record_retains_its_facts() {
    let (db, mut s) = Db::new();
    let mut w = s.begin_write();
    w.apply(
        1,
        Changes {
            adds: &[(b"data", b"a")],
            ..Default::default()
        },
    )
    .unwrap();
    w.set_facts(1, b"facts".to_vec());
    w.commit(vec![]).unwrap();
    let n = s.state.head(1).next_number();
    prune(&mut s, &[u32::from_be_bytes(*b"data")]);
    roundtrip(&db, &mut s);
    let mut s = db.open();
    assert_eq!(s.state.head(1).facts(), b"facts");
    assert_eq!(s.state.head(1).next_number(), n);
    assert_eq!(s.state.chunks(1).count(), 0);
    add(&mut s, 1, 1, b"b");
    assert_eq!(s.indexes[&1].range(&s.state, n, n).unwrap()[0].bytes, b"b");
}

#[test]
fn a_run_can_skip_holes_and_cross_a_bitmap_word() {
    let (_db, mut s) = Db::new();
    s.state.free.grow(100);
    s.state.free.take(100);
    s.state.free.free(&[2, 3, 60, 61, 62, 63, 64, 65, 66, 68]);
    assert_eq!(s.state.free.take_run(7), [60, 61, 62, 63, 64, 65, 66]);
    assert_eq!(s.state.free.take_run(3), [2, 3, 68]);
}

#[test]
fn a_damaged_new_slot_selects_the_older_commit() {
    let (db, mut s) = Db::new();
    add(&mut s, 1, 1, b"one");
    s.sync().unwrap();
    add(&mut s, 1, 2, b"two");
    s.sync().unwrap();
    let corrupt = |slot: matstate::Slot| {
        s.state
            .file
            .file
            .write_all_at(&[0; SIZE], slot.page() as u64 * SIZE as u64)
            .unwrap();
    };
    corrupt(s.state.slot);
    assert_eq!(records(&db.open(), 1).len(), 1);
    corrupt(s.state.slot.other());
    assert!(matches!(
        Database::open(&db.0, size(), TABLE),
        Err(Error::NoValidRoot { .. })
    ));
}

#[test]
fn an_unsynced_data_write_cannot_replace_the_previous_durable_root() {
    let (db, mut s) = Db::new();
    add(&mut s, 1, 1, &vec![13; SIZE * 4]);
    s.sync().unwrap();
    let before = records(&s, 1);
    for i in 2..6 {
        patch(&mut s, 1, &vec![i; SIZE * 3]);
    }
    assert_eq!(records(&db.open(), 1), before);
    let pages = s.state.unsynced.pages.clone();
    let root = s.state.series[&1].page;
    roundtrip(&db, &mut s);
    let slot = RootSlotPage {
        bytes: s.state.file.read_page(s.state.slot.page()).unwrap(),
    };
    assert!(slot.written().iter().eq(pages.into_iter().chain([root])));
}

#[test]
fn the_key_length_is_a_property_of_the_series() {
    let (db, mut s) = Db::new();
    add(&mut s, 1, 1, b"one");
    s.sync().unwrap();
    let table = [
        SeriesSpec {
            id: 1,
            key_length: 4,
        },
        SeriesSpec {
            id: 3,
            key_length: 0,
        },
    ];
    let mut s = Database::open(&db.0, size(), &table).unwrap();
    let mut w = s.begin_write();
    w.apply(
        3,
        Changes {
            adds: &[(b"", b"value")],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    s.sync().unwrap();
    let other = Database::open(&db.0, size(), &table).unwrap();
    assert_eq!(records(&other, 3)[0].bytes, b"value");
}

#[test]
fn failure_preparing_a_later_series_does_not_publish_an_earlier_change() {
    let (db, mut s) = Db::new();
    add(&mut s, 1, 1, b"original");
    let mut w = s.begin_write();
    w.apply(
        1,
        Changes {
            patches: &[(&1u32.to_be_bytes(), &vec![5; SIZE * 3])],
            ..Default::default()
        },
    )
    .unwrap();
    w.set_facts(2, vec![0; SIZE]);
    assert!(matches!(w.commit(vec![]), Err(Error::Capacity(_))));
    assert_eq!(records(&s, 1)[0].bytes, b"original");
    assert!(!s.state.series.contains_key(&2));
    roundtrip(&db, &mut s);
}

#[test]
fn source_and_query_index_ids_are_independent() {
    let (db, mut s) = Db::new();
    let mut w = s.begin_write();
    w.apply(
        1,
        Changes {
            adds: &[(b"abcd", b"source")],
            ..Default::default()
        },
    )
    .unwrap();
    w.set_facts(1, b"source facts".to_vec());
    w.set_query_index_facts(1, b"keys".to_vec());
    w.set_query_index_facts(9000, vec![]);
    w.commit(b"state".to_vec()).unwrap();
    let index_page = s.state.query_index_series[&1].page;
    let other = s.state.query_index_series[&9000].page;
    let mut w = s.begin_write();
    w.set_query_index_facts(1, b"updated keys".to_vec());
    w.commit(b"state".to_vec()).unwrap();
    assert_eq!(s.state.query_index_series[&1].page, index_page);
    assert!(db.open().state.query_index_series.is_empty());
    s.sync().unwrap();
    let slot = RootSlotPage {
        bytes: s.state.file.read_page(s.state.slot.page()).unwrap(),
    };
    assert_eq!(slot.format(), 5);
    assert_eq!(slot.series().len(), 1);
    assert_eq!(
        slot.query_index_series().iter().collect::<Vec<_>>(),
        [index_page, other]
    );
    assert_eq!(slot.facts(), b"state");
    let page = s.state.file.read_page(index_page).unwrap();
    assert_eq!(&page[SIZE - 4..], &1u32.to_le_bytes());
    let opened = db.open();
    assert_eq!(opened.state.free, s.state.free);
    assert_eq!(opened.state.query_index_head(1).facts(), b"updated keys");
    assert_eq!(opened.state.query_index_head(9000).query_index_id(), 9000);
    assert_eq!(opened.state.query_index_head(9000).facts(), b"");
    assert_eq!(opened.state.head(1).facts(), b"source facts");
    assert_eq!(records(&opened, 1)[0].bytes, b"source");
    assert_eq!(opened.state.series.len(), 1);
}

#[test]
fn dropping_and_recreating_a_query_index_leaves_the_source_root_alone() {
    let (db, mut s) = Db::new();
    add(&mut s, 1, 5, b"value");
    let source = s.state.series[&1].page;
    let mut w = s.begin_write();
    w.set_query_index_facts(1, vec![1]);
    w.commit(vec![]).unwrap();
    s.sync().unwrap();
    let initial = s.state.free.free_count;
    let mut w = s.begin_write();
    w.drop_query_index_series(1);
    w.commit(vec![]).unwrap();
    assert_eq!(s.state.free.free_count, initial);
    assert_eq!(db.open().state.query_index_head(1).facts(), [1]);
    s.sync().unwrap();
    assert!(db.open().state.query_index_series.is_empty());
    assert_eq!(s.state.free.free_count, initial + 1);
    let mut w = s.begin_write();
    w.set_query_index_facts(1, vec![2]);
    w.commit(vec![]).unwrap();
    s.sync().unwrap();
    let s = db.open();
    assert_eq!(s.state.query_index_head(1).facts(), [2]);
    assert_eq!(s.state.series[&1].page, source);
    assert_eq!(s.state.free.free_count, initial);
}

#[test]
fn a_damaged_query_index_falls_back_with_its_source() {
    let (db, mut s) = Db::new();
    for version in 1..=2 {
        let mut w = s.begin_write();
        w.apply(
            1,
            Changes {
                adds: &[(&[version; 4], &[version])],
                ..Default::default()
            },
        )
        .unwrap();
        w.set_query_index_facts(1, vec![version]);
        w.commit(vec![version]).unwrap();
        s.sync().unwrap();
    }
    let index = s.state.query_index_series[&1].page;
    s.state
        .file
        .file
        .write_all_at(&[0; SIZE], u64::from(index) * SIZE as u64)
        .unwrap();
    let opened = db.open();
    assert_eq!(opened.state.facts, [1]);
    assert_eq!(opened.state.query_index_head(1).facts(), [1]);
    assert_eq!(opened.state.series[&1].records, 1);
}

#[test]
fn index_only_roots_use_four_bytes_each_in_the_slot() {
    let (db, mut s) = Db::new();
    let mut w = s.begin_write();
    w.set_query_index_facts(99, vec![]);
    w.commit(vec![7; SIZE - 48 - 4]).unwrap();
    s.sync().unwrap();
    let mut s = db.open();
    assert_eq!(s.state.query_index_head(99).query_index_id(), 99);
    assert!(s.state.series.is_empty());
    let mut w = s.begin_write();
    w.set_query_index_facts(100, vec![]);
    assert!(matches!(
        w.commit(vec![7; SIZE - 48 - 4]),
        Err(Error::Capacity(_))
    ));
    assert_eq!(s.state.query_index_series.len(), 1);
}

#[test]
fn a_valid_checksum_does_not_make_an_unknown_format_readable() {
    let (db, s) = Db::new();
    let mut bytes = s.state.file.read_page(s.state.slot.page()).unwrap();
    layout::put_u32(&mut bytes, 24, u32::MAX);
    layout::write_checksum(&mut bytes);
    s.state
        .file
        .file
        .write_all_at(&bytes, s.state.slot.page() as u64 * SIZE as u64)
        .unwrap();
    assert!(matches!(
        Database::open(&db.0, size(), TABLE),
        Err(Error::NoValidRoot { .. })
    ));
}

#[test]
fn a_series_without_an_index_supports_the_same_batch_and_full_scan() {
    let file = Db::path();
    let mut db =
        Database::create_with_indexes(&file.0, size(), TABLE, matstate::KeyIndexes::new()).unwrap();
    add(&mut db, 1, 1, b"first");
    add(&mut db, 1, 2, b"second");
    let mut write = db.begin_write();
    let removed = write
        .apply(
            1,
            Changes {
                adds: &[(&3u32.to_be_bytes(), b"third")],
                prunes: &[&1u32.to_be_bytes()],
                patches: &[(&2u32.to_be_bytes(), b"new second")],
            },
        )
        .unwrap();
    assert_eq!(removed.pruned[0].bytes, b"first");
    assert_eq!(removed.patched[0].bytes, b"second");
    write.commit(vec![]).unwrap();
    // Removing all the old records discarded the previous open chunk.
    assert_eq!(db.state.head(1).open_dead_bytes(), 0);
    add(&mut db, 1, 4, b"extra");
    prune(&mut db, &[4]);
    db.sync().unwrap();
    let db =
        Database::open_with_indexes(&file.0, size(), TABLE, matstate::KeyIndexes::new()).unwrap();
    assert!(db.indexes.is_empty());
    assert_eq!(db.state.head(1).open_dead_bytes(), 11);
    let live = records(&db, 1);
    assert_eq!(live.iter().map(|r| r.number).collect::<Vec<_>>(), [3, 4]);
    let indexed = file.open();
    let keys = &indexed.indexes[&1];
    assert_eq!(keys.get(&indexed.state, &1u32.to_be_bytes()).unwrap(), None);
    assert_eq!(
        keys.get(&indexed.state, &2u32.to_be_bytes())
            .unwrap()
            .as_ref(),
        Some(&live[1])
    );
    assert_eq!(
        keys.last(&indexed.state, &[0, 0, 0]).unwrap().as_ref(),
        Some(&live[0])
    );
    assert_eq!(keys.prefix(&indexed.state, &[0, 0, 0]).unwrap(), live);
}

mod custom_indexes {
    use super::*;
    use matstate::{ChunkReader, Index, Indexes, KeyIndex, MatState, ResolvedChanges};

    // An index of the total value bytes in series 1. A snapshot stores
    // the total and the number through which it was computed.
    #[derive(Default)]
    struct ValueBytes {
        total: u64,
        through: u64,
        durable: u64,
        save: bool,
        batches: Vec<Vec<u32>>,
        compactions: Vec<(u32, u64, u64)>,
    }

    impl Index for ValueBytes {
        fn open(&mut self, state: &MatState) -> Result<(), Error> {
            if state.query_index_series.contains_key(&7) {
                let root = state.query_index_head(7);
                let facts = root.facts();
                self.total = u64::from_le_bytes(facts[..8].try_into().unwrap());
                self.durable = u64::from_le_bytes(facts[8..].try_into().unwrap());
                self.through = self.durable;
            }
            for chunk in state.chunks(1) {
                for r in chunk.read_range(self.durable + 1, u64::MAX)? {
                    self.total += r.bytes.len() as u64;
                    self.through = r.number;
                }
            }
            Ok(())
        }

        fn apply(&mut self, state: &MatState, changes: &[ResolvedChanges<'_>]) {
            self.batches
                .push(changes.iter().map(|c| c.series).collect());
            let Some(batch) = changes.iter().find(|c| c.series == 1) else {
                return;
            };

            for old in batch.prunes.iter().chain(batch.replaced) {
                self.total -= old.bytes.len() as u64;
                self.save |= old.number <= self.durable;
            }
            for new in batch.adds.iter().chain(batch.patches) {
                self.total += new.bytes.len() as u64;
            }
            self.through = state.head(1).next_number() - 1;
        }

        fn compact(
            &mut self,
            _state: &MatState,
            series: u32,
            before: &[ChunkReader],
            after: &[ChunkReader],
        ) {
            let count = |chunks: &[ChunkReader]| chunks.iter().map(ChunkReader::records).sum();
            self.compactions.push((series, count(before), count(after)));
        }

        fn checkpoint(&self) -> Option<(u32, Vec<u8>)> {
            self.save.then(|| {
                (
                    7,
                    [self.total.to_le_bytes(), self.through.to_le_bytes()].concat(),
                )
            })
        }

        fn synced(&mut self) {
            if self.save {
                self.durable = self.through;
                self.save = false;
            }
        }
    }

    struct AppIndexes {
        keys: KeyIndex,
        bytes: ValueBytes,
    }

    fn indexes() -> AppIndexes {
        AppIndexes {
            keys: KeyIndex {
                series: 1,
                entries: Default::default(),
            },
            bytes: ValueBytes::default(),
        }
    }

    impl Indexes for AppIndexes {
        fn all(&mut self) -> impl Iterator<Item = &mut dyn Index> {
            [&mut self.keys as &mut dyn Index, &mut self.bytes].into_iter()
        }

        fn key(&self, series: u32) -> Option<&KeyIndex> {
            (series == self.keys.series).then_some(&self.keys)
        }
    }

    #[test]
    fn only_committed_batches_change_indexes_and_required_snapshots_share_the_source_slot() {
        let file = Db::path();
        let mut db = Database::create_with_indexes(&file.0, size(), TABLE, indexes()).unwrap();
        add(&mut db, 1, 1, b"one");
        add(&mut db, 1, 2, b"two");
        db.indexes.bytes.save = true;
        db.sync().unwrap();
        add(&mut db, 1, 3, b"three");
        db.sync().unwrap();
        let mut db = Database::open_with_indexes(&file.0, size(), TABLE, indexes()).unwrap();
        assert_eq!(db.indexes.bytes.durable, 2);
        assert_eq!(db.indexes.bytes.total, 11);

        let changes = Changes {
            adds: &[(b"four", b"four")],
            prunes: &[&1u32.to_be_bytes()],
            patches: &[(&2u32.to_be_bytes(), b"updated")],
        };
        let mut write = db.begin_write();
        write
            .apply(
                1,
                Changes {
                    prunes: changes.prunes,
                    ..Default::default()
                },
            )
            .unwrap();
        write.set_facts(2, vec![0; SIZE]);
        assert!(matches!(write.commit(vec![]), Err(Error::Capacity(_))));
        assert!(db.indexes.bytes.batches.is_empty());
        let mut write = db.begin_write();
        write
            .apply(
                2,
                Changes {
                    adds: &[(b"also", b"second")],
                    ..Default::default()
                },
            )
            .unwrap();
        write.apply(1, changes).unwrap();
        let seq = write.commit(vec![]).unwrap();
        assert_eq!(db.indexes.bytes.batches, [vec![1, 2]]);
        assert_eq!(db.indexes.bytes.total, 16);
        assert!(db.indexes.bytes.save);
        assert_eq!(
            db.indexes
                .keys
                .get(&db.state, b"four")
                .unwrap()
                .unwrap()
                .bytes,
            b"four"
        );
        db.sync().unwrap();
        assert_eq!(db.state.root_seq, seq);
        assert!(!db.indexes.bytes.save);
        let mut db = Database::open_with_indexes(&file.0, size(), TABLE, indexes()).unwrap();
        assert_eq!(db.indexes.bytes.durable, 5);
        assert_eq!(db.indexes.bytes.total, 16);
        prune(&mut db, &[3]);
        db.state.file.file = Arc::new(File::open(&file.0).unwrap());
        assert!(matches!(db.sync(), Err(Error::Io(_))));
        assert!(db.indexes.bytes.save);
        let db = Database::open_with_indexes(&file.0, size(), TABLE, indexes()).unwrap();
        assert_eq!(db.indexes.bytes.total, 16);
        assert_eq!(db.state.series[&1].records, 3);
    }

    #[test]
    fn indexes_see_committed_compactions_even_of_other_series() {
        let file = Db::path();
        let mut db = Database::create_with_indexes(&file.0, size(), TABLE, indexes()).unwrap();
        add(&mut db, 2, 1, b"one");
        add(&mut db, 2, 2, b"two");
        let steps = [Step { chunks: 0..1 }];
        let mut compact = db.begin_compaction();
        compact.run(2, &steps).unwrap();
        drop(compact);
        assert!(db.indexes.bytes.compactions.is_empty());
        let mut compact = db.begin_compaction();
        compact.run(2, &steps).unwrap();
        compact.commit().unwrap();
        assert_eq!(db.indexes.bytes.compactions, [(2, 2, 2)]);

        let keys: Vec<_> = (0..750u32).map(u32::to_be_bytes).collect();
        let adds: Vec<_> = keys.iter().map(|k| (k.as_slice(), &b"x"[..])).collect();
        let mut w = db.begin_write();
        w.apply(
            1,
            Changes {
                adds: &adds,
                ..Default::default()
            },
        )
        .unwrap();
        w.commit(vec![]).unwrap();
        prune(&mut db, &(0..600).collect::<Vec<_>>());
        assert_eq!(db.indexes.bytes.compactions[1], (1, 750, 150));
    }
}
