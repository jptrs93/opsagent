use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use datamodel::block::{
    AuthorKind, Block, EventHeaderSession, MutationKind, StreamBlock, StreamHead,
};

use crate::blocklog::{CORE_FIELD, REPORTED_FIELD, stream_hash};
use crate::types::{EntityType, Stream};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TypeCount {
    pub creates: u64,
    pub updates: u64,
    pub deletes: u64,
    pub payload_bytes: u64,
    pub max_payload: u64,
    pub most_versions: u32,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct StreamCount {
    pub blocks: u64,
    pub events: u64,
    pub mutations: u64,
    pub max_mutations: u64,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Summary {
    pub blocks: u64,
    pub first_time: i64,
    pub last_time: i64,
    pub encoded_bytes: u64,
    pub core: StreamCount,
    pub reported: StreamCount,
    pub types: BTreeMap<u32, TypeCount>,
    pub authors: BTreeMap<(u32, u32), u64>,
    pub events_per_block: BTreeMap<u64, u64>,
}

#[derive(Debug)]
pub struct Checker {
    epoch: Option<u64>,
    core: StreamHead,
    reported: StreamHead,
    held: HashMap<(u32, u64), (u32, bool)>,
    pub summary: Summary,
}

impl Default for Checker {
    fn default() -> Self {
        Self::new()
    }
}

fn empty_head() -> StreamHead {
    StreamHead {
        write_seq: 0,
        hash: [0; 32],
        state_root: [0; 32],
    }
}

fn bucket(events: u64) -> u64 {
    match events {
        0..=1 => events,
        2..=4 => 2,
        5..=19 => 5,
        20..=99 => 20,
        _ => 100,
    }
}

impl Checker {
    pub fn new() -> Self {
        Self {
            epoch: None,
            core: empty_head(),
            reported: empty_head(),
            held: HashMap::new(),
            summary: Summary::default(),
        }
    }

    pub fn block(&mut self, block: &Block, encoded_bytes: u64) -> Result<(), String> {
        let seq = block.block_seq.0;
        let fail = |reason: String| Err(format!("block {seq}: {reason}"));
        if seq != self.summary.blocks + 1 {
            return fail(format!("follows block {}", self.summary.blocks));
        }
        if self.summary.blocks > 0 && block.time < self.summary.last_time {
            return fail("is older than the block before it".into());
        }
        if *self.epoch.get_or_insert(block.epoch) != block.epoch {
            return fail("changes the epoch".into());
        }
        if block.core.is_none() && block.reported.is_none() {
            return fail("writes no stream".into());
        }
        for (stream, field, written) in [
            (Stream::Core, CORE_FIELD, &block.core),
            (Stream::Reported, REPORTED_FIELD, &block.reported),
        ] {
            let mut head = match stream {
                Stream::Core => self.core.clone(),
                Stream::Reported => self.reported.clone(),
            };
            if let Some(written) = written {
                if let Err(reason) = self.stream(stream, block, written) {
                    return fail(reason);
                }
                head.write_seq += written.events.len() as u64;
                head.hash = stream_hash(&head.hash, field, seq, block.time, &written.events);
            }
            let sealed = match stream {
                Stream::Core => &block.seal.core,
                Stream::Reported => &block.seal.reported,
            };
            if *sealed != head {
                return fail(format!(
                    "seals a head of the {stream:?} stream that its events do not give"
                ));
            }
            match stream {
                Stream::Core => self.core = head,
                Stream::Reported => self.reported = head,
            }
        }
        let summary = &mut self.summary;
        if summary.blocks == 0 {
            summary.first_time = block.time;
        }
        summary.blocks += 1;
        summary.last_time = block.time;
        summary.encoded_bytes += encoded_bytes;
        let events = [&block.core, &block.reported]
            .into_iter()
            .flatten()
            .map(|stream| stream.events.len() as u64)
            .sum();
        *summary.events_per_block.entry(bucket(events)).or_default() += 1;
        Ok(())
    }

    fn stream(
        &mut self,
        stream: Stream,
        block: &Block,
        written: &StreamBlock,
    ) -> Result<(), String> {
        if written.events.is_empty() {
            return Err(format!("writes the {stream:?} stream with no event"));
        }
        let summary = &mut self.summary;
        let count = match stream {
            Stream::Core => &mut summary.core,
            Stream::Reported => &mut summary.reported,
        };
        count.blocks += 1;
        count.events += written.events.len() as u64;
        for event in &written.events {
            let header = &event.header;
            if event.mutations.is_empty() {
                return Err("holds a write with no mutation".into());
            }
            if header.author_time > block.time {
                return Err("holds a write authored after the block".into());
            }
            let session_fits = matches!(
                (&header.session, header.author_kind),
                (None, _)
                    | (
                        Some(
                            EventHeaderSession::UserSessionId(_)
                                | EventHeaderSession::AgentSessionId(_)
                        ),
                        AuthorKind::User,
                    )
                    | (
                        Some(EventHeaderSession::InstanceSessionId(_)),
                        AuthorKind::ServiceAccount
                    )
            );
            if !session_fits {
                return Err(format!(
                    "holds a write by {:?} in a session of another kind",
                    header.author_kind
                ));
            }
            count.mutations += event.mutations.len() as u64;
            count.max_mutations = count.max_mutations.max(event.mutations.len() as u64);
            *summary
                .authors
                .entry((header.author_kind as u32, header.operation_id))
                .or_default() += 1;
            for mutation in &event.mutations {
                let header = &mutation.header;
                let Some(entity_type) = EntityType::of(header.entity_type) else {
                    return Err(format!("writes the unknown type {}", header.entity_type));
                };
                if entity_type.stream() != stream {
                    return Err(format!(
                        "writes {} in the {stream:?} stream",
                        entity_type.name()
                    ));
                }
                let key = (header.entity_type, header.entity_id);
                let expected = match (header.kind, self.held.get(&key)) {
                    (MutationKind::Create, None) => 1,
                    (MutationKind::Update | MutationKind::Delete, Some((version, false))) => {
                        version + 1
                    }
                    (kind, held) => {
                        return Err(format!(
                            "makes a {kind:?} of {} {} that is {}",
                            entity_type.name(),
                            header.entity_id,
                            match held {
                                None => "not held",
                                Some((_, true)) => "deleted",
                                Some((_, false)) => "held",
                            }
                        ));
                    }
                };
                if header.version != expected {
                    return Err(format!(
                        "gives {} {} the version {} for {expected}",
                        entity_type.name(),
                        header.entity_id,
                        header.version
                    ));
                }
                let deleted = header.kind == MutationKind::Delete;
                if mutation.body.payload.is_some() == deleted {
                    return Err("holds a delete with a payload or a change without one".into());
                }
                self.held.insert(key, (expected, deleted));
                let types = summary.types.entry(header.entity_type).or_default();
                match header.kind {
                    MutationKind::Create => types.creates += 1,
                    MutationKind::Update => types.updates += 1,
                    MutationKind::Delete => types.deletes += 1,
                    MutationKind::Clone => unreachable!("refused above"),
                }
                let bytes = mutation.body.payload.as_ref().map_or(0, Vec::len) as u64;
                types.payload_bytes += bytes;
                types.max_payload = types.max_payload.max(bytes);
                types.most_versions = types.most_versions.max(expected);
            }
        }
        Ok(())
    }
}

impl Summary {
    pub fn text(&self) -> String {
        let mut out = String::new();
        let days = (self.last_time - self.first_time) as f64 / 86_400_000.0;
        let _ = writeln!(out, "blocks: {}", self.blocks);
        let _ = writeln!(out, "days: {days:.1}");
        let _ = writeln!(out, "encoded: {:.1} MB", self.encoded_bytes as f64 / 1e6);
        for (name, count) in [("core", &self.core), ("reported", &self.reported)] {
            let _ = writeln!(
                out,
                "{name}: {} blocks, {} events, {} mutations, {:.2} a write, at most {}",
                count.blocks,
                count.events,
                count.mutations,
                count.mutations as f64 / count.events.max(1) as f64,
                count.max_mutations
            );
        }
        let _ = writeln!(out, "events a block:");
        for (bucket, blocks) in &self.events_per_block {
            let label = match bucket {
                0 | 1 => bucket.to_string(),
                2 => "2-4".into(),
                5 => "5-19".into(),
                20 => "20-99".into(),
                _ => "100+".into(),
            };
            let _ = writeln!(out, "  {label}: {blocks}");
        }
        let _ = writeln!(out, "authors (kind, operation_id): writes");
        for ((kind, operation_id), writes) in &self.authors {
            let _ = writeln!(out, "  {kind}, {operation_id}: {writes}");
        }
        let _ = writeln!(out, "types: c/u/d, avg/max bytes, most versions");
        for (number, count) in &self.types {
            let name = EntityType::of(*number).map_or("?", EntityType::name);
            let changes = count.creates + count.updates;
            let _ = writeln!(
                out,
                "  {name}: {}/{}/{}, {}/{}, {}",
                count.creates,
                count.updates,
                count.deletes,
                count.payload_bytes / changes.max(1),
                count.max_payload,
                count.most_versions
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use datamodel::block::{
        BlockSeal, EventHeader, Mutation, MutationBody, MutationHeader, WriteEvent,
    };
    use datamodel::entities::core::{NonEmptyBytes, PositiveU64};

    use super::*;

    fn event(kind: MutationKind, version: u32) -> WriteEvent {
        WriteEvent {
            header: EventHeader {
                author_kind: AuthorKind::User,
                author: 2,
                session: Some(EventHeaderSession::UserSessionId(1)),
                author_time: 10,
                operation_id: datamodel::operation_id::client::ENTITY_WRITES,
            },
            mutations: vec![Mutation {
                header: MutationHeader {
                    entity_type: 1,
                    kind,
                    entity_id: 4,
                    version,
                    source_id: 0,
                },
                body: MutationBody {
                    payload: (kind != MutationKind::Delete).then(|| vec![1]),
                },
            }],
            signature: None,
        }
    }

    fn block(seq: u64, before: &StreamHead, events: Vec<WriteEvent>) -> Block {
        let hash = stream_hash(&before.hash, CORE_FIELD, seq, 20, &events);
        Block {
            block_seq: PositiveU64(seq),
            epoch: 1,
            core: Some(StreamBlock {
                events: events.clone(),
            }),
            reported: None,
            time: 20,
            seal: BlockSeal {
                core: StreamHead {
                    write_seq: before.write_seq + events.len() as u64,
                    hash,
                    state_root: [0; 32],
                },
                reported: empty_head(),
                signature: NonEmptyBytes(vec![1]),
            },
        }
    }

    #[test]
    fn a_log_that_keeps_its_rules_passes_and_one_that_breaks_them_is_refused() {
        let mut checker = Checker::new();
        let first = block(1, &empty_head(), vec![event(MutationKind::Create, 1)]);
        assert_eq!(checker.block(&first, 10), Ok(()));
        let second = block(
            2,
            &first.seal.core,
            vec![
                event(MutationKind::Update, 2),
                event(MutationKind::Delete, 3),
            ],
        );
        assert_eq!(checker.block(&second, 10), Ok(()));
        assert_eq!(checker.summary.core.events, 3);
        assert_eq!(checker.summary.types[&1].deletes, 1);

        let mut checker = Checker::new();
        assert_eq!(checker.block(&first, 10), Ok(()));
        let skipped = block(2, &first.seal.core, vec![event(MutationKind::Update, 3)]);
        assert!(
            checker
                .block(&skipped, 10)
                .expect_err("refused")
                .contains("version 3")
        );

        let mut checker = Checker::new();
        let mut forged = first.clone();
        forged.seal.core.hash[0] ^= 1;
        assert!(
            checker
                .block(&forged, 10)
                .expect_err("refused")
                .contains("head")
        );

        let mut checker = Checker::new();
        let mut session = first.clone();
        session.core.as_mut().expect("core").events[0]
            .header
            .author_kind = AuthorKind::Node;
        session.seal = block(1, &empty_head(), session.core.clone().expect("core").events).seal;
        assert!(
            checker
                .block(&session, 10)
                .expect_err("refused")
                .contains("session")
        );
    }
}
