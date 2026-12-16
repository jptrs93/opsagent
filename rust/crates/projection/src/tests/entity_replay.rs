//! Feed the topology fixture through storage, redaction and the local
//! projection builder. Compare all leaves at each handoff and live block.
use super::*;
use datamodel::{
    block::{
        Block, BlockSeal, EventHeader, Mutation, MutationBody, MutationHeader, MutationKind,
        StreamBlock, StreamHead, WriteEvent,
    },
    protocols::{EntityFrame, EntityUpdate},
    wire::{CoreStreamFrame, ProjectionFrame, ProjectionNode},
};

#[derive(Default)]
struct Subscriber {
    scope: EntityScope,
    replay: EntityReplay,
    view: BTreeMap<Path, ProjectionNode>,
}

pub(super) struct Paired {
    file: Fixture,
    seq: u64,
    subscribers: BTreeMap<u64, Subscriber>,
}

impl Paired {
    pub(super) fn new(file: Fixture) -> Self {
        Self {
            file,
            seq: 0,
            subscribers: Default::default(),
        }
    }
    pub(super) fn publish(&mut self, f: &mut Forest, records: Vec<(u32, Entity)>) -> Result<Delta> {
        self.commit(f, records, false)
    }
    pub(super) fn commit(
        &mut self,
        f: &mut Forest,
        records: Vec<(u32, Entity)>,
        deleted: bool,
    ) -> Result<Delta> {
        self.seq += 1;
        let seq = self.seq;
        let event = WriteEvent {
            header: EventHeader {
                author_kind: AuthorKind::Node,
                author: 1,
                session: None,
                author_time: 1,
                operation_id: 0,
            },
            mutations: records
                .iter()
                .map(|(version, v)| Mutation {
                    header: MutationHeader {
                        entity_type: v.series(),
                        entity_id: v.id(),
                        version: *version,
                        source_id: 0,
                        kind: if deleted {
                            MutationKind::Delete
                        } else if *version == 1 {
                            MutationKind::Create
                        } else {
                            MutationKind::Update
                        },
                    },
                    body: MutationBody {
                        payload: (!deleted).then(|| v.encoded()),
                    },
                })
                .collect(),
            signature: None,
        };
        let head = StreamHead {
            write_seq: seq,
            hash: [0; 32],
            state_root: [0; 32],
        };
        let block = Block {
            block_seq: PositiveU64(seq),
            time: 1,
            epoch: 1,
            core: Some(StreamBlock {
                events: vec![event],
            }),
            reported: None,
            seal: BlockSeal {
                core: head.clone(),
                reported: head,
                signature: NonEmptyBytes(vec![1]),
            },
        };
        let roundtrip = Block::decode(&block.encoded()).unwrap();
        assert_eq!(block, roundtrip);
        let wire = CoreStreamFrame::from_block(&roundtrip).encoded();
        assert!(!wire.windows(5).any(|w| w == b"nginx"));
        let core = CoreStreamFrame::decode(&wire).unwrap();
        let delta = self.file.commit(f, records, deleted)?;
        let nodes = NodeForest::build(f);
        for n in 1..=3 {
            let Some(snapshot) = nodes.snapshot(n, seq) else {
                continue;
            };
            let client = self.subscribers.entry(n).or_default();
            let change = if seq == 1 {
                let full = client.scope.snapshot(f, n, seq);
                assert_eq!(full.entries.len(), 2);
                let assignments = full
                    .entries
                    .iter()
                    .filter(|v| v.entity_type == DEPLOYMENT)
                    .map(|v| v.entity_id)
                    .collect::<Vec<_>>();
                assert_eq!(assignments, [n + 2]);
                // The common frame and the full version must agree on the
                // declaration. An orphaned private index also fails locally.
                if n == 1 {
                    let mut altered = full.clone();
                    let entry = altered
                        .entries
                        .iter_mut()
                        .find(|v| v.entity_type == DEPLOYMENT)
                        .unwrap();
                    let mut config = Deployment::decode(entry.payload.as_ref().unwrap()).unwrap();
                    config
                        .redacted
                        .spec
                        .as_container_mut()
                        .container
                        .runtime
                        .env_vars
                        .insert(
                            EnvKey("ORPHAN".into()),
                            ContainerRuntimeEnvVars::SecretEnv(SecretEnv {
                                secret_index: u32::MAX,
                            }),
                        );
                    entry.payload = Some(config.encoded());
                    let mut invalid = EntityReplay::default();
                    invalid.core(&core).unwrap();
                    assert_eq!(
                        invalid.snapshot(n, &altered).unwrap_err(),
                        "full entity differs from core commitment"
                    );
                    // Even an authentic deployment with a bad index must fail.
                    let mut matches = core.clone();
                    let m = matches
                        .events
                        .iter_mut()
                        .flat_map(|e| &mut e.mutations)
                        .find(|m| {
                            m.header.entity_type == DEPLOYMENT
                                && m.header.entity_id == config.unredacted.id
                        })
                        .unwrap();
                    m.body_hash =
                        datamodel::redacted::projection_hash(DEPLOYMENT, &config.encoded())
                            .unwrap();
                    let mut invalid = EntityReplay::default();
                    invalid.core(&matches).unwrap();
                    assert_eq!(
                        invalid.snapshot(n, &altered).unwrap_err(),
                        "invalid deployment dependency declaration"
                    );
                }
                let mut incomplete = EntityReplay::default();
                incomplete.core(&core).unwrap();
                assert!(
                    incomplete
                        .snapshot(
                            n,
                            &EntityFrame {
                                block_seq: seq,
                                entries: vec![]
                            }
                        )
                        .is_err()
                );
                client.replay.core(&core).unwrap();
                client.replay.snapshot(n, &full).unwrap()
            } else {
                let entities = client.scope.update(f, n, seq);
                if n == 1 && seq == 5 {
                    assert_eq!(entities.entries.len(), 1);
                    assert_eq!(entities.entries[0].version, 2);
                    assert!(entities.entries[0].payload.is_some());
                }
                if n == 1 && seq == 6 {
                    assert_eq!(entities.entries.len(), 1);
                    assert_eq!(entities.entries[0].version, 1);
                    assert!(entities.entries[0].payload.is_none());
                }
                let pair = EntityUpdate {
                    entities,
                    core: core.clone(),
                };
                let change = client.replay.update(n, &pair).unwrap();
                assert!(client.replay.update(n, &pair).is_err());
                change
            };
            assert_eq!(change.block_seq, seq);
            assert_eq!(change.snapshot, seq == 1);
            for entry in change.entries {
                if let Some(value) = entry.node {
                    assert_ne!(
                        client.view.insert(entry.path.elements, value.clone()),
                        Some(value)
                    );
                } else {
                    assert!(client.view.remove(&entry.path.elements).is_some());
                }
            }
            let expected: ProjectionFrame = snapshot.into();
            let expected = expected
                .entries
                .into_iter()
                .map(|e| (e.path.elements, e.node.unwrap()))
                .collect::<BTreeMap<_, _>>();
            assert_eq!(client.view, expected, "node {n} at {seq}");
        }
        Ok(delta)
    }
}
