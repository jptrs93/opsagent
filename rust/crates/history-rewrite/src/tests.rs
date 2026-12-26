use crate::{
    field::{self, Miss},
    legacy::{self, CORE_FIELD, REPORTED_FIELD},
    plan::CHUNK,
    steps::{Leaf, Step},
    write::{page, state},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use blocklog::Log;
use datamodel::{
    Record,
    block::{AuthorKind, Block, EventHeader, WriteEvent},
    block_codec, codec,
    entities::{core::*, reported::*},
    operation_id::{
        client::ENTITY_WRITES,
        cluster::{ACME_ATTEMPT_REPORT, INSTANCE_STATUSES, NODE_REPORT, NODE_STATUS},
        system::APPLY_CONTROL,
    },
    operations::{Entity, EntityType, Mutation as Change},
};
use engine::Engine;
use std::path::Path;

// Most field conversion fixtures contain no CA or key slots. Exercise the
// conversion pass separately from signing the final control statement.
fn convert(
    source: &Path,
    out: &Path,
    origin: Option<&str>,
) -> crate::Result<Option<Vec<crate::Rewrite>>> {
    crate::write::rewrite(source, out, crate::steps::STEPS, origin, None)
}

const STEP: &str = "node-wg-public-key-bytes";

/// The epoch and the events of the core stream of each block.
type Blocks = Vec<(u64, Vec<WriteEvent>)>;

type Streams = Vec<(u64, Vec<WriteEvent>, Vec<WriteEvent>)>;

fn core_alone(blocks: &Blocks) -> Streams {
    let core = |(epoch, events): &(u64, Vec<WriteEvent>)| (*epoch, events.clone(), vec![]);
    blocks.iter().map(core).collect()
}

fn node(id: u64, status: NodeLifecycleStatus, key: [u8; 32]) -> Entity {
    Node::from(LogicalNode {
        id,
        status,
        operator: NodeOperator {
            name: Label(format!("node-{id}")),
            enrolled_time: Some(1),
        },
        reported: NodeReported {
            identifier: format!("machine-{id}"),
            underlay_address: NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
                octets: [10, 0, 0, id as u8],
            }),
            wg_public_key: key,
            host_addresses: vec![],
            architecture: None,
            capacity: None,
            release: None,
            key_material: None,
        },
        invite: None,
        release: None,
        profile: None,
        signing_public_key: NonEmptyBytes(vec![id as u8; 32]),
        capabilities: NodeCapabilities {
            containers: Some(ContainerCapability { proxy: None }),
        },
    })
    .into()
}

fn root() -> ring::signature::Ed25519KeyPair {
    auth::vault::founder(&auth::credentials::Credential(b"test-founder".to_vec()))
}

fn control(sequence: u64, write_trust: WriteTrust) -> Entity {
    use ring::signature::KeyPair;
    let parent = if sequence == 1 {
        ControlStatementParent::ControlGenesis(ControlGenesis {
            nonce: [4; 32],
            root_commitment: [5; 32],
        })
    } else {
        ControlStatementParent::ControlSuccessor(ControlSuccessor {
            leader_replacement: None,
            rotation: None,
            previous_hash: [0; 32],
            resume_from: BlockReference {
                epoch: PositiveU64(sequence - 1),
                block_seq: PositiveU64(1),
                write_seq: 0,
                core_head_hash: [0; 32],
                reported_head_hash: [0; 32],
            },
        })
    };
    ControlRecord {
        id: sequence,
        statement: ControlStatement {
            sequence: PositiveU64(sequence),
            parent,
            leader: ControlMember {
                node_id: 1,
                signing_public_key: NonEmptyBytes(vec![1; 32]),
            },
            standbys: vec![],
            policy: ControlPolicy {
                cluster_ca_fingerprint: None,
                root_signing_public_key: NonEmptyBytes(root().public_key().as_ref().to_vec()),
                authorities: vec![],
                promotion_quorum: None,
                write_trust,
            },
        },
        signatures: vec![],
    }
    .into()
}

fn event(
    author_kind: AuthorKind,
    author: u64,
    operation_id: u32,
    changes: Vec<Change>,
) -> WriteEvent {
    WriteEvent {
        header: EventHeader {
            author_kind,
            author,
            session: None,
            author_time: 5,
            nonce: None,
            operation_id,
        },
        mutations: changes.into_iter().map(Into::into).collect(),
        signature: None,
    }
}

fn report(id: u64, version: u32, key: [u8; 32]) -> WriteEvent {
    let entity = node(id, NodeLifecycleStatus::MemberActive, key);
    let change = Change::Update { entity, version };
    event(AuthorKind::Node, id, NODE_REPORT, vec![change])
}

/// In a single trusted epoch, node 2 reports a new key twice, and node 3 asks
/// for enrolment with no key and is deleted.
fn history() -> Blocks {
    use NodeLifecycleStatus::*;
    let found = vec![
        Change::Create(control(1, WriteTrust::TrustedPrimary)),
        Change::Create(node(1, MemberActive, [1; 32])),
    ];
    let enrol = vec![
        Change::Create(node(2, MemberActive, [2; 32])),
        Change::Create(node(3, EnrollmentRequested, [0; 32])),
    ];
    let delete = Change::Delete {
        entity_type: EntityType::Node,
        id: 3,
        version: 2,
    };
    vec![
        (1, vec![event(AuthorKind::RootKey, 0, APPLY_CONTROL, found)]),
        (1, vec![event(AuthorKind::Node, 1, NODE_REPORT, enrol)]),
        (1, vec![report(2, 2, [22; 32])]),
        (
            1,
            vec![
                report(2, 3, [23; 32]),
                event(AuthorKind::Node, 1, NODE_REPORT, vec![delete]),
            ],
        ),
    ]
}

/// Binds each successor control record of a block to the block and the
/// record before it, as the writer of a history does.
fn bind(
    events: &mut [WriteEvent],
    before: Option<&BlockReference>,
    statement: &mut Option<[u8; 32]>,
) {
    for mutation in events.iter_mut().flat_map(|event| &mut event.mutations) {
        if mutation.header.entity_type != EntityType::ControlRecord as u32 {
            continue;
        }
        let payload = mutation.body.payload.as_mut().unwrap();
        let mut record = ControlRecord::decode(payload).unwrap();
        if let ControlStatementParent::ControlSuccessor(parent) = &mut record.statement.parent {
            parent.previous_hash = statement.unwrap();
            parent.resume_from = before.unwrap().clone();
        }
        *statement = Some(record.statement.digest());
        record.signatures.push(ControlSignature {
            signer: ControlSignatureSigner::ControlRootSigner(ControlRootSigner {}),
            signature: NonEmptyBytes(root().sign(&record.statement.digest()).as_ref().to_vec()),
        });
        *payload = record.encoded();
    }
}

/// The blocks and the state the current engine writes for a history.
fn current(blocks: &Blocks, directory: &Path) -> (Vec<Block>, Engine) {
    current_streams(&core_alone(blocks), directory)
}

fn current_streams(blocks: &Streams, directory: &Path) -> (Vec<Block>, Engine) {
    let mut engine = Engine::create(directory.join("expected.mat"), page()).unwrap();
    let mut statement = None;
    let mut written = vec![];
    let mut requests = crate::Requests::default();
    for (at, (epoch, events, reported)) in blocks.iter().enumerate() {
        let mut events = events.clone();
        let before = engine.block_reference();
        bind(&mut events, before.as_ref(), &mut statement);
        let time = (at as i64 + 1) * 1000;
        events.extend_from_slice(reported);
        requests.translate(time, &mut events).unwrap();
        written.push(engine.restate(*epoch, time, &events).unwrap());
    }
    (written, engine)
}

/// Writes a history as a release before the step wrote it: the key as the
/// text `text` gives for it in a block and a signed founding record.
/// The prior state hashes are stand-ins. Returns the tenant.
fn write_old(directory: &Path, blocks: &Blocks, text: &dyn Fn(u64, &[u8]) -> Vec<u8>) -> [u8; 32] {
    write_old_streams(
        directory,
        &core_alone(blocks),
        &|seq, entity_type, payload| {
            if entity_type == EntityType::Node as u32
                && let Ok(old) =
                    field::replace(payload, &[3, 4, 3], &|key| Ok(Some(text(seq, key))))
            {
                *payload = old;
            }
        },
    )
}

fn write_old_streams(
    directory: &Path,
    blocks: &Streams,
    old: &dyn Fn(u64, u32, &mut Vec<u8>),
) -> [u8; 32] {
    let mut statement = None;
    let mut tenant = None;
    let mut before: Option<BlockReference> = None;
    let mut records = vec![];
    let mut core_head = legacy::Head::default();
    let mut reported_head = legacy::Head::default();
    for (at, (epoch, events, reported)) in blocks.iter().enumerate() {
        let seq = at as u64 + 1;
        let (mut events, mut reported) = (events.clone(), reported.clone());
        bind(&mut events, before.as_ref(), &mut statement);
        let tenant = *tenant.get_or_insert(statement.unwrap());
        for event in events.iter_mut().chain(&mut reported) {
            for mutation in &mut event.mutations {
                if let Some(payload) = &mut mutation.body.payload {
                    old(seq, mutation.header.entity_type, payload);
                }
            }
        }
        let time = seq as i64 * 1000;
        core_head.advance(CORE_FIELD, seq, time, &events).unwrap();
        reported_head
            .advance(REPORTED_FIELD, seq, time, &reported)
            .unwrap();
        let head = |h: &legacy::Head, stream: u8| legacy::StreamHead {
            write_seq: h.writes,
            hash: h.hash,
            state_root: [stream; 32],
        };
        let block = legacy::Block {
            block_seq: PositiveU64(seq),
            epoch: *epoch,
            core: events,
            reported,
            time,
            seal: legacy::BlockSeal {
                core: head(&core_head, 0x40),
                reported: head(&reported_head, 0x80),
                signature: vec![],
            },
        };
        before = Some(block.reference());
        records.push(
            blocklog::Record::encode(tenant, seq, crate::plan::PREVIOUS, |out| {
                encode_old(&block, out)
            })
            .unwrap(),
        );
    }
    Log::open(directory, CHUNK)
        .unwrap()
        .append(&records)
        .unwrap();
    tenant.unwrap()
}

/// Write each format 4 split entity directly into the mutation. The live
/// encoder treats undecodable payloads as opaque block simulator data.
fn encode_old(block: &legacy::Block, out: &mut Vec<u8>) {
    codec::put_varint_field(out, 1, block.block_seq.0);
    codec::put_varint_field(out, 2, block.epoch);
    for (field, stream) in [(CORE_FIELD, &block.core), (REPORTED_FIELD, &block.reported)] {
        if stream.is_empty() {
            continue;
        }
        let mut events = vec![];
        for event in stream {
            let mut value = vec![];
            codec::put_len_field(&mut value, 1, &block_codec::encoded_header(&event.header));
            let mut mutations = vec![];
            for mutation in &event.mutations {
                let mut raw = vec![];
                codec::put_len_field(
                    &mut raw,
                    1,
                    &block_codec::encoded_mutation_header(&mutation.header),
                );
                if let Some(payload) = &mutation.body.payload {
                    if datamodel::partitions::is_split(mutation.header.entity_type)
                        || mutation.header.entity_type == EntityType::UserRecovery as u32
                    {
                        codec::put_len_field(&mut raw, 2, payload);
                    } else {
                        codec::put_len_field(
                            &mut raw,
                            2,
                            &block_codec::encoded_mutation_body(&mutation.body),
                        );
                    }
                }
                codec::put_len_prefixed(&mut mutations, &raw);
            }
            codec::put_len_field(&mut value, 2, &mutations);
            if let Some(signature) = &event.signature {
                codec::put_len_field(&mut value, 3, &signature.0);
            }
            codec::put_len_prefixed(&mut events, &value);
        }
        let mut raw = vec![];
        codec::put_len_field(&mut raw, 1, &events);
        codec::put_len_field(out, field, &raw);
    }
    codec::put_varint_field(out, 5, codec::zigzag(block.time));
    let mut seal = vec![];
    for (field, head) in [(1, &block.seal.core), (2, &block.seal.reported)] {
        let encoded = head.encoded();
        if !encoded.is_empty() {
            codec::put_len_field(&mut seal, field, &encoded);
        }
    }
    if !block.seal.signature.is_empty() {
        codec::put_len_field(&mut seal, 3, &block.seal.signature);
    }
    codec::put_len_field(out, 6, &seal);
}

fn base64(_: u64, key: &[u8]) -> Vec<u8> {
    STANDARD.encode(key).into_bytes()
}

fn old_blocks_of(directory: &Path, tenant: [u8; 32]) -> Vec<legacy::Block> {
    let log = Log::open(directory, CHUNK).unwrap();
    let reader = log.reader();
    (1..=reader.head(&tenant))
        .map(|seq| legacy::read(&reader, tenant, seq).unwrap())
        .collect()
}

fn blocks_of(directory: &Path, tenant: [u8; 32]) -> Vec<Block> {
    let log = Log::open(directory, CHUNK).unwrap();
    let reader = log.reader();
    (1..=reader.head(&tenant))
        .map(|seq| crate::plan::current(&reader, tenant, seq).unwrap())
        .collect()
}

fn key_of(engine: &Engine, id: u64) -> [u8; 32] {
    let node = engine.latest::<Node>(id).unwrap().unwrap().value.unwrap();
    node.unredacted.reported.wg_public_key
}

#[test]
fn old_partitions_are_checked_before_their_fields_are_changed() {
    let dir = tempfile::tempdir().unwrap();
    let tenant = write_old(dir.path(), &history(), &base64);
    let old = old_blocks_of(dir.path(), tenant);
    let mut raw = vec![];
    encode_old(&old[0], &mut raw);
    assert!(block_codec::decode_block(&raw).is_err());
    let mut heads = legacy::Heads::default();
    heads.check(&old[0]).unwrap();
    let mut v5_author = old[1].clone();
    v5_author.core[0].header.author_kind = AuthorKind::Agent;
    raw.clear();
    encode_old(&v5_author, &mut raw);
    assert!(legacy::decode(&raw).is_err());
    let mut altered = old[1].clone();
    altered.core[0].header.author_time += 1;
    assert!(
        heads
            .check(&altered)
            .unwrap_err()
            .to_string()
            .contains("legacy core stream")
    );
}

#[test]
fn legacy_reported_hash_uses_the_format_four_preimage() {
    let mut head = legacy::Head::default();
    let status = event(
        AuthorKind::Node,
        1,
        NODE_STATUS,
        vec![Change::Create(no_failure())],
    );
    head.advance(REPORTED_FIELD, 7, 1000, &[status]).unwrap();
    assert_eq!(
        head.hash.as_slice(),
        bytes_of("ca3587bb8cb3e852753386a88f45f93f54abc43bb096a028557bf62ec60aaaf5")
    );
}

#[test]
fn trusted_histories_cannot_have_temporary_signing_keys() {
    for ty in [EntityType::UserSigningKey, EntityType::AgentSigningKey] {
        let mut blocks = history();
        let mutation = &mut blocks[1].1[0].mutations[0];
        mutation.header.entity_type = ty as u32;
        mutation.body.payload = Some(vec![8, 1]);
        let dir = tempfile::tempdir().unwrap();
        write_old(dir.path(), &blocks, &base64);
        let error = crate::plan::dry_run(dir.path(), None)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("unexpected signing key in trusted history"),
            "{error}"
        );
    }
}

#[test]
fn legacy_hashes_distinguish_timestamps_even_when_their_status_is_the_same() {
    let key = UserKey {
        id: 1,
        user_id: 2,
        material: UserKeyMaterial::ExternalSigningKey(ExternalSigningKey {
            public_key: [5; 32],
        }),
        status: UserKeyStatus::Active,
        label: String::new(),
    };
    let mut blocks = history();
    blocks.truncate(1);
    blocks.push((
        1,
        vec![event(
            AuthorKind::User,
            2,
            ENTITY_WRITES,
            vec![Change::Create(key.into())],
        )],
    ));
    let dir = tempfile::tempdir().unwrap();
    // The format 4 bytes for a key revoked at -1 happen to encode an
    // active key in format 5. A source decoder must not use that reading.
    let tenant = write_old_streams(dir.path(), &core_alone(&blocks), &|_, _, _| {});
    let old = old_blocks_of(dir.path(), tenant);
    let mut modified = old[1].clone();
    let payload = modified.core[0].mutations[0].body.payload.as_mut().unwrap();
    let converted = crate::lifecycle::convert(EntityType::UserKey as u32, payload)
        .unwrap()
        .unwrap();
    assert_eq!(
        UserKey::decode(&converted).unwrap().status,
        UserKeyStatus::Revoked
    );
    *payload.last_mut().unwrap() = codec::zigzag(1) as u8;
    assert_eq!(*payload, converted);
    let mut pass = crate::plan::Pass::new(tenant, &[], crate::plan::PREVIOUS, None);
    pass.block(old[0].clone()).unwrap();
    assert!(
        pass.block(modified)
            .unwrap_err()
            .to_string()
            .contains("legacy core stream")
    );
}

#[test]
fn an_old_history_becomes_the_history_the_current_engine_writes() {
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let tenant = write_old(&old, &history(), &base64);
    let (expected, state_expected) = current(&history(), dir.path());

    let rewrites = convert(&old, &out, None).unwrap().unwrap();
    let [rewrite] = rewrites.as_slice() else {
        panic!("one tenant")
    };
    assert_eq!(rewrite.plan.pending(), [STEP]);
    assert_eq!(
        Some(&rewrite.new_head),
        state_expected.block_reference().as_ref()
    );
    assert_ne!(rewrite.old_head, rewrite.new_head);
    assert_eq!(blocks_of(&out, tenant), expected);

    let written = Engine::open(state(&out, &tenant), page()).unwrap();
    assert_eq!(written.head(), state_expected.head());
    assert_eq!(key_of(&written, 1), [1; 32]);
    assert_eq!(key_of(&written, 2), [23; 32]);
    assert!(written.latest::<Node>(3).unwrap().unwrap().value.is_none());

    let mut replayed = Engine::create(dir.path().join("replayed.mat"), page()).unwrap();
    for block in &expected {
        replayed.replay(block).unwrap();
    }
    assert_eq!(replayed.head(), written.head());
    assert_eq!(key_of(&replayed, 2), [23; 32]);

    let text = std::fs::read_to_string(out.join("rewrite.txt")).unwrap();
    assert!(text.contains(&format!("step {STEP}: to apply")));
    assert!(!out.join("check").exists());
}

#[test]
fn unexpected_event_signatures_are_reported_and_never_stripped() {
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let mut blocks = history();
    blocks[1].1[0].signature = Some(NonEmptyBytes(vec![9; 64]));
    write_old(&old, &blocks, &base64);
    let plan = crate::plan::dry_run(&old, None).unwrap().remove(0);
    assert_eq!(plan.signatures.events, 1);
    assert_eq!(plan.unsupported_signatures[&NODE_REPORT].first, 2);
    assert!(
        convert(&old, &out, None)
            .unwrap_err()
            .to_string()
            .contains("unsupported signature")
    );
    assert!(!out.exists());
}

#[test]
fn a_successor_control_record_requires_another_signature() {
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let mut blocks = history();
    let record = Change::Create(control(2, WriteTrust::TrustedPrimary));
    blocks.push((
        2,
        vec![event(AuthorKind::Node, 1, APPLY_CONTROL, vec![record])],
    ));
    write_old(&old, &blocks, &base64);
    assert!(
        convert(&old, &out, None)
            .unwrap_err()
            .to_string()
            .contains("single trusted primary epoch")
    );
    assert!(!out.exists());
}

#[test]
fn a_history_of_one_epoch_opens_under_the_verification_a_primary_requires() {
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let mut blocks = history();
    blocks.truncate(3);
    let tenant = write_old(&old, &blocks, &base64);
    convert(&old, &out, None).unwrap().unwrap();
    let mut opened = Engine::open(state(&out, &tenant), page()).unwrap();
    let log = Log::open(&out, CHUNK).unwrap();
    opened.recover_controlled(&log.reader(), tenant).unwrap();
    assert_eq!(key_of(&opened, 2), [22; 32]);
}

#[test]
fn a_history_in_the_new_form_is_applied_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let (old, new, again) = (
        dir.path().join("old"),
        dir.path().join("new"),
        dir.path().join("again"),
    );
    std::fs::create_dir(&old).unwrap();
    write_old(&old, &history(), &base64);
    convert(&old, &new, None).unwrap().unwrap();

    let plans = crate::plan::dry_run(&new, None).unwrap();
    assert!(plans[0].pending().is_empty());
    assert!(plans[0].refusals().is_empty());
    assert_eq!((plans[0].steps[0].old, plans[0].steps[0].new), (0, 4));
    assert!(format!("{}", plans[0]).contains(&format!("step {STEP}: applied")));
    assert!(convert(&new, &again, None).unwrap().is_none());
    assert!(!again.exists());
}

#[test]
fn a_history_of_both_forms_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    write_old(&old, &history(), &|seq, key| {
        if seq < 4 {
            base64(seq, key)
        } else {
            key.to_vec()
        }
    });
    let plans = crate::plan::dry_run(&old, None).unwrap();
    assert_eq!((plans[0].steps[0].old, plans[0].steps[0].new), (3, 1));
    let error = convert(&old, &out, None).unwrap_err().to_string();
    assert_eq!(
        error,
        format!("{STEP}: 3 payloads are in the old form and 1 in the new form")
    );
    assert!(!out.exists());
}

#[test]
fn a_key_in_neither_form_is_refused_by_block_and_node_and_not_printed() {
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    write_old(&old, &history(), &|seq, key| {
        if seq == 3 {
            b"not-a-key".to_vec()
        } else {
            base64(seq, key)
        }
    });
    let plans = crate::plan::dry_run(&old, None).unwrap();
    let span = crate::Span {
        payloads: 1,
        first: 3,
        last: 3,
    };
    assert_eq!(
        plans[0].steps[0].neither,
        [(2, (span, "not the base64 text of 32 bytes"))].into()
    );
    let text = format!("{}", plans[0]);
    assert!(text.contains(&format!(
        "refused: {STEP}: entity 2: 1 payload in block 3 (not the base64 text of 32 bytes)"
    )));
    assert!(!text.contains("not-a-key"));
    assert!(convert(&old, &out, None).is_err());
    assert!(!out.exists());
}

#[test]
fn two_members_of_one_key_are_refused_by_block() {
    use NodeLifecycleStatus::*;
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let mut blocks = history();
    blocks.truncate(3);
    let update = |id, status, version, key| Change::Update {
        entity: node(id, status, key),
        version,
    };
    let enrol = |id, status, key| {
        let create = Change::Create(node(id, status, key));
        event(AuthorKind::Node, 1, NODE_REPORT, vec![create])
    };
    let leave = vec![
        update(5, MemberDraining, 2, [55; 32]),
        update(2, MemberEvicted, 3, [22; 32]),
    ];
    blocks.push((1, vec![enrol(4, EnrollmentRequested, [22; 32])]));
    blocks.push((1, vec![enrol(5, MemberDraining, [22; 32])]));
    blocks.push((1, vec![event(AuthorKind::Node, 1, NODE_REPORT, leave)]));
    blocks.push((1, vec![enrol(6, MemberActive, [22; 32])]));
    blocks.push((1, vec![enrol(7, MemberActive, [55; 32])]));
    write_old(&old, &blocks, &base64);

    let plans = crate::plan::dry_run(&old, None).unwrap();
    let shared = |block, entity, holder| crate::Shared {
        block,
        entity,
        holder,
    };
    assert_eq!(plans[0].steps[0].shared, [shared(5, 5, 2), shared(8, 7, 5)]);
    let error = convert(&old, &out, None).unwrap_err().to_string();
    assert_eq!(
        error,
        format!(
            "{STEP}: block 5: entity 5 takes the key that entity 2 holds\n\
             {STEP}: block 8: entity 7 takes the key that entity 5 holds"
        )
    );
    assert!(!format!("{}", plans[0]).contains(&STANDARD.encode([22; 32])));
    assert!(!out.exists());
}

#[test]
fn an_epoch_of_verified_writes_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let mut blocks = history();
    let record = Change::Create(control(1, WriteTrust::VerifiedWrites));
    blocks[0].1 = vec![event(AuthorKind::RootKey, 0, APPLY_CONTROL, vec![record])];
    write_old(&old, &blocks, &base64);
    let error = convert(&old, &out, None).unwrap_err().to_string();
    assert_eq!(
        error,
        "block 1: invalid founding record: missing founding cluster CA"
    );
    assert!(!out.exists());
}

#[test]
fn the_dry_run_of_the_history_counts_what_a_run_changes() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old");
    std::fs::create_dir(&old).unwrap();
    let tenant = write_old(&old, &history(), &base64);
    let plans = crate::plan::dry_run(&old, None).unwrap();
    assert_eq!(
        format!("{}", plans[0]),
        format!(
            "tenant {}
  4 blocks of 5 writes
  0 split writes rejoined
  control epochs: 1 (trusted primary)
  signatures: 0 of blocks, 0 of events, 1 of control records
  block format: 4 -> 5
  requests: 4 nonces, 0 author times changed, 0 link registrations
  public origin: unset (0 settings records, 0 passkey records)
  lifecycle-status: 0 records
  cluster-admin-custody-rotate: 0 templates
  remove-passwords: 0 hashes discarded, 0 writes and 0 empty blocks omitted
  step node-wg-public-key-bytes: to apply
    4 payloads in the old form, 0 in the new form, 1 without the field
    without the field: entity 3: 1 payload in block 2
  step node-status-failures: applied
    0 payloads in the old form, 0 in the new form, 0 without the field
  step node-status-runtime-versions: applied
    0 payloads in the old form, 0 in the new form, 0 without the field
  step node-status-proxy-network-diagnostics: applied
    0 payloads in the old form, 0 in the new form, 0 without the field
  step instance-status-network-diagnostics: applied
    0 payloads in the old form, 0 in the new form, 0 without the field
  step acme-failure-reason: applied
    0 payloads in the old form, 0 in the new form, 0 without the field
  step node-invite-key-remove-ca: applied
    0 payloads in the old form, 0 in the new form, 0 without the field
",
            crate::plan::hex(&tenant)
        )
    );
}

#[test]
fn a_log_a_primary_holds_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    write_old(dir.path(), &history(), &base64);
    let held = Log::open(dir.path(), CHUNK).unwrap();
    let error = crate::plan::dry_run(dir.path(), None)
        .unwrap_err()
        .to_string();
    assert!(
        error
            .ends_with("is in use: stop the primary, or read a copy of its *.log files and log.id")
    );
    drop(held);
    crate::plan::dry_run(dir.path(), None).unwrap();
    let empty = tempfile::tempdir().unwrap();
    let error = crate::plan::dry_run(empty.path(), None)
        .unwrap_err()
        .to_string();
    assert!(error.ends_with("holds no block log"));
    assert_eq!(std::fs::read_dir(empty.path()).unwrap().count(), 0);
}

#[test]
fn a_field_is_replaced_or_left_out_at_its_path_alone() {
    use datamodel::codec::{put_len_field, put_varint_field};
    let record = |key: Option<&[u8]>| {
        let (mut reported, mut unredacted, mut payload) = (vec![], vec![], vec![]);
        put_len_field(&mut reported, 1, b"machine");
        if let Some(key) = key {
            put_len_field(&mut reported, 3, key);
        }
        put_varint_field(&mut reported, 5, 2);
        put_varint_field(&mut unredacted, 2, 3);
        put_len_field(&mut unredacted, 4, &reported);
        put_len_field(&mut payload, 2, &[3; 300]);
        put_len_field(&mut payload, 3, &unredacted);
        payload
    };
    let leaf = crate::steps::STEPS[0].leaf;
    let old = record(Some(STANDARD.encode([6; 32]).as_bytes()));
    assert_eq!(
        field::replace(&old, &[3, 4, 3], &leaf),
        Ok(record(Some(&[6; 32])))
    );
    let zero = record(Some(STANDARD.encode([0; 32]).as_bytes()));
    assert_eq!(field::replace(&zero, &[3, 4, 3], &leaf), Ok(record(None)));
    assert_eq!(
        field::replace(&record(None), &[3, 4, 3], &leaf),
        Err(Miss::Absent)
    );
    assert_eq!(
        field::replace(&record(Some(&[6; 32])), &[3, 4, 3], &leaf),
        Err(Miss::Form("not the base64 text of 32 bytes"))
    );
    assert_eq!(field::without(&old, &[3, 4, 3]), Ok(record(None)));
    assert_eq!(
        field::replace(&old[1..], &[3, 4, 3], &leaf),
        Err(Miss::Malformed)
    );
}

fn with_field(record: &[u8], path: &[u32], value: &[u8]) -> Vec<u8> {
    use datamodel::codec::{Reader, put_len_field, put_varint_field};
    let (&at, rest) = path.split_first().unwrap();
    let set = |out: &mut Vec<u8>, held: &[u8]| {
        if rest.is_empty() {
            put_len_field(out, at, value);
        } else {
            put_len_field(out, at, &with_field(held, rest, value));
        }
    };
    let mut out = vec![];
    let mut placed = false;
    let mut reader = Reader::new(record);
    while let Some(tag) = reader.next_tag().unwrap() {
        if !placed && tag > at {
            set(&mut out, &[]);
            placed = true;
        }
        if reader.varint().unwrap() & 7 == 0 {
            put_varint_field(&mut out, tag, reader.varint().unwrap());
            continue;
        }
        let body = reader.len_prefixed().unwrap();
        if tag == at {
            set(&mut out, body);
            placed = true;
        } else {
            put_len_field(&mut out, tag, body);
        }
    }
    if !placed {
        set(&mut out, &[]);
    }
    out
}

fn unprefixed(text: &[u8]) -> Leaf {
    let new = text
        .strip_prefix(b"old:")
        .ok_or("no text of the old form")?;
    Ok(Some(new.to_vec()))
}

const OTHER_STEPS: &[Step] = &[
    Step {
        name: "profile-name",
        entity_type: EntityType::NodeProfile as u32,
        path: &[2, 2],
        leaf: unprefixed,
        unknown: None,
        names_absent: true,
        unique: None,
    },
    Step {
        name: "proxy-runner-field",
        entity_type: EntityType::NodeReportedStatus as u32,
        path: &[2, 5, 3, 12],
        leaf: |_| Ok(None),
        unknown: None,
        names_absent: true,
        unique: None,
    },
];

#[test]
fn a_step_reaches_a_redacted_partition_and_an_entity_of_the_reported_tree() {
    let profile = |name: &str| {
        Entity::from(NodeProfile::from(LogicalNodeProfile {
            id: 1,
            name: Label(name.into()),
            ssh: None,
            sudo: None,
        }))
    };
    let status = |node_version, restarts| {
        Entity::from(NodeReportedStatus::from(LogicalNodeReportedStatus {
            node_id: 1,
            node_version: PositiveU32(node_version),
            missing_accounts: vec![],
            failures: ReconcileFailures::default(),
            proxy: Some(ProxyStatus {
                version: SoftwareVersion("v1".into()),
                preparer: None,
                runner: Some(RunnerStatus {
                    running_pid: None,
                    running_artifact: None,
                    status: RunningStatus::Running,
                    number_of_restarts: restarts,
                    last_restart_at: None,
                    exit_code: None,
                    crash_reason: None,
                    devices: vec![],
                }),
            }),
            runtime_versions: RuntimeVersions::default(),
            nvidia_driver_version: None,
            nvidia_container_toolkit_version: None,
        }))
    };
    let found = vec![
        Change::Create(control(1, WriteTrust::TrustedPrimary)),
        Change::Create(node(1, NodeLifecycleStatus::MemberActive, [1; 32])),
    ];
    let rename = Change::Update {
        entity: profile("owners"),
        version: 2,
    };
    let restated = Change::Update {
        entity: status(1, 1),
        version: 2,
    };
    let by_node = |operation, change| vec![event(AuthorKind::Node, 1, operation, vec![change])];
    let blocks: Streams = vec![
        (
            1,
            vec![
                event(AuthorKind::RootKey, 0, APPLY_CONTROL, found),
                event(
                    AuthorKind::User,
                    2,
                    ENTITY_WRITES,
                    vec![Change::Create(profile("operators"))],
                ),
            ],
            vec![],
        ),
        (
            1,
            vec![],
            by_node(NODE_STATUS, Change::Create(status(1, 0))),
        ),
        (
            1,
            by_node(ENTITY_WRITES, rename),
            by_node(NODE_STATUS, restated),
        ),
    ];

    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let tenant = write_old_streams(&old, &blocks, &|_, entity_type, payload| {
        if entity_type == EntityType::NodeProfile as u32 {
            let prefixed = |name: &[u8]| Ok(Some([b"old:", name].concat()));
            *payload = field::replace(payload, &[2, 2], &prefixed).unwrap();
        } else if entity_type == EntityType::NodeReportedStatus as u32 {
            *payload = with_field(payload, &[2, 5, 3, 12], b"gone");
        }
    });
    let (expected, state_expected) = current_streams(&blocks, dir.path());
    let stored = old_blocks_of(&old, tenant);
    assert!(stored[1].core.is_empty() && !stored[2].reported.is_empty());
    for block in &stored[1..] {
        let event = &block.reported[0];
        let payload = event.mutations[0].body.payload.as_ref().unwrap();
        assert!(Entity::decode(EntityType::NodeReportedStatus as u32, payload).is_err());
    }

    let rewrites = crate::write::rewrite(&old, &out, OTHER_STEPS, None, None)
        .unwrap()
        .unwrap();
    let steps = &rewrites[0].plan.steps;
    assert_eq!((steps[0].old, steps[1].old), (2, 2));
    assert_eq!(rewrites[0].plan.signatures.events, 0);
    assert_eq!(blocks_of(&out, tenant), expected);
    assert_eq!(
        Some(&rewrites[0].new_head),
        state_expected.block_reference().as_ref()
    );
    assert_ne!(stored[2].seal.core.hash, expected[2].seal.core.hash);
    assert_ne!(stored[2].seal.reported.hash, expected[2].seal.reported.hash);

    let written = Engine::open(state(&out, &tenant), page()).unwrap();
    assert_eq!(
        written.latest::<NodeProfile>(1).unwrap().unwrap().value,
        Some(NodeProfile::from(LogicalNodeProfile {
            id: 1,
            name: Label("owners".into()),
            ssh: None,
            sudo: None,
        }))
    );
    drop(written);

    let log = Log::open(&out, CHUNK).unwrap();
    let plans = crate::plan::scan(&log.reader(), OTHER_STEPS, None).unwrap();
    assert!(plans[0].pending().is_empty() && plans[0].refusals().is_empty());
    assert_eq!((plans[0].steps[0].old, plans[0].steps[0].new), (0, 2));
    let absent = &plans[0].steps[1].absent;
    assert_eq!(absent[&1].payloads, 2);
}

/// One control epoch that a node replays under the laws: node 2 reports
/// a new key twice.
fn lawful() -> Blocks {
    use NodeLifecycleStatus::MemberActive;
    let found = vec![
        Change::Create(control(1, WriteTrust::TrustedPrimary)),
        Change::Create(node(1, MemberActive, [1; 32])),
        Change::Create(node(2, MemberActive, [2; 32])),
    ];
    vec![
        (1, vec![event(AuthorKind::RootKey, 0, APPLY_CONTROL, found)]),
        (1, vec![report(2, 2, [22; 32])]),
        (1, vec![report(2, 3, [23; 32])]),
    ]
}

fn controls<'a>(writes: impl Iterator<Item = &'a WriteEvent>) -> Vec<ControlRecord> {
    let mutations = writes.flat_map(|event| &event.mutations);
    mutations
        .filter(|mutation| mutation.header.entity_type == EntityType::ControlRecord as u32)
        .map(|mutation| ControlRecord::decode(mutation.body.payload.as_ref().unwrap()).unwrap())
        .collect()
}

fn node_of(data: &Path) -> worker::Config {
    std::fs::create_dir(data).unwrap();
    worker::Config {
        data: data.to_owned(),
        cluster: "primary:9443".into(),
        primary: None,
        invite: None,
        reconciler: "opendeploy-reconciler".into(),
        enroll_only: false,
        observe_only: false,
        underlay_address: None,
        web_ca: None,
        recovery_endpoint: None,
        releases: None,
    }
}

/// The snapshot a primary sends a node at `head`, with the control records
/// a node in the projection mode gets.
fn snapshot(control: &[ControlRecord], head: u64, engine: Option<&Engine>) -> client::msg::Connect {
    let mut frame = match engine {
        Some(engine) => {
            let forest = projection::Forest::build(engine).unwrap();
            let nodes = projection::NodeForest::build(&forest);
            nodes.snapshot(2, head).unwrap()
        }
        None => projection::NodeFrame {
            block_seq: head,
            snapshot: true,
            ..Default::default()
        },
    };
    frame.control = control.to_vec();
    client::msg::Connect::Snapshot(frame.into())
}

fn refusal(result: Result<(), Box<dyn std::error::Error + Send + Sync>>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn a_node_that_holds_the_first_control_record_takes_the_rewritten_history_of_one_epoch() {
    use client::payload::SubscriptionMode::{Projection, Redacted};
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let tenant = write_old(&old, &lawful(), &base64);
    let before = controls(old_blocks_of(&old, tenant).iter().flat_map(|b| &b.core));
    assert_eq!((before.len(), before[0].signatures.len()), (1, 1));
    let (projected, redacted, other) = (
        node_of(&dir.path().join("projected")),
        node_of(&dir.path().join("redacted")),
        node_of(&dir.path().join("other")),
    );
    for node in [&projected, &redacted] {
        worker::receive(node, 2, Projection, 3, vec![snapshot(&before, 3, None)]).unwrap();
    }
    let mut founded_apart = before.clone();
    founded_apart[0].statement.parent = ControlStatementParent::ControlGenesis(ControlGenesis {
        nonce: [6; 32],
        root_commitment: [5; 32],
    });
    founded_apart[0].signatures.clear();
    let sent = vec![snapshot(&founded_apart, 3, None)];
    worker::receive(&other, 2, Projection, 3, sent).unwrap();

    convert(&old, &out, None).unwrap().unwrap();
    let after = blocks_of(&out, tenant);
    for (old, new) in old_blocks_of(&old, tenant).iter().zip(&after) {
        assert_ne!(old.seal.core.hash, new.seal.core.hash);
    }
    let mut engine = Engine::open(state(&out, &tenant), page()).unwrap();
    let log = Log::open(&out, CHUNK).unwrap();
    engine.recover_controlled(&log.reader(), tenant).unwrap();
    let records = engine.records::<ControlRecord>().unwrap();
    assert_eq!(records, controls(after.iter().flat_map(|b| &b.writes)));
    assert_eq!(records, before);

    let sent = snapshot(&records, 3, Some(&engine));
    worker::receive(&projected, 2, Projection, 3, vec![sent]).unwrap();

    let frames: Vec<_> = after
        .iter()
        .map(datamodel::wire::CoreStreamFrame::from_block)
        .collect();
    let replay = || {
        client::msg::Connect::Replay(datamodel::protocols::ReplayBatch {
            first: 1,
            through: 3,
            format: datamodel::protocols::BatchFormat::Plain,
            data: frames.encoded(),
        })
    };
    let sent = vec![replay(), snapshot(&[], 3, Some(&engine))];
    worker::receive(&redacted, 2, Redacted, 3, sent).unwrap();
    assert_eq!(
        refusal(worker::receive(&redacted, 2, Redacted, 3, vec![replay()])),
        "invalid redacted replay batch"
    );

    let sent = snapshot(&records, 3, Some(&engine));
    assert_eq!(
        refusal(worker::receive(&other, 2, Projection, 3, vec![sent])),
        "conflicting control history"
    );
    assert_eq!(
        refusal(worker::receive(&other, 2, Redacted, 3, vec![replay()])),
        "conflicting control history"
    );
}

// Both fixtures end their unredacted fields with a lifecycle status.
// Format 4 used the same tag for a nullable revocation timestamp.
fn legacy_revocation(payload: &mut Vec<u8>, tag: u8, time: Option<i64>) {
    *payload = field::replace(payload, &[3], &|visible| {
        let status = if time.is_some() { 2 } else { 1 };
        let mut old = visible.strip_suffix(&[tag << 3, status]).unwrap().to_vec();
        if let Some(time) = time {
            codec::put_varint_field(&mut old, tag.into(), codec::zigzag(time));
        }
        Ok(Some(old))
    })
    .unwrap();
}

fn legacy_password(payload: &mut Vec<u8>, hash: &[u8]) {
    *payload = field::replace(payload, &[2], &|hidden| {
        let mut old = hidden.to_vec();
        codec::put_len_field(&mut old, 5, hash);
        Ok(Some(old))
    })
    .unwrap();
}

fn profile(id: u64, name: &str) -> User {
    User::from(LogicalUser {
        id,
        name: Some(NonEmptyString(name.into())),
        email: Some(NonEmptyString("alice@example.org".into())),
        web_authn_id: vec![2; 16],
        status: UserStatus::Active,
        invite: None,
    })
}

#[test]
fn missing_login_keys_are_reported_from_the_final_versions() {
    use crate::passwords::Logins;
    let mut logins = Logins::default();
    for (id, status) in [
        (1, UserStatus::Active),
        (2, UserStatus::Active),
        (3, UserStatus::Active),
        (4, UserStatus::Rejected),
        (5, UserStatus::RecoveringLocked),
    ] {
        let mut user = profile(id, "name");
        user.unredacted.status = status;
        logins.record(&user.into());
    }
    let mut key = UserKey {
        id: 1,
        user_id: 1,
        material: UserKeyMaterial::ExternalSigningKey(ExternalSigningKey {
            public_key: [1; 32],
        }),
        status: UserKeyStatus::Active,
        label: String::new(),
    };
    logins.record(&key.clone().into());
    key.status = UserKeyStatus::Revoked;
    logins.record(&key.clone().into());
    key.status = UserKeyStatus::Active;
    key.user_id = 2;
    key.id = 2;
    logins.record(&key.clone().into());
    key.id = 3;
    key.user_id = 3;
    key.material = UserKeyMaterial::P256SigningKey(P256SigningKey {
        public_key: [4; 65],
    });
    logins.record(&key.into());
    assert_eq!(logins.without_key(), [1, 5]);
}

#[test]
fn password_only_writes_disappear_and_retained_profiles_are_renumbered() {
    use datamodel::operation_id::client::*;
    let mut blocks = core_alone(&lawful());
    blocks.truncate(1);
    let names = [
        (datamodel::operation_id::system::BOOTSTRAP_ACCESS, "Alice"),
        (CHANGE_PASSWORD, "Alice"),
        (RENAME_ACCOUNT, "Alice Smith"),
        (CHANGE_PASSWORD, "Alice Smith"),
        (VIEWED_UPDATES, "Alice Jones"),
        (CHANGE_PASSWORD, "Alice Jones"),
    ];
    for (i, (op, name)) in names.into_iter().enumerate() {
        let user = profile(4, name);
        let write = if i == 0 {
            event(
                AuthorKind::RootKey,
                0,
                op,
                vec![Change::Create(user.into())],
            )
        } else {
            let mut write = event(
                AuthorKind::User,
                4,
                op,
                vec![Change::Update {
                    entity: user.into(),
                    version: i as u32 + 1,
                }],
            );
            write.header.session = Some(datamodel::block::EventHeaderSession::UserSessionId(1));
            write
        };
        blocks.push((1, vec![write], vec![]));
    }
    // A separate report survives the password removal in the fifth block.
    blocks[4].2.push(event(
        AuthorKind::Node,
        1,
        NODE_STATUS,
        vec![Change::Create(no_failure())],
    ));
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let tenant = write_old_streams(&old, &blocks, &|seq, ty, payload| {
        if ty == EntityType::User as u32 {
            match seq {
                2 => legacy_password(payload, b"initial"),
                3 | 4 => legacy_password(payload, b"second"),
                7 => legacy_password(payload, b"third"),
                _ => {}
            }
        }
    });
    let plan = crate::plan::dry_run(&old, None).unwrap().remove(0);
    assert_eq!(plan.password_hashes, 4);
    assert_eq!((plan.omitted_writes, plan.omitted_blocks), (3, 2));
    assert_eq!(plan.users_without_login_key, [4]);
    assert!(plan.to_string().contains("no usable sign-in key: [4]"));
    assert_eq!(plan.pending(), ["remove-passwords"]);
    assert!(!plan.to_string().contains("initial"));
    let rewrites = convert(&old, &out, None).unwrap().unwrap();
    assert_eq!(rewrites[0].old_head.block_seq.0, 7);
    assert_eq!(rewrites[0].new_head.block_seq.0, 5);
    let rewritten = blocks_of(&out, tenant);
    assert_eq!(
        rewritten.iter().map(|b| b.time).collect::<Vec<_>>(),
        [1000, 2000, 4000, 5000, 6000]
    );
    let ops = [
        APPLY_CONTROL,
        datamodel::operation_id::system::BOOTSTRAP_ACCESS,
        RENAME_ACCOUNT,
        NODE_STATUS,
        VIEWED_UPDATES,
    ];
    for (i, (block, op)) in rewritten.iter().zip(ops).enumerate() {
        assert_eq!(block.block_seq.0, i as u64 + 1);
        assert_eq!(block.seal.write_seq, block.block_seq.0);
        assert_eq!(block.writes[0].header.operation_id, op);
        assert!(!block.encoded().windows(7).any(|w| w == b"initial"));
        assert!(!block.encoded().windows(6).any(|w| w == b"second"));
    }
    let state = Engine::open(state(&out, &tenant), page()).unwrap();
    let version = state.version::<User>(4, 3).unwrap().unwrap();
    assert_eq!(
        version.value.unwrap().redacted.name.unwrap().0,
        "Alice Jones"
    );
    assert!(state.version::<User>(4, 4).unwrap().is_none());
    assert_eq!(
        crate::plan::dry_run(&out, None).unwrap()[0].password_hashes,
        0
    );
}

#[test]
fn a_second_recovery_only_marks_the_link_redeemed_while_the_user_is_locked() {
    use datamodel::operation_id::{client::REDEEM_RECOVERY, system::BOOTSTRAP_ACCESS};
    let mut blocks = lawful();
    blocks.truncate(1);
    let mut user = profile(4, "Alice");
    let create = Change::Create(user.clone().into());
    blocks.push((
        1,
        vec![event(
            AuthorKind::RootKey,
            0,
            BOOTSTRAP_ACCESS,
            vec![create],
        )],
    ));
    user.unredacted.status = UserStatus::RecoveringLocked;
    for id in [1, 2] {
        let mut link = UserRecovery {
            id,
            user_id: 4,
            expires_at: 60_000,
            status: UserRecoveryStatus::Active,
        };
        let issue = Change::Create(link.clone().into());
        blocks.push((
            1,
            vec![event(AuthorKind::User, 1, ENTITY_WRITES, vec![issue])],
        ));
        link.status = UserRecoveryStatus::Redeemed;
        let redeem = vec![
            Change::Update {
                entity: user.clone().into(),
                version: id as u32 + 1,
            },
            Change::Update {
                entity: link.into(),
                version: 2,
            },
        ];
        blocks.push((
            1,
            vec![event(AuthorKind::UserRecovery, id, REDEEM_RECOVERY, redeem)],
        ));
    }
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let tenant = write_old_streams(&old, &core_alone(&blocks), &|seq, ty, payload| {
        if ty == EntityType::User as u32 {
            legacy_password(payload, format!("hash-{seq}").as_bytes());
        } else if ty == EntityType::UserRecovery as u32 {
            let mut visible = std::mem::take(payload);
            assert_eq!(visible.pop(), Some(if seq % 2 == 0 { 3 } else { 1 }));
            assert_eq!(visible.pop(), Some(32));
            if seq % 2 == 0 {
                codec::put_varint_field(&mut visible, 5, codec::zigzag(seq as i64 * 1000));
            }
            let mut hidden = vec![];
            codec::put_len_field(&mut hidden, 6, b"old-link");
            codec::put_len_field(payload, 2, &hidden);
            codec::put_len_field(payload, 3, &visible);
        }
    });
    convert(&old, &out, None).unwrap().unwrap();
    let rewritten = blocks_of(&out, tenant);
    let [link] = rewritten[5].writes[0].mutations.as_slice() else {
        panic!("only the link changed")
    };
    assert_eq!(link.header.entity_type, EntityType::UserRecovery as u32);
    assert_eq!(link.header.entity_id, 2);
    let recovery = UserRecovery::decode(link.body.payload.as_ref().unwrap()).unwrap();
    assert_eq!(recovery.status, UserRecoveryStatus::Redeemed);
    assert!(
        rewritten
            .iter()
            .all(|b| !b.encoded().windows(8).any(|w| w == b"old-link"))
    );
}

#[test]
fn custody_rotation_is_added_only_to_the_builtin_cluster_admin_template() {
    let [admin, space] = engine::builtin::templates();
    let mut legacy = admin.clone();
    legacy
        .spec
        .rules
        .retain(|r| !matches!(r.kind, AuthzTemplateRuleKind::AuthzCustodyTemplateRule(_)));
    let custom = AuthzGrantTemplate {
        id: 3,
        name: Identifier("custom".into()),
        builtin: false,
        ..legacy.clone()
    };
    let mut blocks = lawful();
    blocks.truncate(1);
    blocks[0].1.push(event(
        AuthorKind::Node,
        1,
        datamodel::operation_id::system::BOOTSTRAP_CLUSTER,
        vec![
            Change::Create(legacy.into()),
            Change::Create(space.clone().into()),
        ],
    ));
    blocks.push((
        1,
        vec![event(
            AuthorKind::User,
            1,
            ENTITY_WRITES,
            vec![Change::Create(custom.clone().into())],
        )],
    ));
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let tenant = write_old(&old, &blocks, &base64);
    assert_eq!(
        crate::plan::dry_run(&old, None).unwrap()[0].cluster_admin_templates,
        1
    );
    convert(&old, &out, None).unwrap().unwrap();
    let state = Engine::open(state(&out, &tenant), page()).unwrap();
    for expected in [admin, space, custom] {
        let v = state
            .latest::<AuthzGrantTemplate>(expected.id)
            .unwrap()
            .unwrap();
        assert_eq!(v.value, Some(expected));
    }
    assert_eq!(
        crate::plan::dry_run(&out, None).unwrap()[0].cluster_admin_templates,
        0
    );
}

#[test]
fn a_legacy_root_admin_and_read_session_share_one_global_write_number() {
    use datamodel::block::EventHeaderSession;
    use datamodel::operation_id::client::{CREATE_ROOT_ADMIN, REVOKE_SESSION};
    let user = User::from(LogicalUser {
        id: 1,
        name: Some(NonEmptyString("Alice".into())),
        email: None,
        web_authn_id: vec![1; 16],
        status: UserStatus::Active,
        invite: None,
    });
    let grant = AuthzGrant {
        id: 1,
        name: None,
        disabled: false,
        builtin: AuthzGrantBuiltin::None,
        users: AuthzGrantUsers::AuthzExactUsers(AuthzExactUsers { users: vec![1] }),
        grant: AuthzGrantGrant::AuthzTemplateGrant(AuthzTemplateGrant {
            template_id: 1,
            args: vec![],
        }),
    };
    let mut session = UserSession::from(LogicalUserSession {
        id: 1,
        session_id: NonEmptyString("handle".into()),
        user_id: 1,
        lifetime: 60000, // Format 4 absolute expiry.
        status: UserSessionStatus::Active,
        requesting_address: String::new(),
        user_agent: String::new(),
        token_hash: Some(NonEmptyBytes(vec![1; 32])),
        user_key_id: None,
    });
    let root = |changes| event(AuthorKind::RootKey, 1, CREATE_ROOT_ADMIN, changes);
    let mut blocks = core_alone(&lawful());
    blocks.truncate(1);
    blocks.push((
        1,
        vec![root(vec![
            Change::Create(user.into()),
            Change::Create(grant.into()),
        ])],
        vec![
            event(
                AuthorKind::Node,
                1,
                NODE_STATUS,
                vec![Change::Create(no_failure())],
            ),
            root(vec![Change::Create(session.clone().into())]),
        ],
    ));
    session.unredacted.status = UserSessionStatus::Revoked;
    let mut revoke = event(
        AuthorKind::User,
        1,
        REVOKE_SESSION,
        vec![Change::Update {
            entity: session.into(),
            version: 2,
        }],
    );
    revoke.header.session = Some(EventHeaderSession::UserSessionId(1));
    blocks.push((1, vec![], vec![revoke]));
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let tenant = write_old_streams(&old, &blocks, &|seq, ty, payload| {
        if ty == EntityType::User as u32 {
            legacy_password(payload, b"initial");
        }
        if ty == EntityType::UserSession as u32 {
            legacy_revocation(payload, 5, (seq == 3).then_some(3000));
        }
    });
    let plan = crate::plan::dry_run(&old, None).unwrap().remove(0);
    assert_eq!((plan.events, plan.joined), (4, 1));
    assert_eq!(plan.lifecycle_records, 2);
    assert_eq!(plan.password_hashes, 1);
    convert(&old, &out, None).unwrap().unwrap();
    let rewritten = blocks_of(&out, tenant);
    let block = &rewritten[1];
    assert_eq!(block.seal.write_seq, 3);
    assert_eq!(block.writes[0].header.operation_id, NODE_STATUS);
    assert_eq!(block.writes[1].header.operation_id, CREATE_ROOT_ADMIN);
    let mutations = &block.writes[1].mutations;
    assert_eq!(mutations.len(), 3);
    assert_eq!(
        mutations[2].header.entity_type,
        EntityType::UserSession as u32
    );
    let frame = datamodel::wire::CoreStreamFrame::from_block(block);
    assert_eq!(frame.events.len(), 1);
    assert_eq!(frame.events[0].write_seq, 3);
    let revoked = &rewritten[2].writes[0];
    assert_eq!(revoked.header.operation_id, REVOKE_SESSION);
    assert_eq!(
        revoked.header.session,
        Some(EventHeaderSession::UserSessionId(1))
    );
    assert!(revoked.header.nonce.is_some());
    assert!(revoked.signature.is_none());
    let state = Engine::open(state(&out, &tenant), page()).unwrap();
    let alice = state.latest::<User>(1).unwrap().unwrap();
    let session = state.version::<UserSession>(1, 1).unwrap().unwrap();
    let mut record = session.value.unwrap();
    assert_eq!(record.unredacted.status, UserSessionStatus::Active);
    assert_eq!(
        record.unredacted.lifetime + session.metadata.acceptance.time,
        60000
    );
    assert_eq!(record.redacted.token_hash.as_ref().unwrap().0, [1; 32]);
    assert_eq!(alice.metadata.acceptance.write_seq, 3);
    assert_eq!(alice.metadata.acceptance, session.metadata.acceptance);
    record.unredacted.status = UserSessionStatus::Revoked;
    assert_eq!(
        state.latest::<UserSession>(1).unwrap().unwrap().value,
        Some(record)
    );
}

#[test]
fn legacy_agent_bearers_activate_at_collection_or_direct_issue() {
    use AgentSessionStatus::*;
    use datamodel::block::EventHeaderSession;
    use datamodel::operation_id::client::*;
    let mut blocks = core_alone(&lawful());
    blocks.truncate(1);
    let expiry = 19_000;
    for (i, (op, status)) in [
        (REQUEST_AGENT_SESSION, Pending),
        (VIEWED_UPDATES, Approved),
        (COLLECT_AGENT_SESSION, Approved),
        (REVOKE_AGENT_SESSION, Revoked),
    ]
    .into_iter()
    .enumerate()
    {
        let row = AgentSession::from(LogicalAgentSession {
            id: 1,
            user_id: 1,
            session_id: NonEmptyString("agent".into()),
            status,
            requesting_address: String::new(),
            approval_code: Some(NonEmptyString("approve".into())),
            requested_signing_key: None,
            signing_key_id: None,
            invite: Some(1),
            token: (i >= 2).then(|| AgentToken {
                hash: Some(NonEmptyBytes(vec![7; 32])),
                prefix: NonEmptyString("a_agent".into()),
                lifetime: expiry, // Format 4 stored the absolute deadline here.
            }),
        });
        let change = match i {
            0 => Change::Create(row.into()),
            _ => Change::Update {
                entity: row.into(),
                version: i as u32 + 1,
            },
        };
        let author = match i {
            0 => AuthorKind::AgentSessionInvite,
            2 => AuthorKind::Node,
            _ => AuthorKind::User,
        };
        let mut write = event(author, 1, op, vec![change]);
        if op == REVOKE_AGENT_SESSION {
            // A legacy agent revoking itself wrote as the user.
            write.header.session = Some(EventHeaderSession::AgentSessionId(1));
        }
        blocks.push((1, vec![], vec![write]));
    }
    // Before protocol 30 an owner could issue an immediately active
    // session without an invitation or a separate collection event.
    let direct = AgentSession::from(LogicalAgentSession {
        id: 2,
        user_id: 1,
        session_id: NonEmptyString("direct".into()),
        status: Approved,
        requesting_address: String::new(),
        approval_code: None,
        requested_signing_key: None,
        signing_key_id: None,
        invite: None,
        token: Some(AgentToken {
            hash: Some(NonEmptyBytes(vec![8; 32])),
            prefix: NonEmptyString("a_direct".into()),
            lifetime: expiry,
        }),
    });
    let mut issue = event(
        AuthorKind::User,
        1,
        CREATE_AGENT_SESSION,
        vec![Change::Create(direct.into())],
    );
    issue.header.session = Some(EventHeaderSession::UserSessionId(1));
    issue.header.author_time = 2999;
    blocks[2].2.push(issue);
    let directory = tempfile::tempdir().unwrap();
    let old = directory.path().join("old");
    let out = directory.path().join("out");
    std::fs::create_dir(&old).unwrap();
    let tenant = write_old_streams(&old, &blocks, &|seq, ty, payload| {
        if ty == EntityType::AgentSession as u32 && seq >= 3 {
            *payload = field::replace(payload, &[3], &|visible| {
                let mut r = codec::Reader::new(visible);
                r.varint_field(1).unwrap();
                r.len_field(2).unwrap();
                r.varint_field(3).unwrap();
                r.varint_field(4).unwrap();
                let (fields, rest) = visible.split_at(visible.len() - r.len());
                let mut legacy = fields.to_vec();
                codec::put_varint_field(&mut legacy, 5, codec::zigzag(2999));
                legacy.extend_from_slice(rest);
                Ok(Some(legacy))
            })
            .unwrap();
        }
    });
    convert(&old, &out, None).unwrap().unwrap();
    let state = Engine::open(state(&out, &tenant), page()).unwrap();
    let version = |n| state.version::<AgentSession>(1, n).unwrap().unwrap();
    assert!(version(1).value.unwrap().unredacted.token.is_none());
    assert!(version(2).value.unwrap().unredacted.token.is_none());
    let active = version(3);
    let session = active.value.unwrap();
    assert_eq!(session.unredacted.status, Active);
    assert_eq!(session.unredacted.signing_key_id, None);
    let token = session.unredacted.token.unwrap();
    assert_eq!(active.metadata.acceptance.time + token.lifetime, expiry);
    assert_eq!(session.redacted.token.unwrap().hash.unwrap().0, [7; 32]);
    let revoked = version(4).value.unwrap();
    assert_eq!(revoked.unredacted.status, Revoked);
    assert_eq!(revoked.unredacted.token.unwrap(), token);
    assert_eq!(revoked.redacted.token.unwrap().hash.unwrap().0, [7; 32]);
    let rewritten = blocks_of(&out, tenant);
    let direct = state.version::<AgentSession>(2, 1).unwrap().unwrap();
    let row = direct.value.unwrap();
    assert_eq!(row.unredacted.status, Active);
    assert_eq!(row.unredacted.invite, None);
    assert_eq!(row.unredacted.signing_key_id, None);
    assert_eq!(row.redacted.token.unwrap().hash.unwrap().0, [8; 32]);
    assert_eq!(
        direct.metadata.acceptance.time + row.unredacted.token.unwrap().lifetime,
        expiry
    );
    assert_eq!(rewritten[2].writes[0].header.operation_id, VIEWED_UPDATES);
    let issued = &rewritten[2].writes[1].header;
    assert_eq!(issued.operation_id, CREATE_AGENT_SESSION);
    assert_eq!(issued.session, Some(EventHeaderSession::UserSessionId(1)));
    assert_eq!(issued.nonce, None);
    assert_eq!(rewritten[3].writes[0].header.nonce, None);
    let header = &rewritten[4].writes[0].header;
    assert_eq!(header.operation_id, REVOKE_AGENT_SESSION);
    assert!(header.nonce.is_some());
    assert!(rewritten[4].writes[0].signature.is_none());
    assert_eq!(header.author_kind, AuthorKind::User);
    assert_eq!(header.session, Some(EventHeaderSession::AgentSessionId(1)));
    assert_eq!(
        crate::plan::dry_run(&out, None).unwrap()[0].lifecycle_records,
        0
    );
}

#[test]
fn a_legacy_batch_of_link_revocations_remains_one_viewed_update() {
    use datamodel::operation_id::client::VIEWED_UPDATES;
    let invite = |id, status| {
        UserInvite::from(LogicalUserInvite {
            id,
            label: None,
            max_uses: None,
            uses: 0,
            expires_at: 60_000,
            status,
            grants: vec![],
        })
    };
    let mut blocks = core_alone(&lawful());
    blocks.truncate(1);
    let creates = (1..=2)
        .map(|id| Change::Create(invite(id, UserInviteStatus::Active).into()))
        .collect();
    let revocations = (1..=2)
        .map(|id| Change::Update {
            entity: invite(id, UserInviteStatus::Revoked).into(),
            version: 2,
        })
        .collect();
    blocks.push((
        1,
        vec![event(AuthorKind::User, 1, ENTITY_WRITES, creates)],
        vec![],
    ));
    blocks.push((
        1,
        vec![event(AuthorKind::User, 1, VIEWED_UPDATES, revocations)],
        vec![],
    ));
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let tenant = write_old_streams(&old, &blocks, &|seq, ty, payload| {
        if ty == EntityType::UserInvite as u32 {
            legacy_revocation(payload, 6, (seq == 3).then_some(3000));
            *payload = field::replace(payload, &[2], &|hidden| {
                let mut old = hidden.to_vec();
                codec::put_len_field(&mut old, 8, b"old-invite");
                Ok(Some(old))
            })
            .unwrap();
        }
    });
    convert(&old, &out, None).unwrap().unwrap();
    let rewritten = blocks_of(&out, tenant);
    let [batch] = rewritten[2].writes.as_slice() else {
        panic!("one historical write")
    };
    assert_eq!(batch.header.operation_id, VIEWED_UPDATES);
    assert!(batch.header.nonce.is_some());
    assert_eq!(batch.mutations.len(), 2);
    for (id, update) in (1..=2).zip(&batch.mutations) {
        assert_eq!(
            update.body.payload,
            Some(invite(id, UserInviteStatus::Revoked).encoded())
        );
    }
}

#[test]
fn split_writes_preserve_both_orders_and_get_one_nonce_per_write() {
    let core = |author| {
        event(
            AuthorKind::User,
            author,
            ENTITY_WRITES,
            vec![Change::Create(node(
                author,
                NodeLifecycleStatus::MemberActive,
                [1; 32],
            ))],
        )
    };
    let report = |author| {
        event(
            AuthorKind::User,
            author,
            ENTITY_WRITES,
            vec![Change::Create(no_failure())],
        )
    };
    let mut writes = crate::requests::merge(
        vec![core(1), core(2), core(3), core(4), core(5), core(5)],
        vec![report(8), report(2), report(9), report(4), report(6)],
    )
    .unwrap();
    let mut requests = crate::Requests::default();
    requests.translate(300_006, &mut writes).unwrap();
    assert_eq!(requests.assigned, 9);
    assert_eq!(requests.retimed, 9);
    let ids: Vec<_> = writes.iter().map(|e| e.header.author).collect();
    assert_eq!(ids, [1, 8, 2, 3, 9, 4, 5, 5, 6]);
    for (i, write) in writes.iter().enumerate() {
        assert_eq!(write.header.author_time, 300_006);
        assert_eq!(write.header.nonce, Some((i as u64 + 1).to_be_bytes()));
        if matches!(write.header.author, 2 | 4) {
            assert_eq!(write.mutations.len(), 2);
            assert_eq!(
                write.mutations[0].header.entity_type,
                EntityType::Node as u32
            );
            assert_eq!(
                write.mutations[1].header.entity_type,
                EntityType::NodeReportedStatus as u32
            );
        } else {
            assert_eq!(write.mutations.len(), 1);
        }
    }
}

#[test]
fn ambiguous_or_inconsistent_split_writes_are_refused() {
    use crate::requests::merge;
    let change = |author| event(AuthorKind::User, author, ENTITY_WRITES, vec![]);
    let a = || change(1);
    let b = || change(2);
    let duplicate = || vec![a(), a()];
    assert!(merge(duplicate(), vec![a()]).is_err());
    assert!(merge(vec![a()], duplicate()).is_err());
    assert!(merge(duplicate(), duplicate()).is_err());
    assert!(merge(vec![a(), b()], vec![b(), a()]).is_err());
    let mut signed = a();
    signed.signature = Some(NonEmptyBytes(vec![42; 64]));
    assert!(merge(vec![signed], vec![a()]).is_err());
}

#[test]
fn signed_custody_acquisitions_cannot_reuse_the_same_author_and_time() {
    let acquire = |author| {
        let mut e = event(
            AuthorKind::Node,
            author,
            datamodel::operation_id::cluster::ACQUIRE_CUSTODY,
            vec![],
        );
        e.signature = Some(NonEmptyBytes(vec![5; 64]));
        e
    };
    let mut requests = crate::Requests::default();
    let mut first = [acquire(2), acquire(3)];
    requests.translate(10, &mut first).unwrap();
    assert_eq!(first[0].header.nonce, Some([0; 8]));
    let error = requests.translate(11, &mut [acquire(2)]).unwrap_err();
    assert!(error.to_string().contains("duplicate custody request"));
}

#[test]
fn a_link_key_create_has_its_own_operation() {
    let key = UserInviteKey {
        id: 1,
        invite_id: 2,
        issuer_signing_key_id: 3,
        public_key: [1; 32],
    };
    let mut core = [event(
        AuthorKind::User,
        2,
        ENTITY_WRITES,
        vec![Change::Create(key.into())],
    )];
    let mut requests = crate::Requests::default();
    requests.translate(10, &mut core).unwrap();
    assert_eq!(requests.links, 1);
    assert_eq!(
        core[0].header.operation_id,
        datamodel::operation_id::client::REGISTER_LINK_KEY
    );
}

const ORIGIN: &str = "https://deploy.example.org:8443";

fn settings_history(archive: ClusterSettingsArchive) -> Blocks {
    let mut config = LogicalSystemConfig {
        custody_suite: CustodySuite::Standard,
        id: SingletonId(1),
        network_ula_prefix: [253, 1, 2, 3, 4, 5],
        settings: ClusterSettings {
            retention: RetentionPolicy::forever(),
            repo: RepoSettings { github_token: None },
            assets: ClusterSettingsAssets::HostStore(HostStore {}),
            archive: ClusterSettingsArchive::ArchiveOff(ArchiveOff {}),
            auth: AuthSettings {
                // Keep a field to replace with format 4's require_passkey below.
                public_origin: Some(ORIGIN.into()),
            },
            host: ClusterSettingsHost::ManagedHost(ManagedHost {}),
        },
    };
    let mut blocks = history();
    blocks.truncate(1);
    blocks.push((
        1,
        vec![event(
            AuthorKind::RootKey,
            0,
            datamodel::operation_id::system::PROVISION_SETTINGS,
            vec![Change::Create(SystemConfig::from(config.clone()).into())],
        )],
    ));
    config.settings.archive = archive;
    blocks.push((
        1,
        vec![event(
            AuthorKind::User,
            2,
            ENTITY_WRITES,
            vec![Change::Update {
                entity: SystemConfig::from(config).into(),
                version: 2,
            }],
        )],
    ));
    blocks
}

fn legacy_auth(seq: u64, ty: u32, payload: &mut Vec<u8>) {
    if ty == EntityType::SystemConfig as u32 {
        *payload = field::replace(payload, &[3, 2, 3], &|_| {
            let mut old = vec![];
            codec::put_len_field(
                &mut old,
                1,
                &BoolSetting {
                    value: BoolSettingValue::Bool(seq == 3),
                }
                .encoded(),
            );
            Ok(Some(old))
        })
        .unwrap();
    }
}

#[test]
fn a_settings_change_only_to_require_passkey_needs_pin_remapping() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = settings_history(ClusterSettingsArchive::ArchiveOff(ArchiveOff {}));
    let (current, _) = current(&blocks, dir.path());
    let mut verifier = engine::verifier::CoreVerifier::default();
    for block in &current[..2] {
        verifier
            .apply(&datamodel::wire::CoreStreamFrame::from_block(block))
            .unwrap();
    }
    assert!(matches!(
        verifier.apply(&datamodel::wire::CoreStreamFrame::from_block(&current[2])),
        Err(engine::Error::Rule(
            datamodel::wire::OperationRule::Unchanged
        ))
    ));
    let old = dir.path().join("old");
    std::fs::create_dir(&old).unwrap();
    write_old_streams(&old, &core_alone(&blocks), &legacy_auth);
    assert!(
        crate::plan::dry_run(&old, None)
            .unwrap_err()
            .to_string()
            .contains("unchanged SystemConfig version 2")
    );
}

#[test]
fn the_public_origin_is_explicit_for_existing_passkeys_and_applies_to_every_settings_version() {
    let key = UserKey {
        id: 1,
        user_id: 2,
        material: UserKeyMaterial::WebAuthnKey(WebAuthnKey {
            credential_id: NonEmptyBytes(vec![1]),
            public_key: NonEmptyBytes(vec![2; 65]),
        }),
        status: UserKeyStatus::Active,
        label: "test".into(),
    };
    let mut blocks = settings_history(ClusterSettingsArchive::ArchiveOn(ArchiveOn {
        store: ArchiveOnStore::HostStore(HostStore {}),
    }));
    blocks[2].1.push(event(
        AuthorKind::User,
        2,
        datamodel::operation_id::client::PASSKEY_REGISTER,
        vec![Change::Create(key.into())],
    ));
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let tenant = write_old_streams(&old, &core_alone(&blocks), &|seq, ty, payload| {
        legacy_auth(seq, ty, payload);
        if ty == EntityType::UserKey as u32 {
            // Before the label, format 4 omitted revoked_at for a live key.
            let before = payload.strip_suffix(b"\x20\x01\x2a\x04test").unwrap().len();
            payload.drain(before..before + 2);
        }
    });
    let plan = crate::plan::dry_run(&old, None).unwrap().remove(0);
    assert_eq!((plan.settings, plan.passkeys), (2, 1));
    assert_eq!(plan.pending(), ["lifecycle-status"]);
    assert!(
        convert(&old, &out, None)
            .unwrap_err()
            .to_string()
            .contains("--public-origin")
    );
    assert!(crate::plan::dry_run(&old, Some("https://deploy.example.org/")).is_err());
    assert!(!out.exists());
    convert(&old, &out, Some(ORIGIN)).unwrap().unwrap();
    let rewritten = blocks_of(&out, tenant);
    let key = &rewritten[2].writes[1].mutations[0];
    let key = UserKey::decode(key.body.payload.as_deref().unwrap()).unwrap();
    assert_eq!(key.status, UserKeyStatus::Active);
    assert_eq!(key.label, "test");
    for block in &rewritten[1..] {
        let m = &block.writes[0].mutations[0];
        let settings = SystemConfig::decode(m.body.payload.as_ref().unwrap()).unwrap();
        assert_eq!(
            settings.unredacted.settings.auth.public_origin.as_deref(),
            Some(ORIGIN)
        );
    }
    let plan = crate::plan::dry_run(&out, None).unwrap().remove(0);
    assert_eq!(plan.source_version, engine::BLOCK_VERSION);
    assert!(plan.refusals().is_empty());
}

// The payloads v0.0.666 wrote, printed from its data model: a status of a
// failure of every part, a status of one failure and one runtime, a status
// of neither, the status of an instance and a failed attempt.
const STATUS_OF_EVERY_FAILURE: &str = "12d5011a07066465706c6f792278200801121c7468652072656c65617365206973206e6f74207075626c697368656415080212117468652070726f78792063726173686564100803120c737368642072656675736573120804120e76697375646f20726566757365731c08051218636f6e7461696e65726420646964206e6f742073746172742a320a0876302e302e36363612090a03696d67100218041a1b08071203696d6718022002320605726f7574654a06054750552d31321c636f6e7461696e65726420322e332e372c2072756e6320312e352e331a0408011003";
const STATUS_OF_ONE_FAILURE: &str = "127a1a07066465706c6f792231300802122c74686520696d616765206f66207468652070726f787920636f756c64206e6f742062652070726570617265642a2a0a0876302e302e36363612090a03696d67100218041a1308071203696d67180220024a06054750552d313210636f6e7461696e65726420322e332e371a0408011003";
const STATUS_OF_NO_FAILURE: &str = "12351a07066465706c6f792a2a0a0876302e302e36363612090a03696d67100218041a1308071203696d67180220024a06054750552d311a0408011003";
const INSTANCE_STATUS: &str =
    "1217221508071203696d673204016101624a06054750552d311a0b080910d00f220418022002";
const FAILED_ATTEMPT: &str = "0804120d612e6578616d706c652e636f6d180120012801320101380552240a1f74686520617474656d7074207061737365642069747320646561646c696e6510904e";

const EVERY_FAILURE: &[(u64, &str)] = &[
    (1, "the release is not published"),
    (2, "the proxy crashed"),
    (3, "sshd refuses"),
    (4, "visudo refuses"),
    (5, "containerd did not start"),
];
const IMAGE_FAILURE: &[(u64, &str)] = &[(2, "the image of the proxy could not be prepared")];

fn bytes_of(hex: &str) -> Vec<u8> {
    let digits = hex.as_bytes().chunks(2);
    digits
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn version(text: &str) -> Option<SoftwareVersion> {
    Some(SoftwareVersion(text.into()))
}

fn runner() -> RunnerStatus {
    RunnerStatus {
        running_pid: Some(PositiveU32(7)),
        running_artifact: Some(ImageReference("img".into())),
        status: RunningStatus::Running,
        number_of_restarts: 2,
        last_restart_at: None,
        exit_code: None,
        crash_reason: None,
        devices: vec![DeviceId("GPU-1".into())],
    }
}

fn node_status(failures: ReconcileFailures, runtime_versions: RuntimeVersions) -> Entity {
    NodeReportedStatus::from(LogicalNodeReportedStatus {
        node_id: 1,
        node_version: PositiveU32(3),
        missing_accounts: vec![AccountName("deploy".into())],
        failures,
        proxy: Some(ProxyStatus {
            version: SoftwareVersion("v0.0.666".into()),
            preparer: Some(PreparerStatus {
                artifact: Some(ImageReference("img".into())),
                inputs: InputsStatus::Ready,
                image: Some(ImageStatus::Ready),
            }),
            runner: Some(runner()),
        }),
        runtime_versions,
        nvidia_driver_version: None,
        nvidia_container_toolkit_version: None,
    })
    .into()
}

fn every_failure() -> Entity {
    let failures = ReconcileFailures {
        release: Some(ReleaseFailure::Unknown),
        proxy: Some(ProxyFailure::Crashed),
        profile_ssh: Some(ProfileSshFailure::Unknown),
        profile_sudo: Some(ProfileSudoFailure::Unknown),
        dependencies: Some(DependenciesFailure::Unknown),
    };
    let runtimes = RuntimeVersions {
        containerd: version("2.3.7"),
        runc: version("1.5.3"),
    };
    node_status(failures, runtimes)
}

fn one_failure() -> Entity {
    let failures = ReconcileFailures {
        proxy: Some(ProxyFailure::ImageFailed),
        ..ReconcileFailures::default()
    };
    let runtimes = RuntimeVersions {
        containerd: version("2.3.7"),
        runc: None,
    };
    node_status(failures, runtimes)
}

fn no_failure() -> Entity {
    node_status(ReconcileFailures::default(), RuntimeVersions::default())
}

fn instance_status() -> Entity {
    InstanceStatus::from(LogicalInstanceStatus {
        instance_id: 9,
        updated_at: 1000,
        preparer: None,
        runner: Some(runner()),
    })
    .into()
}

fn attempt(reason: AcmeFailureReason) -> Entity {
    AcmeIssuanceAttempt {
        id: 4,
        hostname: Hostname("a.example.com".into()),
        attempt: PositiveU32(1),
        method: AcmeChallenge::Http01,
        initiator: 1,
        answering_nodes: vec![1],
        state: AcmeIssuanceState::Failed,
        challenge: None,
        certificate: None,
        failure: Some(AcmeIssuanceFailure {
            reason,
            retry_after: 5000,
        }),
        ready_reports: vec![],
    }
    .into()
}

fn old_texts(texts: &[&str]) -> Vec<u8> {
    let mut list = vec![];
    for text in texts {
        datamodel::codec::put_len_prefixed(&mut list, text.as_bytes());
    }
    list
}

/// The payload of a status as v0.0.666 wrote it: the failures as a list of
/// a part and a text, the runtimes as a line and the diagnostics of the
/// runner of the proxy.
fn old_status(
    new: &[u8],
    failures: &[(u64, &str)],
    runtimes: &str,
    diagnostics: &[&str],
) -> Vec<u8> {
    use datamodel::codec::{put_len_field, put_len_prefixed, put_varint_field};
    let mut old = new.to_vec();
    if !failures.is_empty() {
        let mut list = vec![];
        for (part, text) in failures {
            let mut item = vec![];
            put_varint_field(&mut item, 1, *part);
            put_len_field(&mut item, 2, text.as_bytes());
            put_len_prefixed(&mut list, &item);
        }
        old = with_field(&old, &[2, 4], &list);
    }
    if !runtimes.is_empty() {
        old = with_field(&old, &[2, 6], runtimes.as_bytes());
    }
    if !diagnostics.is_empty() {
        old = with_field(&old, &[2, 5, 3, 6], &old_texts(diagnostics));
    }
    old
}

fn old_instance_status(new: &[u8], diagnostics: &[&str]) -> Vec<u8> {
    with_field(new, &[2, 4, 6], &old_texts(diagnostics))
}

fn old_attempt(new: &[u8], reason: &str) -> Vec<u8> {
    use datamodel::codec::{put_len_field, put_varint_field, zigzag};
    let mut failure = vec![];
    put_len_field(&mut failure, 1, reason.as_bytes());
    put_varint_field(&mut failure, 2, zigzag(5000));
    with_field(new, &[10], &failure)
}

/// The payload after every step of its entity type whose field it holds.
fn stepped(entity_type: EntityType, old: &[u8]) -> Result<Vec<u8>, Miss> {
    let mut payload = old.to_vec();
    let steps = crate::steps::STEPS.iter();
    for step in steps.filter(|step| step.entity_type == entity_type as u32) {
        match field::replace(&payload, step.path, &step.leaf) {
            Ok(new) => payload = new,
            Err(Miss::Absent) => {}
            Err(miss) => return Err(miss),
        }
    }
    Ok(payload)
}

#[test]
fn the_steps_read_the_payloads_of_the_release_before_them() {
    use EntityType::{AcmeIssuanceAttempt, InstanceStatus, NodeReportedStatus};
    let statuses = [
        (
            every_failure(),
            STATUS_OF_EVERY_FAILURE,
            EVERY_FAILURE,
            "containerd 2.3.7, runc 1.5.3",
            &["route"][..],
        ),
        (
            one_failure(),
            STATUS_OF_ONE_FAILURE,
            IMAGE_FAILURE,
            "containerd 2.3.7",
            &[],
        ),
        (no_failure(), STATUS_OF_NO_FAILURE, &[], "", &[]),
    ];
    for (new, written, failures, runtimes, diagnostics) in statuses {
        let old = bytes_of(written);
        assert_eq!(
            old_status(&new.encoded(), failures, runtimes, diagnostics),
            old
        );
        assert_eq!(stepped(NodeReportedStatus, &old), Ok(new.encoded()));
    }
    assert_eq!(bytes_of(STATUS_OF_NO_FAILURE), no_failure().encoded());

    let (new, old) = (instance_status().encoded(), bytes_of(INSTANCE_STATUS));
    assert_eq!(old_instance_status(&new, &["a", "b"]), old);
    assert_eq!(stepped(InstanceStatus, &old), Ok(new));

    let new = attempt(AcmeFailureReason::DeadlineExceeded).encoded();
    let old = bytes_of(FAILED_ATTEMPT);
    assert_eq!(old_attempt(&new, "the attempt passed its deadline"), old);
    assert_eq!(stepped(AcmeIssuanceAttempt, &old), Ok(new));
}

#[test]
fn a_text_of_a_failure_is_the_value_of_its_whole_text_or_unknown() {
    use AcmeFailureReason::*;
    let texts = [
        ("no route claims the hostname", HostnameUnclaimed),
        (
            "the challenge method or publisher changed",
            PublisherChanged,
        ),
        (
            "the routes of the hostname state another method",
            PublisherChanged,
        ),
        ("the attempt passed its deadline", DeadlineExceeded),
        ("the initiator disconnected", InitiatorDisconnected),
        ("the initiator holds no order for this attempt", OrderLost),
        ("the attempt passed its deadline.", Unknown),
        ("urn:ietf:params:acme:error:rateLimited", Unknown),
    ];
    let step = &crate::steps::STEPS[5];
    assert_eq!(step.name, "acme-failure-reason");
    for (text, reason) in texts {
        let old = old_attempt(&attempt(Unknown).encoded(), text);
        assert_eq!(
            field::replace(&old, step.path, &step.leaf),
            Ok(attempt(reason).encoded()),
            "{text}"
        );
        let failure = Entity::decode(EntityType::AcmeIssuanceAttempt as u32, &old).is_err();
        assert!(failure, "{text}");
        let unknown = step.unknown.unwrap();
        assert_eq!(unknown(&old_attempt(&[], text)[2..]), reason == Unknown);
    }
    let new = attempt(OrderRefused).encoded();
    assert_eq!(
        field::replace(&new, step.path, &step.leaf),
        Err(Miss::Form("not a failure with the text of its reason"))
    );

    let step = &crate::steps::STEPS[1];
    assert_eq!(step.name, "node-status-failures");
    let failures = |proxy| ReconcileFailures {
        proxy: Some(proxy),
        ..ReconcileFailures::default()
    };
    let none = RuntimeVersions::default;
    for (text, proxy) in [
        ("the proxy crashed", ProxyFailure::Crashed),
        (
            "the image of the proxy could not be prepared",
            ProxyFailure::ImageFailed,
        ),
        ("the proxy crashed: exit status 2", ProxyFailure::Unknown),
        ("", ProxyFailure::Unknown),
    ] {
        let new = node_status(failures(proxy), none()).encoded();
        let old = old_status(&new, &[(2, text)], "", &[]);
        assert_eq!(
            field::replace(&old, step.path, &step.leaf),
            Ok(new),
            "{text}"
        );
    }
    let new = every_failure().encoded();
    let twice = old_status(&new, &[(1, "a"), (1, "b")], "", &[]);
    assert_eq!(
        field::replace(&twice, step.path, &step.leaf),
        Err(Miss::Form("two failures of one part"))
    );
    let other = old_status(&new, &[(6, "a")], "", &[]);
    assert_eq!(
        field::replace(&other, step.path, &step.leaf),
        Err(Miss::Form("a failure of no part of a node"))
    );
    assert_eq!(
        field::replace(&new, step.path, &step.leaf),
        Err(Miss::Form("not a list of failures of a part and a text"))
    );
}

#[test]
fn a_line_of_runtimes_is_the_version_of_each_or_no_line_of_the_old_form() {
    let step = &crate::steps::STEPS[2];
    assert_eq!(step.name, "node-status-runtime-versions");
    let record = |containerd: Option<&str>, runc: Option<&str>| {
        let runtimes = RuntimeVersions {
            containerd: containerd.and_then(version),
            runc: runc.and_then(version),
        };
        node_status(ReconcileFailures::default(), runtimes).encoded()
    };
    let new = record(Some("2.3.7"), Some("1.5.3"));
    let stepped = |line: &str| {
        let old = old_status(&new, &[], line, &[]);
        field::replace(&old, step.path, &step.leaf)
    };
    assert_eq!(stepped("containerd 2.3.7, runc 1.5.3"), Ok(new.clone()));
    assert_eq!(stepped("containerd 2.3.7"), Ok(record(Some("2.3.7"), None)));
    assert_eq!(stepped("runc 1.5.3"), Ok(record(None, Some("1.5.3"))));
    let line = || Miss::Form("not the line of the versions of containerd and runc");
    for old in [
        "runc 1.5.3, containerd 2.3.7",
        "containerd 2.3.7, runc 1.5.3, crun 1.0",
        "containerd",
        "2.3.7",
    ] {
        assert_eq!(stepped(old), Err(line()), "{old}");
    }
    let outside = || Miss::Form("a version outside the form of a software version");
    for old in [
        "containerd 2.3/7",
        "containerd ",
        "runc  1.5.3",
        "containerd 2.3.7,runc 1.5.3",
    ] {
        assert_eq!(stepped(old), Err(outside()), "{old}");
    }
    assert_eq!(field::replace(&new, step.path, &step.leaf), Err(line()));
}

/// A node states three statuses, the second of one failure and the third
/// of none, the status of an instance twice, and an attempt fails twice,
/// the second time with the error of a CA.
fn statuses() -> Streams {
    let found = vec![
        Change::Create(control(1, WriteTrust::TrustedPrimary)),
        Change::Create(node(1, NodeLifecycleStatus::MemberActive, [1; 32])),
    ];
    let by_node = |operation, changes| event(AuthorKind::Node, 1, operation, changes);
    let update = |entity, version| Change::Update { entity, version };
    let failed = attempt(AcmeFailureReason::DeadlineExceeded);
    vec![
        (
            1,
            vec![event(AuthorKind::RootKey, 0, APPLY_CONTROL, found)],
            vec![],
        ),
        (
            1,
            vec![by_node(ACME_ATTEMPT_REPORT, vec![Change::Create(failed)])],
            vec![
                by_node(NODE_STATUS, vec![Change::Create(every_failure())]),
                by_node(INSTANCE_STATUSES, vec![Change::Create(instance_status())]),
            ],
        ),
        (
            1,
            vec![by_node(
                ACME_ATTEMPT_REPORT,
                vec![update(attempt(AcmeFailureReason::Unknown), 2)],
            )],
            vec![
                by_node(NODE_STATUS, vec![update(one_failure(), 2)]),
                by_node(INSTANCE_STATUSES, vec![update(instance_status(), 2)]),
            ],
        ),
        (
            1,
            vec![],
            vec![by_node(NODE_STATUS, vec![update(no_failure(), 3)])],
        ),
    ]
}

/// The payloads of `statuses` as v0.0.666 wrote them. `line` gives the
/// line of the runtimes of the second status.
fn old_statuses(line: &'static str) -> impl Fn(u64, u32, &mut Vec<u8>) {
    move |seq, entity_type, payload| {
        *payload = match (EntityType::from_tag(entity_type).unwrap(), seq) {
            (EntityType::Node, _) => {
                field::replace(payload, &[3, 4, 3], &|key| Ok(Some(base64(seq, key)))).unwrap()
            }
            (EntityType::NodeReportedStatus, 2) => old_status(
                payload,
                EVERY_FAILURE,
                "containerd 2.3.7, runc 1.5.3",
                &["route"],
            ),
            (EntityType::NodeReportedStatus, 3) => old_status(payload, IMAGE_FAILURE, line, &[]),
            (EntityType::InstanceStatus, 2) => old_instance_status(payload, &["a", "b"]),
            (EntityType::AcmeIssuanceAttempt, 2) => {
                old_attempt(payload, "the attempt passed its deadline")
            }
            (EntityType::AcmeIssuanceAttempt, 3) => old_attempt(
                payload,
                "429 urn:ietf:params:acme:error:rateLimited: too many certificates",
            ),
            _ => return,
        };
    }
}

#[test]
fn the_statuses_of_the_release_before_become_what_the_current_engine_writes() {
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let tenant = write_old_streams(&old, &statuses(), &old_statuses("containerd 2.3.7"));
    let (expected, state_expected) = current_streams(&statuses(), dir.path());
    let plans = crate::plan::dry_run(&old, None).unwrap();
    assert_eq!(
        format!("{}", plans[0]),
        format!(
            "tenant {}
  4 blocks of 8 writes
  0 split writes rejoined
  control epochs: 1 (trusted primary)
  signatures: 0 of blocks, 0 of events, 1 of control records
  block format: 4 -> 5
  requests: 7 nonces, 0 author times changed, 0 link registrations
  public origin: unset (0 settings records, 0 passkey records)
  lifecycle-status: 0 records
  cluster-admin-custody-rotate: 0 templates
  remove-passwords: 0 hashes discarded, 0 writes and 0 empty blocks omitted
  step node-wg-public-key-bytes: to apply
    1 payloads in the old form, 0 in the new form, 0 without the field
  step node-status-failures: to apply
    2 payloads in the old form, 0 in the new form, 1 without the field
    1 payloads hold a text of no value of the new form, stated as Unknown
    stated as Unknown: entity 1: 1 payload in block 2
  step node-status-runtime-versions: to apply
    2 payloads in the old form, 0 in the new form, 1 without the field
  step node-status-proxy-network-diagnostics: to apply
    1 payloads in the old form, 0 in the new form, 2 without the field
  step instance-status-network-diagnostics: to apply
    1 payloads in the old form, 0 in the new form, 1 without the field
  step acme-failure-reason: to apply
    2 payloads in the old form, 0 in the new form, 0 without the field
    1 payloads hold a text of no value of the new form, stated as Unknown
    stated as Unknown: entity 4: 1 payload in block 3
  step node-invite-key-remove-ca: applied
    0 payloads in the old form, 0 in the new form, 0 without the field
",
            crate::plan::hex(&tenant)
        )
    );

    let rewrites = convert(&old, &out, None).unwrap().unwrap();
    assert_eq!(rewrites[0].plan.pending().len(), 6);
    assert_eq!(blocks_of(&out, tenant), expected);
    assert_eq!(
        Some(&rewrites[0].new_head),
        state_expected.block_reference().as_ref()
    );
    let written = Engine::open(state(&out, &tenant), page()).unwrap();
    let status = written.latest::<NodeReportedStatus>(1).unwrap().unwrap();
    assert_eq!(Entity::from(status.value.unwrap()), no_failure());
    let failed = written.latest::<AcmeIssuanceAttempt>(4).unwrap().unwrap();
    assert_eq!(
        failed.value.unwrap().failure.unwrap().reason,
        AcmeFailureReason::Unknown
    );
    drop(written);

    let again = crate::plan::dry_run(&out, None).unwrap();
    assert!(again[0].pending().is_empty() && again[0].refusals().is_empty());
    let counts = |plan: &crate::Plan| -> Vec<(u64, u64)> {
        let steps = plan.steps.iter();
        steps.map(|step| (step.old, step.new)).collect()
    };
    assert_eq!(
        counts(&again[0]),
        [(0, 1), (0, 2), (0, 2), (0, 0), (0, 0), (0, 2), (0, 0)]
    );
    assert!(
        convert(&out, &dir.path().join("again"), None)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_status_in_neither_form_is_refused_by_block_and_node_and_not_printed() {
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    write_old_streams(
        &old,
        &statuses(),
        &old_statuses("containerd two, runc one!"),
    );
    let plans = crate::plan::dry_run(&old, None).unwrap();
    let text = format!("{}", plans[0]);
    assert!(text.contains(
        "refused: node-status-runtime-versions: entity 1: 1 payload in block 3 (a version outside the form of a software version)"
    ));
    assert!(!text.contains("one!"));
    assert_eq!(plans[0].refusals().len(), 1);
    assert!(convert(&old, &out, None).is_err());
    assert!(!out.exists());
}

#[test]
fn statuses_of_both_forms_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (old, out) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let written = old_statuses("containerd 2.3.7");
    write_old_streams(&old, &statuses(), &|seq, entity_type, payload| {
        if seq == 2 || entity_type == EntityType::Node as u32 {
            written(seq, entity_type, payload);
        }
    });
    let plans = crate::plan::dry_run(&old, None).unwrap();
    assert_eq!(
        plans[0].refusals(),
        [
            "node-status-failures: 1 payloads are in the old form and 1 in the new form",
            "node-status-runtime-versions: 1 payloads are in the old form and 1 in the new form",
            "acme-failure-reason: 1 payloads are in the old form and 1 in the new form",
        ]
    );
    assert!(convert(&old, &out, None).is_err());
    assert!(!out.exists());
}

fn legacy_founder(seq: u64, ty: u32, payload: &mut Vec<u8>) {
    if ty == EntityType::RootKey as u32 {
        // Format 4 recorded revoked_at in tag 5 and omitted it for active roots.
        let root = RootKey::decode(payload).unwrap();
        payload.clear();
        codec::put_varint_field(payload, 1, root.id);
        codec::put_len_field(payload, 2, &root.kdf_salt.0);
        codec::put_len_field(payload, 3, &root.recovery_public_key.encoded());
        codec::put_varint_field(payload, 4, root.smk_recovery as u64);
        if root.status == RootKeyStatus::Revoked {
            codec::put_varint_field(payload, 5, codec::zigzag(seq as i64 * 1000));
        }
        codec::put_len_field(payload, 6, &root.signing_public_key);
    } else {
        legacy_auth(seq, ty, payload);
    }
}

#[test]
fn a_legacy_rotation_is_refused_before_opening_credentials_or_creating_output() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("old");
    std::fs::create_dir(&source).unwrap();
    let out = dir.path().join("new");
    let absent = dir.path().join("unread");
    let mut blocks = history();
    let mut root = RootKey {
        id: 1,
        kdf_salt: NonEmptyBytes(vec![1; 16]),
        recovery_public_key: WrapKey {
            scheme: RecoveryScheme::HpkeX25519,
            public_key: NonEmptyBytes(vec![2; 32]),
        },
        smk_recovery: SmkRecovery::Symmetric,
        status: RootKeyStatus::Active,
        signing_public_key: [3; 32],
    };
    blocks[0].1.push(event(
        AuthorKind::RootKey,
        0,
        datamodel::operation_id::system::BOOTSTRAP_ACCESS,
        vec![Change::Create(root.clone().into())],
    ));
    let next = RootKey {
        id: 2,
        signing_public_key: [4; 32],
        ..root.clone()
    };
    root.status = RootKeyStatus::Revoked;
    blocks[2].1.push(event(
        AuthorKind::User,
        1,
        datamodel::operation_id::client::ROTATE_ROOT_KEY,
        vec![
            Change::Update {
                entity: root.into(),
                version: 2,
            },
            Change::Create(next.into()),
        ],
    ));
    write_old_streams(&source, &core_alone(&blocks), &legacy_founder);
    let plans = crate::dry_run(&source, None, &absent).unwrap();
    let why = plans[0].refusals();
    assert_eq!(why.len(), 1);
    assert!(why[0].contains("block 3: legacy root rotation"));
    assert_eq!(
        crate::run(&source, &out, None, &absent)
            .unwrap_err()
            .to_string(),
        why[0]
    );
    assert!(!out.exists());
}

#[test]
fn upgrade_binds_the_sealed_ca_without_changing_the_genesis_or_machine_slots() {
    use application::pki;
    use auth::vault::Master;
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("old");
    let out = dir.path().join("new");
    let root = dir.path().join("founder");
    fs::create_dir(&source).unwrap();
    let master = Master::generate(PositiveU32(1), CustodySuite::Standard).unwrap();
    let ca = pki::Authority::generate("internal", 1000).unwrap();
    let pin = pki::fingerprint(&ca.certificate).unwrap();
    let mut blocks = settings_history(ClusterSettingsArchive::ArchiveOff(ArchiveOff {}));
    blocks.truncate(2);
    let mutations = &mut blocks[0].1[0].mutations;
    let mut genesis = ControlRecord::decode(mutations[0].body.payload.as_ref().unwrap()).unwrap();
    genesis.statement.leader.signing_public_key = master.signing_public_key();
    let code = auth::credentials::Credential(b"test-founder".to_vec());
    let founding = Master::derive_root(1, &code).unwrap();
    let ControlStatementParent::ControlGenesis(parent) = &mut genesis.statement.parent else {
        unreachable!()
    };
    parent.root_commitment = founding.root.initial_commitment();
    let tenant = genesis.statement.digest();
    mutations[0].body.payload = Some(genesis.encoded());
    let mut node = Node::decode(mutations[1].body.payload.as_ref().unwrap()).unwrap();
    node.unredacted.signing_public_key = master.signing_public_key();
    mutations[1].body.payload = Some(node.encoded());
    let copies = founding.wrap(&master, tenant).unwrap();
    let mut initial = vec![Change::Create(copies.root.clone().into())];
    for (i, mut slot) in copies.slots.iter().cloned().enumerate() {
        slot.unredacted.id = i as u64 + 1;
        initial.push(Change::Create(slot.into()));
    }
    blocks[0].1.push(event(
        AuthorKind::RootKey,
        0,
        datamodel::operation_id::system::BOOTSTRAP_ACCESS,
        initial,
    ));
    let mut changes = vec![Change::Create(
        Secret::from(LogicalSecret {
            id: 1,
            key: FileName("internal.cluster.ca.cert".into()),
            directory_id: None,
            space_id: None,
            sealed: master.seal(1, &ca.certificate),
            value: None,
        })
        .into(),
    )];
    for (i, mut slot) in master
        .machine_slots(tenant, 1)
        .unwrap()
        .into_iter()
        .enumerate()
    {
        slot.unredacted.id = (copies.slots.len() + i + 1) as u64;
        changes.push(Change::Create(slot.into()));
    }
    blocks.push((
        1,
        vec![event(
            AuthorKind::Node,
            1,
            datamodel::operation_id::system::BOOTSTRAP_CLUSTER,
            changes,
        )],
    ));
    assert_eq!(
        write_old_streams(&source, &core_alone(&blocks), &|seq, ty, payload| {
            // The Rust importer preserved an unsigned TrustedPrimary genesis.
            if ty == EntityType::ControlRecord as u32 {
                *payload = genesis.encoded();
            } else {
                legacy_founder(seq, ty, payload);
            }
        }),
        tenant
    );
    fs::write(source.join("master.key"), master.local_file().0.as_slice()).unwrap();
    fs::write(&root, "wrong").unwrap();
    assert!(
        crate::dry_run(&source, None, &root)
            .unwrap_err()
            .to_string()
            .contains("control key")
    );
    fs::write(&root, "test-founder\n").unwrap();
    // A valid control credential alone cannot certify a damaged recovery slot.
    let damaged = dir.path().join("damaged");
    fs::create_dir(&damaged).unwrap();
    fs::copy(source.join("master.key"), damaged.join("master.key")).unwrap();
    write_old_streams(&damaged, &core_alone(&blocks), &|seq, ty, payload| {
        legacy_founder(seq, ty, payload);
        if ty == EntityType::SecretKeyslot as u32 {
            let mut slot = SecretKeyslot::decode(payload).unwrap();
            use datamodel::partitions::redacted::SecretKeyslotRecipient;
            if let SecretKeyslotRecipient::Recovery(owner) = &mut slot.redacted.recipient
                && let RecoveryWrap::SymmetricWrap(wrap) = &mut owner.wrap
            {
                wrap.ciphertext.0[0] ^= 1;
                *payload = slot.encoded();
            }
        }
    });
    assert!(
        crate::dry_run(&damaged, None, &root)
            .unwrap_err()
            .to_string()
            .contains("recovery inventory")
    );
    let plans = crate::dry_run(&source, None, &root).unwrap();
    assert_eq!(plans[0].cluster_ca_fingerprint, Some(pin));
    assert!(!out.exists());
    crate::run(&source, &out, None, &root).unwrap().unwrap();
    let blocks = blocks_of(&out, tenant);
    assert_eq!(blocks.len(), 4);
    assert_eq!(blocks[3].epoch, 2);
    let engine = Engine::open(state(&out, &tenant), page()).unwrap();
    let chain = engine.records::<ControlRecord>().unwrap();
    assert_eq!(chain[0], genesis);
    assert_eq!(engine.root_records().unwrap(), [copies.root]);
    assert_eq!(
        datamodel::control::verify_chain(&tenant, &chain, auth::vault::valid_signature).unwrap(),
        pin
    );
    assert!(
        datamodel::control::verify_chain(&tenant, &chain[..1], auth::vault::valid_signature)
            .is_err()
    );
    // An existing projection subscriber has already saved genesis. Its
    // first snapshot after the upgrade must carry the authentic CA binding.
    use datamodel::protocols::SubscriptionMode::Projection;
    let subscriber = node_of(&dir.path().join("subscriber"));
    let receive = |records: &[ControlRecord]| {
        worker::receive(
            &subscriber,
            2,
            Projection,
            4,
            vec![snapshot(records, 4, None)],
        )
    };
    receive(&chain[..1]).unwrap();
    let member = subscriber.data.join("member");
    fs::create_dir(&member).unwrap();
    fs::write(member.join("ca.pem"), &ca.certificate).unwrap();
    assert!(receive(&chain[..1]).is_err());
    let mut tampered = chain.clone();
    tampered[1].signatures[0].signature.0[0] ^= 1;
    assert!(receive(&tampered).is_err());
    receive(&chain).unwrap();
    assert!(receive(&chain[..1]).is_err());
    Master::from_machine(
        tenant,
        master.suite,
        1,
        &master.local_file(),
        &engine.records::<SecretKeyslot>().unwrap(),
    )
    .unwrap();
    assert!(
        crate::run(&out, &dir.path().join("again"), None, &root)
            .unwrap()
            .is_none()
    );
}
