//! Feed the topology fixture through storage, redaction and the local
//! projection builder. Compare all leaves at each handoff and live block.
use super::*;
use datamodel::{
    block::{
        Block, BlockSeal, EventHeader, Mutation, MutationBody, MutationHeader, MutationKind,
        StreamHead, WriteEvent,
    },
    protocols::{EntityFrame, EntityUpdate},
    wire::{CoreStreamFrame, ProjectionFrame, ProjectionNode},
};
use sha2::Digest;

struct Subscriber {
    scope: EntityScope,
    update: Option<EntityFrame>,
    replay: EntityReplay,
    view: BTreeMap<Path, ProjectionNode>,
}

impl Subscriber {
    fn new(node: u64) -> Self {
        Self {
            scope: EntityScope::default(),
            update: None,
            replay: EntityReplay::new(node),
            view: BTreeMap::new(),
        }
    }
}

pub(super) struct Paired {
    file: Fixture,
    seq: u64,
    subscribers: BTreeMap<u64, Subscriber>,
    distributor: EntityReplay,
    scope: EntityScope,
    cursors: BTreeMap<u64, ProjectionCursor>,
}

impl Paired {
    pub(super) fn new(file: Fixture) -> Self {
        Self {
            file,
            seq: 0,
            subscribers: Default::default(),
            distributor: EntityReplay::distributor(engine::hosting::principal_route(10)),
            scope: {
                let mut scope = EntityScope::default();
                scope.distributor = true;
                scope
            },
            cursors: Default::default(),
        }
    }
    pub(super) fn assert_deployment_delta(
        &self,
        node: u64,
        deployment: u64,
        version: u32,
        present: bool,
    ) {
        let frame = self.subscribers[&node].update.as_ref().unwrap();
        assert_eq!(frame.block_seq, self.seq);
        let [item] = frame.entries.as_slice() else {
            panic!("expected one changed version")
        };
        assert_eq!(
            (
                item.entity_type,
                item.entity_id,
                item.version,
                item.payload.is_some()
            ),
            (DEPLOYMENT, deployment, version, present)
        );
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
        let records = with_source(f, records);
        let event = WriteEvent {
            header: EventHeader {
                author_kind: AuthorKind::Node,
                author: 1,
                session: None,
                author_time: 1,
                nonce: None,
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
            hash: [0; 32],
            state_root: [0; 32],
        };
        let block = Block {
            block_seq: PositiveU64(seq),
            time: 1,
            epoch: 1,
            writes: vec![event],
            seal: BlockSeal {
                write_seq: seq,
                core: head.clone(),
                reported: head,
                signature: vec![1],
            },
        };
        let roundtrip = Block::decode(&block.encoded()).unwrap();
        assert_eq!(block, roundtrip);
        let wire = CoreStreamFrame::from_block(&roundtrip).encoded();
        // The source origin is public. The workload input remains redacted.
        assert!(!wire.windows(8).any(|w| w == b"private!"));
        let core = CoreStreamFrame::decode(&wire).unwrap();
        let delta = self.file.commit(f, records, deleted)?;
        let nodes = NodeForest::build(f);
        for m in roundtrip.writes.iter().flat_map(|w| &w.mutations) {
            if m.header.entity_type == NODE
                && let Some(body) = &m.body.payload
            {
                self.scope
                    .record(m.header.entity_id, m.header.version, body.clone());
            }
        }
        let route = engine::hosting::principal_route(10);
        if seq == 1 {
            let full = self.scope.snapshot(f, route, seq);
            self.distributor.core(&core).unwrap();
            self.distributor.snapshot(&full).unwrap();
        } else {
            let entities = self.scope.update(f, route, seq);
            self.distributor
                .update(&EntityUpdate {
                    entities,
                    core: core.clone(),
                })
                .unwrap();
        }
        for n in 1..=3 {
            let Some(snapshot) = nodes.snapshot(n, seq) else {
                continue;
            };
            let client = self
                .subscribers
                .entry(n)
                .or_insert_with(|| Subscriber::new(n));
            for m in roundtrip.writes.iter().flat_map(|w| &w.mutations) {
                if (m.header.entity_type, m.header.entity_id) == (NODE, n)
                    && let Some(body) = &m.body.payload
                {
                    client.scope.record(n, m.header.version, body.clone());
                }
            }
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
                    let mut invalid = EntityReplay::new(n);
                    invalid.core(&core).unwrap();
                    assert_eq!(
                        invalid.snapshot(&altered).unwrap_err(),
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
                    m.commitments[0] = sha2::Sha256::digest(config.redacted.encoded()).into();
                    let mut invalid = EntityReplay::new(n);
                    invalid.core(&matches).unwrap();
                    assert_eq!(
                        invalid.snapshot(&altered).unwrap_err(),
                        "invalid deployment dependency declaration"
                    );
                }
                let mut incomplete = EntityReplay::new(n);
                incomplete.core(&core).unwrap();
                assert!(
                    incomplete
                        .snapshot(&EntityFrame {
                            block_seq: seq,
                            entries: vec![]
                        })
                        .is_err()
                );
                client.replay.core(&core).unwrap();
                client.replay.snapshot(&full).unwrap()
            } else {
                let entities = client.scope.update(f, n, seq);
                let pair = EntityUpdate {
                    entities,
                    core: core.clone(),
                };
                let change = client.replay.update(&pair).unwrap();
                assert!(client.replay.update(&pair).is_err());
                client.update = Some(pair.entities);
                change
            };
            let delegated = self
                .distributor
                .projection(n, self.cursors.entry(n).or_default(), seq == 1)
                .unwrap();
            assert_eq!(delegated, change, "delegated view of node {n} at {seq}");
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

fn node_frame(seq: u64, operation_id: u32, version: u32, node: &Node) -> CoreStreamFrame {
    let head = StreamHead {
        hash: [0; 32],
        state_root: [0; 32],
    };
    CoreStreamFrame::from_block(&Block {
        block_seq: PositiveU64(seq),
        time: 1,
        epoch: 1,
        writes: vec![WriteEvent {
            header: EventHeader {
                author_kind: AuthorKind::Node,
                author: 1,
                session: None,
                author_time: 1,
                nonce: None,
                operation_id,
            },
            mutations: vec![Mutation {
                header: MutationHeader {
                    entity_type: NODE,
                    entity_id: 1,
                    version,
                    source_id: 0,
                    kind: if version == 1 {
                        MutationKind::Create
                    } else {
                        MutationKind::Update
                    },
                },
                body: MutationBody {
                    payload: Some(node.encoded()),
                },
            }],
            signature: None,
        }],
        seal: BlockSeal {
            write_seq: seq,
            core: head.clone(),
            reported: head,
            signature: vec![1],
        },
    })
}

#[test]
fn replay_validates_the_entire_profile_when_reading_only_its_id() {
    let mut frame = node_frame(
        1,
        datamodel::operation_id::client::ENTITY_WRITES,
        1,
        &node(),
    );
    let mutation = &mut frame.events[0].mutations[0];
    mutation.header.entity_type = NODE_PROFILE;
    // The unredacted profile has only id@1. A valid id cannot hide an extra field.
    mutation.unredacted = Some(vec![8, 1, 16, 1]);
    assert_eq!(
        EntityReplay::new(1).core(&frame),
        Err("invalid replay payload")
    );
}

#[test]
fn a_member_takes_a_changed_profile_only_from_a_write_of_entities() {
    use datamodel::operation_id::{client::ENTITY_WRITES, system::PREPARE_CUSTODY};
    let profile = |sudo: bool| {
        NodeProfileChoice::InlineNodeProfile(InlineNodeProfile {
            ssh: None,
            sudo: sudo.then(|| Sudo {
                passwordless_users: vec![],
            }),
        })
    };
    let mut first = super::node();
    first.set_profile(Some(profile(false)));
    let mut second = first.clone();
    second.set_profile(Some(profile(true)));
    let entry = |version, node: &Node| datamodel::protocols::EntityEntry {
        entity_type: NODE,
        entity_id: 1,
        version,
        payload: Some(node.encoded()),
    };
    let snapshot = |operation_id, entries| {
        let mut replay = EntityReplay::new(1);
        replay
            .core(&node_frame(1, ENTITY_WRITES, 1, &first))
            .unwrap();
        replay
            .core(&node_frame(2, operation_id, 2, &second))
            .unwrap();
        replay.snapshot(&EntityFrame {
            block_seq: 2,
            entries,
        })
    };
    let both = || vec![entry(1, &first), entry(2, &second)];
    assert_eq!(
        snapshot(PREPARE_CUSTODY, both()).unwrap_err(),
        "member profile changed outside a user write"
    );
    assert_eq!(
        snapshot(PREPARE_CUSTODY, vec![entry(2, &second)]).unwrap_err(),
        "member version differs from core commitment"
    );
    assert_eq!(
        snapshot(PREPARE_CUSTODY, vec![entry(1, &first)]).unwrap_err(),
        "missing version of member"
    );
    snapshot(ENTITY_WRITES, both()).unwrap();
}
