use std::collections::HashMap;

use datamodel::block::{
    Block, BlockSeal, EventHeader, EventHeaderSession, Mutation, MutationBody, MutationHeader,
    MutationKind, StreamHead, WriteEvent,
};
use datamodel::entities::core::{NonEmptyBytes, PositiveU64};
use datamodel::operation_id::client;

use crate::blocklog::{CORE_TAG, REPORTED_TAG, history_hash};
use crate::config;
use crate::rng::Rng;
use crate::types::{EntityType, Write};

#[derive(Debug, Clone, Copy)]
struct Held {
    version: u32,
    deleted: bool,
}

#[derive(Debug)]
struct Open {
    opened_at: i64,
    writes: Vec<WriteEvent>,
}

#[derive(Debug)]
pub(crate) struct Leader {
    config: config::Leader,
    rng: Rng,
    held: HashMap<(EntityType, u64), Held>,
    block_seq: u64,
    write_seq: u64,
    core: StreamHead,
    reported: StreamHead,
    open: Option<Open>,
    pub(crate) closed: Vec<Block>,
}

fn empty_head() -> StreamHead {
    StreamHead {
        hash: [0; 32],
        state_root: [0; 32],
    }
}

impl Leader {
    pub(crate) fn new(config: &config::Leader, seed: u64) -> Self {
        Self {
            config: config.clone(),
            rng: Rng::new(seed, "leader"),
            held: HashMap::new(),
            block_seq: 0,
            write_seq: 0,
            core: empty_head(),
            reported: empty_head(),
            open: None,
            closed: Vec::new(),
        }
    }

    pub(crate) fn version(&self, entity_type: EntityType, id: u64) -> u32 {
        let held = self.held[&(entity_type, id)];
        assert!(!held.deleted, "the entity is held");
        held.version
    }

    pub(crate) fn advance(&mut self, now: i64) {
        if let Some(open) = &self.open {
            let due = open.opened_at + i64::from(self.config.block_interval_ms);
            if now >= due {
                self.close(due);
            }
        }
    }

    pub(crate) fn submit(&mut self, now: i64, write: Write) {
        assert!(!write.changes.is_empty(), "a write changes an entity");
        self.advance(now);
        let mutations: Vec<_> = write
            .changes
            .into_iter()
            .map(|change| {
                let key = (change.entity_type, change.id);
                let version = match change.kind {
                    MutationKind::Create => {
                        assert!(
                            !self.held.contains_key(&key),
                            "entity already created: {key:?}"
                        );
                        self.held.insert(
                            key,
                            Held {
                                version: 1,
                                deleted: false,
                            },
                        );
                        1
                    }
                    MutationKind::Update | MutationKind::Delete => {
                        let held = self.held.get_mut(&key).expect("a held entity");
                        assert!(!held.deleted, "a held entity: {key:?}");
                        held.version += 1;
                        held.deleted = change.kind == MutationKind::Delete;
                        held.version
                    }
                    MutationKind::Clone => unreachable!("the simulator makes no clone"),
                };
                Mutation {
                    header: MutationHeader {
                        entity_type: change.entity_type as u32,
                        kind: change.kind,
                        entity_id: change.id,
                        version,
                        source_id: 0,
                    },
                    body: MutationBody {
                        payload: change.payload,
                    },
                }
            })
            .collect();
        let skew = self.rng.below(u64::from(self.config.clock_skew_ms) + 1) as i64;
        let mut header = EventHeader {
            author_kind: write.author_kind,
            author: write.author,
            session: write
                .session
                .filter(|s| matches!(s, EventHeaderSession::InstanceSessionId(_))),
            author_time: now - skew,
            nonce: None,
            operation_id: write.operation_id,
        };
        let open = self.open.get_or_insert_with(|| Open {
            opened_at: now,
            writes: Vec::new(),
        });
        if header.requires_nonce() {
            let sequence = self.write_seq + open.writes.len() as u64 + 1;
            header.nonce = Some(sequence.to_be_bytes());
        }
        let unsigned = matches!(
            header.operation_id,
            client::REVOKE_SESSION | client::REVOKE_AGENT_SESSION
        );
        let signature = (self.config.event_signature_bytes > 0 && !unsigned)
            .then(|| NonEmptyBytes(self.rng.bytes(self.config.event_signature_bytes as usize)));
        open.writes.push(WriteEvent {
            header,
            mutations,
            signature,
        });
        if open.writes.len() >= self.config.max_events_per_block as usize {
            self.close(now);
        }
    }

    pub(crate) fn finish(&mut self) {
        if let Some(open) = &self.open {
            let due = open.opened_at + i64::from(self.config.block_interval_ms);
            self.close(due);
        }
    }

    fn close(&mut self, time: i64) {
        let open = self.open.take().expect("an open block");
        self.block_seq += 1;
        let block_seq = self.block_seq;
        self.write_seq += open.writes.len() as u64;
        for (field, head) in [
            (CORE_TAG, &mut self.core),
            (REPORTED_TAG, &mut self.reported),
        ] {
            head.hash = history_hash(
                &head.hash,
                field,
                block_seq,
                time,
                self.write_seq,
                &open.writes,
            );
        }
        let signature = NonEmptyBytes(self.rng.bytes(self.config.seal_signature_bytes as usize));
        self.closed.push(Block {
            block_seq: PositiveU64(block_seq),
            epoch: self.config.epoch,
            writes: open.writes,
            time,
            seal: BlockSeal {
                write_seq: self.write_seq,
                core: self.core.clone(),
                reported: self.reported.clone(),
                signature: signature.0,
            },
        });
    }
}

#[cfg(test)]
mod tests {
    use datamodel::block::AuthorKind;

    use super::*;
    use crate::config::Config;

    fn leader() -> Leader {
        let mut config = Config::preset("tiny").expect("a preset").leader;
        config.max_events_per_block = 3;
        Leader::new(&config, 1)
    }

    fn write(entity_type: EntityType, id: u64, kind: MutationKind) -> Write {
        let write = Write::by(AuthorKind::Node, 1);
        if kind == MutationKind::Delete {
            write.delete(entity_type, id)
        } else {
            write.change(entity_type, kind, id, vec![8, 1])
        }
    }

    #[test]
    fn writes_close_into_a_block_at_its_interval_or_when_it_is_full() {
        let mut leader = leader();
        leader.submit(100, write(EntityType::Space, 1, MutationKind::Create));
        leader.submit(
            102,
            write(EntityType::InstanceStatus, 1, MutationKind::Create),
        );
        assert!(leader.closed.is_empty());
        leader.submit(105, write(EntityType::Space, 1, MutationKind::Update));
        assert_eq!(leader.closed.len(), 1);
        let first = leader.closed[0].clone();
        assert_eq!((first.block_seq.0, first.time), (1, 105));
        assert_eq!(first.writes.len(), 2);
        assert_eq!(first.seal.write_seq, 2);
        leader.submit(105, write(EntityType::Space, 2, MutationKind::Create));
        leader.submit(106, write(EntityType::Space, 2, MutationKind::Delete));
        assert_eq!(leader.closed.len(), 2);
        let second = &leader.closed[1];
        assert_eq!((second.block_seq.0, second.time), (2, 106));
        assert_eq!(second.seal.write_seq, 5);
        assert_eq!(second.seal.reported, first.seal.reported);
        let versions: Vec<u32> = second
            .writes
            .iter()
            .map(|event| event.mutations[0].header.version)
            .collect();
        assert_eq!(versions, [2, 1, 2]);
        leader.submit(300, write(EntityType::Space, 3, MutationKind::Create));
        leader.finish();
        assert_eq!(leader.closed[2].time, 305);
        assert_eq!(leader.version(EntityType::Space, 1), 2);
    }

    #[test]
    #[should_panic(expected = "a held entity")]
    fn an_update_of_a_deleted_entity_is_a_bug() {
        let mut leader = leader();
        leader.submit(1, write(EntityType::Space, 1, MutationKind::Create));
        leader.submit(1, write(EntityType::Space, 1, MutationKind::Delete));
        leader.submit(1, write(EntityType::Space, 1, MutationKind::Update));
    }

    #[test]
    fn a_mixed_write_advances_both_histories_once() {
        let mut leader = leader();
        let write = Write::by(AuthorKind::Node, 1)
            .change(EntityType::Space, MutationKind::Create, 1, Vec::new())
            .change(EntityType::LogChunk, MutationKind::Create, 1, Vec::new());
        leader.submit(1, write);
        leader.finish();
        let block = &leader.closed[0];
        assert_eq!(block.seal.write_seq, 1);
        assert_eq!(block.writes.len(), 1);
        assert_ne!(block.seal.core.hash, [0; 32]);
        assert_ne!(block.seal.reported.hash, [0; 32]);
        crate::check::Checker::new().block(block, 0).unwrap();
    }
}
