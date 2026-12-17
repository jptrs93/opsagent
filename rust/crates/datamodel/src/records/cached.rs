//! Worker MatDB can retain protocol 28 frames across upgrades. Keep this
//! decoder off the wire and verify the old digest before discarding it.
use super::*;
use crate::wire::{CoreEvent, CoreMutation, CoreStreamFrame};

struct Frame {
    block_seq: u64,
    epoch: u64,
    events: Vec<Event>,
    core_head: block::StreamHead,
    reported_head_hash: [u8; 32],
    signature: Vec<u8>,
    time: i64,
}
record!(Frame, block_seq: 1, epoch: 2, events: 3, core_head: 4, reported_head_hash: 5, signature: 6, time: 7);

struct Event {
    header: block::EventHeader,
    mutations: Vec<Mutation>,
    signature: Option<Vec<u8>>,
}
record!(Event, header: 1, mutations: 2, signature: 3);

struct Mutation {
    header: block::MutationHeader,
    digest: [u8; 32],
    unredacted: Option<Vec<u8>>,
    commitments: Vec<[u8; 32]>,
}
record!(Mutation, header: 1, digest: 2, unredacted: 3, commitments: 4);

impl CoreStreamFrame {
    pub fn decode_cached(bytes: &[u8]) -> Result<Self, Malformed> {
        if let Ok(frame) = Self::decode(bytes) {
            return Ok(frame);
        }
        let old = Frame::decode(bytes)?;
        let mut events = Vec::with_capacity(old.events.len());
        for event in old.events {
            let mut mutations = Vec::with_capacity(event.mutations.len());
            for m in event.mutations {
                let change = CoreMutation {
                    header: m.header,
                    unredacted: m.unredacted,
                    commitments: m.commitments,
                };
                if change.body_commitment() != m.digest {
                    return Err(Malformed);
                }
                mutations.push(change);
            }
            events.push(CoreEvent {
                header: event.header,
                mutations,
                signature: event.signature,
            });
        }
        Ok(Self {
            block_seq: old.block_seq,
            epoch: old.epoch,
            events,
            core_head: old.core_head,
            reported_head_hash: old.reported_head_hash,
            signature: old.signature,
            time: old.time,
        })
    }
}

#[test]
fn cached_commitment_is_checked_and_never_sent_again() {
    let mut old = Frame {
        block_seq: 1,
        epoch: 1,
        time: 8,
        signature: vec![],
        reported_head_hash: [7; 32],
        core_head: block::StreamHead {
            write_seq: 1,
            hash: [1; 32],
            state_root: [2; 32],
        },
        events: vec![Event {
            header: block::EventHeader {
                author_kind: block::AuthorKind::Node,
                author: 1,
                session: None,
                author_time: 7,
                operation_id: 1,
            },
            signature: None,
            mutations: vec![Mutation {
                header: block::MutationHeader {
                    entity_type: 8,
                    entity_id: 1,
                    version: 2,
                    source_id: 0,
                    kind: block::MutationKind::Delete,
                },
                digest: crate::redacted::commitment(None, &[]),
                unredacted: None,
                commitments: vec![],
            }],
        }],
    };
    let bytes = old.encoded();
    assert!(CoreStreamFrame::decode(&bytes).is_err());
    let frame = CoreStreamFrame::decode_cached(&bytes).unwrap();
    assert_eq!(frame.encoded().len() + 34, bytes.len());
    assert_eq!(CoreStreamFrame::decode(&frame.encoded()).unwrap(), frame);
    old.events[0].mutations[0].digest[0] ^= 1;
    assert!(CoreStreamFrame::decode_cached(&old.encoded()).is_err());
}
