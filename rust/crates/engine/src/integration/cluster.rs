//! A founded cluster for the tests of the engine: block 1 holds the founding
//! decision, the nodes it admits and the first guard version.
use super::*;
use crate::control::ControlInput;
use ::control::{Decision, Founding, Verified};
use datamodel::{
    control::{
        BlockReference, ControlChanges, ControlMutationBody, ControlPrincipal, ControlSignature,
        CustodyEntitlementSelectors, EntityVersion, SignatureRole, SignatureScheme, SigningKey,
        VerificationLevel, VerificationPolicy, WrappingKey, WrappingRecipient, WrappingScheme,
        WriteTrust,
    },
    protocols::ProposedWrite,
    wire::CoreEvent,
};
use ring::signature::{Ed25519KeyPair, KeyPair};

pub(super) struct Signer {
    pub id: u32,
    pub key: Ed25519KeyPair,
}

pub(super) struct Cluster {
    pub file: File,
    pub engine: Engine,
    /// Signs each seal with the key of the leader that founded the cluster.
    pub log: Log,
    /// The root signers, principals `1..=n`.
    pub signers: Vec<Signer>,
    /// The key of node 1.
    pub leader: Ed25519KeyPair,
}

pub(super) fn pair(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}

pub(super) fn signing_key(pair: &Ed25519KeyPair) -> SigningKey {
    SigningKey {
        scheme: SignatureScheme::Ed25519,
        public_key: pair.public_key().as_ref().to_vec(),
    }
}

pub(super) fn node_key(pair: &Ed25519KeyPair) -> NodeSigningKey {
    NodeSigningKey::ed25519(pair.public_key().as_ref())
}

pub(super) fn policy(write_trust: WriteTrust) -> VerificationPolicy {
    VerificationPolicy {
        write_trust,
        leader_projections: true,
        worker_minimum: VerificationLevel::Entities,
    }
}

/// Signers `1..=keys.len()`, recipient 1 (custody) and 2 (guard) with fixed
/// keys that no test opens.
pub(super) fn bundle(keys: &[&Ed25519KeyPair], threshold: u64) -> RootBundle {
    let recipient = |id, scheme, public_key| WrappingRecipient {
        id,
        wrapping_key: WrappingKey { scheme, public_key },
    };
    RootBundle {
        signers: (1..)
            .zip(keys)
            .map(|(id, key)| ControlPrincipal {
                id,
                keys: datamodel::control::ParticipantKeys::signing(signing_key(key)),
            })
            .collect(),
        threshold,
        custody: recipient(1, WrappingScheme::HpkeX25519, vec![7; 32]),
        guard: recipient(2, WrappingScheme::MlKem768X25519, vec![8; 1216]),
    }
}

/// A founding with no standby and no entitlement of the leader. A test
/// adds them to the fields.
pub(super) fn founding(bundle: RootBundle, leader: &Ed25519KeyPair, trust: WriteTrust) -> Founding {
    Founding {
        bundle,
        leader: datamodel::control::ParticipantKeys::member(signing_key(leader), [1; 32]),
        standbys: vec![],
        leader_entitlement: None,
        verification: policy(trust),
        nonce: [3; 32],
    }
}

/// The record that a founding or a decision admits for a key. A seed gives
/// the node its name, its address and its other keys. `worker` gives it the
/// containers capability.
pub(super) fn participant(seed: u8) -> datamodel::control::ParticipantKeys {
    datamodel::control::ParticipantKeys::member(signing_key(&pair(seed)), [seed; 32])
}

pub(super) fn member_node(key: &Ed25519KeyPair, seed: u8, worker: bool) -> Node {
    Node::from(LogicalNode {
        signing_key: node_key(key),
        id: 0,
        status: NodeLifecycleStatus::MemberActive,
        operator: NodeOperator {
            name: Label(format!("node-{seed}")),
            enrolled_time: Some(0),
        },
        reported: NodeReported {
            tls_key_fingerprint: [seed; 32],
            underlay_address: NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
                octets: [10, 0, 0, seed],
            }),
            wg_public_key: [seed.wrapping_add(100); 32],
            host_addresses: vec![],
            architecture: None,
            capacity: None,
            release: None,
        },
        invite: None,
        enrollment_signature: None,
        release: None,
        profile: None,
        capabilities: NodeCapabilities::of(worker),
    })
}

/// The record of node 1 for a leader key; `worker` gives it the containers
/// capability.
pub(super) fn leader_node(key: &Ed25519KeyPair, worker: bool) -> Node {
    let mut node = member_node(key, 1, worker);
    node.unredacted.id = 1;
    node.unredacted.operator.name = Label("primary".into());
    node.unredacted.reported.underlay_address =
        NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
            octets: [127, 0, 0, 1],
        });
    node.unredacted.reported.wg_public_key = [7; 32];
    node
}

/// The first guard version and its copy for the guard recipient of a
/// founding, as block 1 holds them. No test opens the copy.
pub(super) fn first_guard(founding: &Founding) -> Vec<Entity> {
    let guard = GuardKey {
        id: 1,
        version: crate::custody::FIRST_GUARD_VERSION,
        commitment: Some([6; 32]),
    };
    let copy = GuardKeyRecovery::from(LogicalGuardKeyRecovery {
        id: 1,
        guard_key_id: 1,
        recipient: WrappingKeyRef {
            recipient_id: founding.bundle.guard.id,
            version: EntityVersion(1),
        },
        wrap: SealedCopy {
            encapsulation: NonEmptyBytes(vec![1; 32]),
            nonce: NonEmptyBytes(vec![2; 12]),
            ciphertext: NonEmptyBytes(vec![3; 48]),
        },
    });
    vec![guard.into(), copy.into()]
}

pub(super) fn no_input() -> ControlInput {
    ControlInput {
        nodes: vec![],
        leader: None,
    }
}

/// The log of a cluster, which seals with the key of its leader.
pub(super) fn signed_log(founding: &Founding, leader: Ed25519KeyPair) -> Log {
    let founded = ::control::genesis(&founding.changes(), &[]).unwrap();
    Log {
        signer: Some((founded.cluster_id, leader)),
        ..Default::default()
    }
}

/// The state file of a cluster that nothing has founded yet.
pub(super) fn blank(name: &str) -> (File, Engine) {
    let path = std::env::temp_dir().join(format!("engine-{}-{name}.mat", std::process::id()));
    let engine = Engine::create(&path, PageSize::new(16384).unwrap()).unwrap();
    (File(path), engine)
}

/// Found the cluster of a fresh engine on node 1, in the block it builds:
/// the founding decision with the nodes it admits, then the first guard
/// version. `fixture_unsigned` is set.
pub(super) fn found_engine(
    engine: &mut Engine,
    founding: &Founding,
    nodes: Vec<Node>,
) -> Result<()> {
    engine.fixture_unsigned = true;
    engine.start_primary(1, 1, 0)?;
    let write = ControlWrite {
        changes: founding.changes(),
        signatures: vec![],
    };
    let input = ControlInput {
        nodes,
        leader: None,
    };
    engine.apply_control(0, 1, write, input)?;
    engine.bootstrap_access(0, first_guard(founding))
}

/// Found a cluster on node 1: block 1 holds the founding decision with the
/// nodes it admits and the first guard version. The state is synced, so a
/// reopened engine starts at block 1. `fixture_unsigned` is set.
pub(super) fn found_in(
    name: &str,
    founding: &Founding,
    nodes: Vec<Node>,
    log: &mut Log,
) -> (File, Engine) {
    let (file, mut engine) = blank(name);
    found_engine(&mut engine, founding, nodes).unwrap();
    engine.commit(log).unwrap().unwrap();
    engine.sync().unwrap();
    (file, engine)
}

/// Found a cluster from a bundle under `TrustedLeader`: block 1 holds the
/// founding decision and the leader's node.
pub(super) fn found(name: &str, founding: &Founding, leader: Node) -> (File, Engine) {
    found_in(name, founding, vec![leader], &mut Log::default())
}

/// Found a cluster with the keys of its root signers and of its leader, by
/// seed. `nodes` are the records of the leader and of each standby.
pub(super) fn found_cluster(
    name: &str,
    signers: &[u8],
    founding: &Founding,
    leader: u8,
    nodes: Vec<Node>,
) -> Cluster {
    let mut log = signed_log(founding, pair(leader));
    let (file, engine) = found_in(name, founding, nodes, &mut log);
    Cluster {
        file,
        engine,
        log,
        signers: (1..)
            .zip(signers)
            .map(|(id, seed)| Signer {
                id,
                key: pair(*seed),
            })
            .collect(),
        leader: pair(leader),
    }
}

/// One signer `pair(200)`, threshold 1, `TrustedLeader`, leader `pair(1)`
/// on node 1 as a worker and as the custodian of every space and of the
/// ingress scope, `fixture_unsigned` set.
pub(super) fn default_cluster(name: &str) -> Cluster {
    trusting(name, WriteTrust::TrustedLeader)
}

/// The founding of the default cluster under a write trust.
pub(super) fn default_founding(trust: WriteTrust) -> Founding {
    founding(bundle(&[&pair(200)], 1), &pair(1), trust)
}

/// The default founding with its leader as the custodian of every space
/// and of the ingress scope, as a cluster of one node founds.
pub(super) fn custodian_founding(trust: WriteTrust) -> Founding {
    let mut founding = default_founding(trust);
    founding.leader_entitlement = Some(vec![
        CustodyEntitlementSelectors::AllSpaces(datamodel::control::AllSpaces {}),
        CustodyEntitlementSelectors::ExactScope(datamodel::control::ExactScope {
            scope: datamodel::custody::Scope::Ingress.into(),
        }),
    ]);
    founding
}

/// The default cluster under a write trust.
pub(super) fn trusting(name: &str, trust: WriteTrust) -> Cluster {
    let leader = leader_node(&pair(1), true);
    found_cluster(name, &[200], &custodian_founding(trust), 1, vec![leader])
}

/// Sign a decision: the write for `changes` on `control`, signed by
/// `signers` in `role`. Changes that the laws refuse are signed over a zero
/// head, so that accepting them reports the law.
pub(super) fn sign(
    control: &Verified,
    changes: ControlChanges,
    signers: &[&Signer],
    role: SignatureRole,
) -> ControlWrite {
    let head = ::control::prepare(control, &changes).map_or([0; 32], |c| c.control_head);
    let signatures = signers
        .iter()
        .map(|signer| ControlSignature {
            principal_id: signer.id,
            role,
            signature: signer.key.sign(&head).as_ref().try_into().unwrap(),
        })
        .collect();
    ControlWrite {
        changes,
        signatures,
    }
}

/// The changes of a decision on the committed control state.
pub(super) fn changes(engine: &Engine, edit: impl FnOnce(&mut Decision<'_>)) -> ControlChanges {
    let mut decision = Decision::new(&engine.control().expect("a founded cluster").state);
    edit(&mut decision);
    decision.finish()
}

/// The changes of a decision that opens an epoch, with another
/// `resume_from`.
pub(super) fn resuming(mut changes: ControlChanges, block: BlockReference) -> ControlChanges {
    let leader = changes
        .mutations
        .iter_mut()
        .find_map(|m| match &mut m.body {
            Some(ControlMutationBody::LeaderAssignment(leader)) => Some(leader),
            _ => None,
        });
    leader.expect("an update of the leader").resume_from = Some(block);
    changes
}

/// Build a decision and sign it as root with every signer of the cluster.
pub(super) fn propose(cluster: &Cluster, edit: impl FnOnce(&mut Decision<'_>)) -> ControlWrite {
    let signers: Vec<_> = cluster.signers.iter().collect();
    sign(
        cluster.engine.control().expect("a founded cluster"),
        changes(&cluster.engine, edit),
        &signers,
        SignatureRole::Root,
    )
}

/// Build, sign as root, apply and commit one decision.
pub(super) fn decide(
    cluster: &mut Cluster,
    now: i64,
    edit: impl FnOnce(&mut Decision<'_>),
    input: ControlInput,
) -> Result<Block> {
    let write = propose(cluster, edit);
    let control_seq = cluster.engine.control().unwrap().control_seq + 1;
    cluster
        .engine
        .apply_control(now, control_seq, write, input)?;
    let block = cluster.engine.commit(&mut cluster.log)?;
    Ok(block.expect("a decision is a write"))
}

/// Enrol `node` through an invite of one use and accept it as a member
/// under the name it was given, in one block. The request states what an
/// enrolment must: the fingerprint of the key as the name, an
/// architecture, a release and a capacity. Returns the ID of the node.
pub(super) fn add_member(cluster: &mut Cluster, now: i64, mut node: Node) -> Result<u64> {
    let engine = &mut cluster.engine;
    let invite = NodeInvite::from(LogicalNodeInvite {
        id: 0,
        label: None,
        max_uses: Some(PositiveU32(1)),
        uses: 0,
        status: NodeInviteStatus::Active,
        expires_at: None,
    });
    let invited = engine.submit_fixture(
        now,
        op(vec![Mutation::Create(invite.into())]).at(now),
        |_, _| Ok(()),
    )?;
    let reported = &mut node.unredacted.reported;
    reported.architecture = Some(CpuArchitecture::Arm64);
    reported.release = Some(RunningRelease {
        version: SoftwareVersion("1".into()),
        sha256: [1; 32],
        external_time: None,
    });
    reported.capacity = Some(NodeCapacity {
        cpu_count: PositiveU32(1),
        memory_bytes: PositiveU64(1024),
        disk_bytes: PositiveU64(1024),
        devices: vec![],
    });
    node.unredacted.invite = Some(invited[0].entity_id);
    let mut requested = node.clone();
    requested.unredacted.status = NodeLifecycleStatus::EnrollmentRequested;
    requested.unredacted.operator = NodeOperator {
        name: Label(node.unredacted.signing_key.fingerprint()),
        enrolled_time: None,
    };
    let mut request = op(vec![Mutation::Create(requested.into())]).at(now);
    request.header.author_kind = AuthorKind::NodeInvite;
    request.header.author = invited[0].entity_id;
    request.header.operation_id = datamodel::operation_id::client::ENROLLMENT_REQUEST;
    request.signature = Some(NonEmptyBytes(vec![4]));
    let id = engine.submit_fixture(now, request, |_, _| Ok(()))?[0].entity_id;
    node.unredacted.id = id;
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    node.unredacted.operator.enrolled_time = Some(now);
    let accept = op(vec![Mutation::Update {
        entity: node.into(),
        version: 2,
    }]);
    engine.submit_fixture(now, accept.at(now), |_, _| Ok(()))?;
    engine.commit(&mut cluster.log)?;
    Ok(id)
}

/// Add a custodian: enrol and accept `node`, then one decision that creates
/// its principal and an entitlement. Returns the principal and the
/// entitlement.
pub(super) fn add_custodian(
    cluster: &mut Cluster,
    now: i64,
    node: Node,
    selectors: Vec<CustodyEntitlementSelectors>,
) -> Result<(u32, u32)> {
    let key = node.unredacted.participant_keys().signing_key;
    let pin = node.unredacted.reported.tls_key_fingerprint;
    add_member(cluster, now, node)?;
    let mut ids = (0, 0);
    decide(
        cluster,
        now,
        |d| {
            let principal =
                d.create_participant(datamodel::control::ParticipantKeys::member(key, pin));
            ids = (principal, d.create_entitlement(principal, selectors));
        },
        no_input(),
    )?;
    Ok(ids)
}

/// The proof of a write of the root on a control head: the signature of
/// each signer, in the order given.
pub(super) fn root_proof(
    control: &Verified,
    signers: &[&Signer],
    event: &CoreEvent,
    context: Option<[u8; 32]>,
) -> Result<NonEmptyBytes> {
    let challenge =
        RootWriteProof::challenge(&control.cluster_id, &control.control_head, event, context)?;
    let signatures = signers
        .iter()
        .map(|signer| RootSignature {
            signer_id: signer.id,
            signature: signer.key.sign(&challenge).as_ref().try_into().unwrap(),
        })
        .collect();
    Ok(NonEmptyBytes(RootWriteProof { signatures }.encoded()))
}

/// The root proof on a proposal, as the root sends it to the leader.
pub(super) fn root_proposal(
    control: &Verified,
    signers: &[&Signer],
    mut proposal: ProposedWrite,
) -> Result<ProposedWrite> {
    proposal.signature = Some(root_proof(
        control,
        signers,
        &proposal.signing_event(None)?,
        proposal.signing_context_hint,
    )?);
    Ok(proposal)
}
