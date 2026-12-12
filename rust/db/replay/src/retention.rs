use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::entity::{Element, ElementKey};
use crate::log::{self, Block, Log};

const MILLISECONDS_OF_A_DAY: f64 = 86_400_000.0;

#[derive(Debug)]
pub(crate) struct Pruned {
    of_type: BTreeMap<u32, PrunedOfType>,
}

#[derive(Debug)]
struct PrunedOfType {
    bits: Vec<u64>,
    elements: u64,
    pruned: u64,
}

#[derive(Debug)]
pub(crate) struct Rule<'a> {
    log: &'a Log,
    retention: Option<i64>,
    newest: HashMap<(u32, u64), Newest>,
    waiting: BinaryHeap<Reverse<Unused>>,
    written: BTreeMap<u32, u64>,
    pub(crate) pruned: Pruned,
    prunes: u64,
    most_in_a_write: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Newest {
    version: u32,
    deleted: bool,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Unused {
    time: i64,
    entity_type: u32,
    entity_id: u64,
    version: u32,
}

#[derive(Debug)]
pub(crate) struct Prune {
    pub(crate) entity_type: u32,
    pub(crate) key: ElementKey,
    pub(crate) entities: u64,
}

impl Pruned {
    pub(crate) fn none(log: &Log) -> Self {
        let of_type = log.entity_types().map(|entity_type| {
            let elements = log.elements(entity_type);
            let of_type = PrunedOfType {
                bits: vec![0; elements.div_ceil(64) as usize],
                elements,
                pruned: 0,
            };
            (entity_type, of_type)
        });
        Self {
            of_type: of_type.collect(),
        }
    }

    pub(crate) fn mark(&mut self, entity_type: u32, position: u64) {
        assert!(self.holds(entity_type, position), "an element pruned twice");
        let of_type = self.of_type.get_mut(&entity_type).expect("a type");
        of_type.bits[(position / 64) as usize] |= 1 << (position % 64);
        of_type.pruned += 1;
    }

    pub(crate) fn holds(&self, entity_type: u32, position: u64) -> bool {
        self.of_type[&entity_type].holds(position)
    }

    pub(crate) fn held_from(&self, entity_type: u32, from: u64) -> impl Iterator<Item = u64> + '_ {
        let of_type = &self.of_type[&entity_type];
        (from..of_type.elements).filter(|&position| of_type.holds(position))
    }

    pub(crate) fn count(&self, held: bool) -> u64 {
        let of_types = self.of_type.values();
        of_types.map(|of_type| of_type.count(held)).sum()
    }

    pub(crate) fn count_of(&self, entity_type: u32, held: bool) -> u64 {
        self.of_type[&entity_type].count(held)
    }

    pub(crate) fn nth(&self, held: bool, mut nth: u64) -> (u32, u64) {
        for (&entity_type, of_type) in &self.of_type {
            let count = of_type.count(held);
            if nth < count {
                return (entity_type, of_type.nth(held, nth));
            }
            nth -= count;
        }
        panic!("fewer elements than the one asked for");
    }

    pub(crate) fn digest(&self) -> String {
        let mut hash = Sha256::new();
        for (entity_type, of_type) in &self.of_type {
            hash.update(entity_type.to_le_bytes());
            hash.update(of_type.elements.to_le_bytes());
            of_type
                .bits
                .iter()
                .for_each(|word| hash.update(word.to_le_bytes()));
        }
        let hash = hash.finalize();
        hash[..8].iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

impl PrunedOfType {
    fn holds(&self, position: u64) -> bool {
        self.bits[(position / 64) as usize] & (1 << (position % 64)) == 0
    }

    fn count(&self, held: bool) -> u64 {
        match held {
            true => self.elements - self.pruned,
            false => self.pruned,
        }
    }

    fn nth(&self, held: bool, mut nth: u64) -> u64 {
        for (at, &word) in (0u64..).zip(&self.bits) {
            let in_word = (self.elements - at * 64).min(64);
            let mut asked = if held { !word } else { word };
            if in_word < 64 {
                asked &= (1 << in_word) - 1;
            }
            let count = u64::from(asked.count_ones());
            if nth >= count {
                nth -= count;
                continue;
            }
            for _ in 0..nth {
                asked &= asked - 1;
            }
            return at * 64 + u64::from(asked.trailing_zeros());
        }
        panic!("fewer elements of the type than the one asked for");
    }
}

impl<'a> Rule<'a> {
    pub(crate) fn new(log: &'a Log, retention_days: Option<f64>) -> Self {
        Self {
            log,
            retention: retention_days.map(|days| (days * MILLISECONDS_OF_A_DAY) as i64),
            newest: HashMap::new(),
            waiting: BinaryHeap::new(),
            written: BTreeMap::new(),
            pruned: Pruned::none(log),
            prunes: 0,
            most_in_a_write: 0,
        }
    }

    pub(crate) fn retains(&self) -> bool {
        self.retention.is_some()
    }

    pub(crate) fn report(&self, pruning: Duration) -> String {
        format!(
            "{} prunes of a version by the retention rule in {pruning:.2?} of the writes, the most in a write {}, {} elements pruned, {} held, held set {}",
            self.prunes,
            self.most_in_a_write,
            self.pruned.count(false),
            self.pruned.count(true),
            self.pruned.digest()
        )
    }

    pub(crate) fn due(&mut self, blocks: &[Block]) -> Vec<Prune> {
        let Some(retention) = self.retention else {
            return Vec::new();
        };
        for block in blocks {
            for (entity_type, elements) in &block.elements {
                *self.written.entry(*entity_type).or_default() += elements.len() as u64;
                for element in elements {
                    self.wrote(*entity_type, element, block.meta.time);
                }
            }
        }
        let now = blocks.last().expect("a block of a write").meta.time;
        let mut due = Vec::new();
        while let Some(Reverse(unused)) = self.waiting.peek()
            && unused.time + retention <= now
        {
            let Reverse(unused) = self.waiting.pop().expect("the version peeked");
            let (entity_type, version) = (unused.entity_type, unused.version);
            let newest = self.newest[&(entity_type, unused.entity_id)];
            let of_newest = newest.version == version;
            if of_newest && !newest.deleted {
                continue;
            }
            let key = ElementKey {
                entity_id: unused.entity_id,
                version,
            };
            let (log, written) = (self.log, self.written[&entity_type]);
            let of_key = log.positions_of_key(entity_type, &key);
            let held = of_key
                .filter(|&position| position < written && self.pruned.holds(entity_type, position));
            let held: Vec<u64> = held.collect();
            if held.is_empty() {
                continue;
            }
            for position in held {
                self.pruned.mark(entity_type, position);
            }
            due.push(Prune {
                entity_type,
                key,
                entities: u64::from(of_newest),
            });
        }
        self.prunes += due.len() as u64;
        self.most_in_a_write = self.most_in_a_write.max(due.len());
        due
    }

    fn wrote(&mut self, entity_type: u32, element: &Element, time: i64) {
        let ElementKey { entity_id, version } = element.key;
        let unused = |version| {
            Reverse(Unused {
                time,
                entity_type,
                entity_id,
                version,
            })
        };
        let deleted = log::deletes(element);
        let newest = Newest { version, deleted };
        if let Some(before) = self.newest.insert((entity_type, entity_id), newest) {
            assert!(
                before.version <= version,
                "a version of {entity_type} {entity_id} below the newest written"
            );
            if before.version < version && !before.deleted {
                self.waiting.push(unused(before.version));
            }
        }
        if deleted {
            self.waiting.push(unused(version));
        }
    }
}

#[cfg(test)]
mod tests {
    use clustersim::blocklog::Writer;
    use datamodel::block::{
        AuthorKind, Block as LogBlock, BlockSeal, EventHeader, Mutation, MutationBody,
        MutationHeader, MutationKind, StreamBlock, StreamHead, WriteEvent,
    };
    use datamodel::entities::core::{NonEmptyBytes, PositiveU64};

    use super::*;

    const DAY: i64 = 86_400_000;
    const TYPE: u32 = 2;

    type Written = (MutationKind, u64, u32);
    type PrunedInWrites = Vec<Vec<(u64, u32, u64)>>;

    fn block(block_seq: u64, time: i64, written: &[Written]) -> LogBlock {
        let mutations = written.iter().map(|&(kind, entity_id, version)| Mutation {
            header: MutationHeader {
                entity_type: TYPE,
                kind,
                entity_id,
                version,
                source_id: 0,
            },
            body: MutationBody {
                payload: (kind != MutationKind::Delete).then(|| vec![version as u8]),
            },
        });
        let event = WriteEvent {
            header: EventHeader {
                author_kind: AuthorKind::Node,
                author: 1,
                session: None,
                author_time: time,
                operation_group_id: 0,
            },
            mutations: mutations.collect(),
            signature: None,
        };
        let head = |write_seq| StreamHead {
            write_seq,
            hash: [0; 32],
            state_root: [0; 32],
        };
        LogBlock {
            block_seq: PositiveU64(block_seq),
            epoch: 1,
            core: Some(StreamBlock {
                events: vec![event],
            }),
            reported: None,
            time,
            seal: BlockSeal {
                core: head(block_seq),
                reported: head(0),
                signature: NonEmptyBytes(vec![2; 64]),
            },
        }
    }

    fn pruned_in_writes(
        name: &str,
        blocks_a_write: usize,
        blocks: &[(i64, &[Written])],
    ) -> (PrunedInWrites, Vec<bool>) {
        let name = format!("replay-retention-{name}-{}.blocks", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        let mut writer = Writer::create(&path).expect("created");
        for (block_seq, (time, written)) in (1..).zip(blocks) {
            let written = writer.write(&block(block_seq, *time, written));
            written.expect("written");
        }
        writer.finish().expect("finished");
        let log = Log::read(path.to_str().expect("a path"), 1).expect("read");
        let mut rule = Rule::new(&log, Some(1.0));
        let mut pruned = Vec::new();
        for batch in log.batches(0, blocks_a_write).expect("opened") {
            for blocks in batch.expect("read").chunks(blocks_a_write) {
                let due = rule.due(blocks);
                let due = due.iter().map(|prune| {
                    assert_eq!(prune.entity_type, TYPE);
                    (prune.key.entity_id, prune.key.version, prune.entities)
                });
                pruned.push(due.collect());
            }
        }
        std::fs::remove_file(&path).expect("removed");
        let held = (0..log.elements(TYPE)).map(|position| rule.pruned.holds(TYPE, position));
        (pruned, held.collect())
    }

    #[test]
    fn a_version_is_pruned_a_retention_after_a_later_one_and_the_newest_is_held() {
        let (create, update) = (MutationKind::Create, MutationKind::Update);
        let blocks: [(i64, &[Written]); 5] = [
            (DAY, &[(create, 1, 1)]),
            (2 * DAY, &[(update, 1, 2), (create, 2, 1)]),
            (3 * DAY - 1, &[(create, 3, 1)]),
            (3 * DAY, &[(create, 4, 1)]),
            (9 * DAY, &[(create, 5, 1)]),
        ];
        let (pruned, held) = pruned_in_writes("later", 1, &blocks);
        assert_eq!(pruned, [vec![], vec![], vec![], vec![(1, 1, 0)], vec![]]);
        assert_eq!(held, [false, true, true, true, true, true]);
    }

    #[test]
    fn the_prunes_of_a_write_of_blocks_are_those_due_at_its_last_block() {
        let (create, update) = (MutationKind::Create, MutationKind::Update);
        let blocks: [(i64, &[Written]); 4] = [
            (DAY, &[(create, 1, 1)]),
            (2 * DAY, &[(update, 1, 2)]),
            (3 * DAY, &[(update, 1, 3)]),
            (4 * DAY, &[(create, 2, 1)]),
        ];
        let (pruned, held) = pruned_in_writes("pooled", 2, &blocks);
        assert_eq!(pruned, [vec![], vec![(1, 1, 0), (1, 2, 0)]]);
        assert_eq!(held, [false, false, true, true]);
    }

    #[test]
    fn a_delete_is_pruned_a_retention_after_it_with_the_version_before_it() {
        let (create, delete) = (MutationKind::Create, MutationKind::Delete);
        let blocks: [(i64, &[Written]); 4] = [
            (DAY, &[(create, 1, 1)]),
            (5 * DAY, &[(delete, 1, 2)]),
            (6 * DAY - 1, &[(create, 2, 1)]),
            (6 * DAY, &[(create, 3, 1)]),
        ];
        let (pruned, held) = pruned_in_writes("delete", 1, &blocks);
        assert_eq!(pruned, [vec![], vec![], vec![], vec![(1, 1, 0), (1, 2, 1)]]);
        assert_eq!(held, [false, false, true, true]);
    }

    #[test]
    fn a_key_written_again_after_its_delete_is_held_while_it_is_the_newest() {
        let (create, update, delete) = (
            MutationKind::Create,
            MutationKind::Update,
            MutationKind::Delete,
        );
        let blocks: [(i64, &[Written]); 5] = [
            (DAY, &[(delete, 1, 1)]),
            (DAY + 1, &[(create, 1, 1)]),
            (3 * DAY, &[(create, 2, 1)]),
            (4 * DAY, &[(update, 1, 2)]),
            (5 * DAY, &[(create, 3, 1)]),
        ];
        let (pruned, held) = pruned_in_writes("again", 1, &blocks);
        assert_eq!(pruned, [vec![], vec![], vec![], vec![], vec![(1, 1, 0)]]);
        assert_eq!(held, [false, false, true, true, true]);
    }

    #[test]
    fn the_nth_element_held_or_pruned_is_counted_over_the_types_in_order() {
        let bits = |elements: u64| PrunedOfType {
            bits: vec![0; elements.div_ceil(64) as usize],
            elements,
            pruned: 0,
        };
        let mut pruned = Pruned {
            of_type: BTreeMap::from([(1, bits(3)), (4, bits(130))]),
        };
        for position in [0, 64, 65, 129] {
            pruned.mark(4, position);
        }
        pruned.mark(1, 1);
        assert_eq!((pruned.count(true), pruned.count(false)), (128, 5));
        assert_eq!(pruned.count_of(4, true), 126);
        assert_eq!(pruned.nth(true, 0), (1, 0));
        assert_eq!(pruned.nth(true, 1), (1, 2));
        assert_eq!(pruned.nth(true, 2), (4, 1));
        assert_eq!(pruned.nth(true, 65), (4, 66));
        assert_eq!(pruned.nth(true, 127), (4, 128));
        let of_pruned = (0..5).map(|nth| pruned.nth(false, nth));
        let of_pruned: Vec<(u32, u64)> = of_pruned.collect();
        assert_eq!(of_pruned, [(1, 1), (4, 0), (4, 64), (4, 65), (4, 129)]);
        let held: Vec<u64> = pruned.held_from(4, 63).take(3).collect();
        assert_eq!(held, [63, 66, 67]);
        assert_eq!(pruned.held_from(4, 127).collect::<Vec<u64>>(), [127, 128]);
    }
}
