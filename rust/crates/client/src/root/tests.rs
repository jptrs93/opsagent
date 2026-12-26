use super::*;
use crate::{
    Driver, ExchangeId, Frame, Message,
    msg::{
        AdmitAdmin, AuthMethods, ControlStatus, RecoverRootAdmin, RecoveryCopies, RestoreCustody,
        RetireRecoveryCopies, RewrapRecovery, RootAdmins, RootRecovery, RotateClusterCa,
        SubmitControl,
    },
};
use custody::Share;
use datamodel::{
    Record,
    block::{AuthorKind, MutationKind},
    control::{
        AllSpaces, ControlMutationBody, ControlPermission, CustodyEntitlementSelectors as Selector,
        EntityVersion, RecipientEntry, SignatureRole, VerificationLevel, VerificationPolicy,
    },
    custody::Scope,
    entities::core::{
        ControlWrite, CustodialKeyRecovery, GuardKeyRecovery, IPv4Address, Label,
        LogicalGuardKeyRecovery, LogicalNode, Node, NodeCapabilities, NodeLifecycleStatus,
        NodeOperator, NodeReported, NodeReportedUnderlayAddress, NonEmptyBytes, PositiveU32,
        RootWriteProof, SpaceNumber, User, UserKey, UserKeyMaterial, WebAuthnKey,
    },
    laws,
    operation_id::client as operation,
    operations::EntityType,
    protocols::{
        AcquireRequest, ClusterCaOffer, ControlSubmission, CustodyKeyContext, CustodyRestoreStatus,
        CustodySource, CustodySourceHolder, Empty, Failure, GuardCoverage, KeyCoverage,
        KeyWorkKind, KeyWorkMaterial, LoginMethods, ProposedWrite, RecoveryCopyList,
        RecoveryInventory, RootSignerAnswer, TransferRequest,
    },
};
use futures_util::FutureExt;
use std::{cell::Cell, pin::pin};

const SUITE: CustodySuite = CustodySuite::Standard;
const NOW: i64 = 1_000;

/// The request of a principal that waits for the root.
struct Join {
    principal: u32,
    receiver: custody::Receiver,
    request: AcquireRequest,
    call: TransferRequest,
    taken: Option<Share>,
}

/// A leader in memory: it holds a verified control position, accepts
/// decisions through `control::accept` and answers the reads of the root.
/// The transport encodes and decodes both directions.
struct Leader {
    driver: Driver,
    seed: vault::Seed,
    /// The signing keys of the founding root, for a decision that other
    /// signers make while the operator under test works.
    roots: Vec<Arc<Ed25519KeyPair>>,
    position: Verified,
    writes: Vec<ControlWrite>,
    /// The position after each decision with the block that holds it.
    decided: Vec<(Verified, BlockReference)>,
    head: BlockReference,
    seal: Vec<u8>,
    /// The cluster that the public sign-in policy names.
    named: [u8; 32],
    /// What a dishonest leader does to an inventory before it sends it.
    forge: fn(&mut RecoveryInventory),
    /// The decisions of other signers that land before the next writes.
    interruptions: usize,
    keys: Vec<CustodialKey>,
    guard_keys: Vec<GuardKey>,
    copies: Vec<CustodialKeyRecovery>,
    guard_copies: Vec<GuardKeyRecovery>,
    last_copy: u64,
    /// The signatures that the leader still verifies for this address, and
    /// how many a refusal adds, since the client pauses after one.
    turns: usize,
    refill: usize,
    /// The requests that spend a turn.
    attempts: usize,
    /// The principals that a node is bound to.
    bound: Vec<u32>,
    admitted: Vec<Node>,
    /// The CA that the leader offers under one control head, with that
    /// head. A restart loses it.
    candidate: Option<([u8; 32], [u8; 32])>,
    next_ca: [u8; 32],
    written: Vec<ProposedWrite>,
    admins: Vec<RootAdmin>,
    joins: Vec<Join>,
    /// How many of them wait at a time. The custodian of the leader asks
    /// for all its keys at once, one on a worker for the next.
    together: usize,
    served: Vec<&'static str>,
    requests: Vec<Vec<u8>>,
}

fn root() -> RootKeys {
    RootKeys::of(&Phrase::generate().unwrap())
}

fn founded(phrases: &[Phrase], threshold: u64) -> (Vec<Operator>, Leader) {
    let (client, driver) = Client::connect();
    let seed = vault::Seed::generate().unwrap();
    let keys: Vec<RootKeys> = phrases.iter().map(RootKeys::of).collect();
    let founding = control::Founding {
        bundle: vault::root_bundle(
            keys.iter().map(RootKeys::signing_key).collect(),
            threshold,
            keys[0].custody.wrapping_key(),
            keys[0].guard.wrapping_key(),
        ),
        leader: seed.principal_key(),
        standbys: vec![],
        leader_entitlement: None,
        verification: VerificationPolicy {
            write_trust: WriteTrust::VerifiedWrites,
            worker_minimum: VerificationLevel::Projection,
            custodian_minimum: VerificationLevel::Entities,
        },
        cluster_ca_fingerprint: [8; 32],
        nonce: [5; 32],
    };
    let changes = founding.changes();
    let position = control::genesis(&changes, &[]).unwrap();
    let cluster = position.cluster_id;
    let head = BlockReference {
        block_seq: 1,
        core_head_hash: [2; 32],
        reported_head_hash: [3; 32],
        write_seq: 7,
    };
    let mut leader = Leader {
        driver,
        seed,
        roots: keys.iter().map(|keys| keys.signing.clone()).collect(),
        decided: vec![(position.clone(), head.clone())],
        bound: vec![control::leader(&position.state).id],
        position,
        writes: vec![ControlWrite {
            changes,
            signatures: vec![],
        }],
        head,
        seal: vec![],
        named: cluster,
        forge: |_| {},
        interruptions: 0,
        keys: vec![],
        guard_keys: vec![],
        copies: vec![],
        guard_copies: vec![],
        last_copy: 0,
        turns: usize::MAX,
        refill: 1,
        attempts: 0,
        admitted: vec![],
        candidate: None,
        next_ca: [9; 32],
        written: vec![],
        admins: vec![],
        joins: vec![],
        together: 1,
        served: vec![],
        requests: vec![],
    };
    leader.advance_head();
    let operators = keys.into_iter().map(|keys| Operator {
        client: client.clone(),
        cluster,
        checkpoint: None,
        keys,
    });
    (operators.collect(), leader)
}

fn fixture() -> (Operator, Leader) {
    founded_by(&Phrase::generate().unwrap())
}

fn founded_by(phrase: &Phrase) -> (Operator, Leader) {
    let (mut operators, leader) = founded(std::slice::from_ref(phrase), 1);
    (operators.remove(0), leader)
}

/// Signers 1, 2 and 3 with a threshold of two. The first holds recovery.
fn three() -> ([Operator; 3], Leader) {
    let phrases = [(); 3].map(|_| Phrase::generate().unwrap());
    let (operators, leader) = founded(&phrases, 2);
    (operators.try_into().unwrap(), leader)
}

fn failure(reason: Reason) -> Failure {
    Failure {
        reason,
        detail: String::new(),
    }
}

fn refused(error: control::Error) -> Failure {
    Failure {
        reason: match error {
            control::Error::Stale => Reason::Stale,
            _ => Reason::Denied,
        },
        detail: error.to_string(),
    }
}

fn hold(holds: bool) -> Result<(), Failure> {
    if holds {
        Ok(())
    } else {
        Err(failure(Reason::Denied))
    }
}

/// A refusal under an entity law as the leader states it.
fn once(holds: bool, law: &laws::Law) -> Result<(), Failure> {
    if holds {
        return Ok(());
    }
    Err(Failure {
        reason: Reason::Invalid,
        detail: law.name.into(),
    })
}

/// The record of a control-only member as its machine states it.
fn member_node(seed: &vault::Seed, name: &str) -> Node {
    Node::from(LogicalNode {
        id: 0,
        status: NodeLifecycleStatus::MemberActive,
        operator: NodeOperator {
            name: Label(name.into()),
            enrolled_time: Some(0),
        },
        reported: NodeReported {
            tls_key_fingerprint: [4; 32],
            underlay_address: NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
                octets: [10, 0, 0, 4],
            }),
            wg_public_key: seed.wireguard_public_key(),
            host_addresses: vec![],
            architecture: None,
            capacity: None,
            release: None,
            key_material: None,
        },
        invite: None,
        release: None,
        profile: None,
        signing_key: seed.signing_key(),
        capabilities: NodeCapabilities::of(false),
        enrollment_signature: None,
        principal_id: None,
    })
}

fn passkey() -> UserKeyMaterial {
    UserKeyMaterial::WebAuthnKey(WebAuthnKey {
        credential_id: NonEmptyBytes(vec![1; 16]),
        public_key: NonEmptyBytes(vec![2; 65]),
    })
}

fn reference(recipient_id: u32, version: u32) -> WrappingKeyRef {
    WrappingKeyRef {
        recipient_id,
        version: EntityVersion(version),
    }
}

impl Leader {
    fn cluster(&self) -> [u8; 32] {
        self.position.cluster_id
    }

    fn advance_head(&mut self) {
        let head = &mut self.head;
        head.block_seq += 1;
        head.write_seq += 1;
        let digest = datamodel::redacted::seal_digest(
            &self.position.cluster_id,
            control::leadership_epoch(&self.position.state).into(),
            head.block_seq,
            head.write_seq,
            &head.core_head_hash,
            &head.reported_head_hash,
        );
        self.seal = self.seed.signer().sign(&digest).as_ref().to_vec();
    }

    /// The checkpoint of a sequence number, at the block of its decision.
    fn checkpoint(&self, control_seq: u32) -> ControlCheckpoint {
        let (position, block) = &self.decided[control_seq as usize - 1];
        control::checkpoint(position, block.clone())
    }

    /// A pin with another digest is answered with the sequence from
    /// genesis.
    fn sequence(&self, pin: Option<&CheckpointPin>) -> ControlSequence {
        let pinned = pin
            .filter(|pin| (1..=self.position.control_seq).contains(&pin.control_seq.0))
            .map(|pin| (pin, self.checkpoint(pin.control_seq.0)))
            .filter(|(pin, checkpoint)| control::checkpoint_digest(checkpoint) == pin.digest);
        match pinned {
            Some((pin, checkpoint)) => ControlSequence {
                checkpoint: Some(checkpoint),
                first: EntityVersion(pin.control_seq.0 + 1),
                writes: self.writes[pin.control_seq.0 as usize..].to_vec(),
            },
            None => ControlSequence {
                checkpoint: None,
                first: EntityVersion(1),
                writes: self.writes.clone(),
            },
        }
    }

    fn current(&self) -> (WrappingKeyRef, WrappingKeyRef) {
        let state = &self.position.state;
        (
            control::custody_recipient(state).into(),
            control::guard_recipient(state).into(),
        )
    }

    fn coverage(&self) -> RecoveryCoverage {
        let (custody, guard) = self.current();
        let sorted = |mut copies: Vec<WrappingKeyRef>| {
            copies.sort_by_key(|copy| (copy.recipient_id, copy.version.0));
            copies
        };
        let keys = self.keys.iter().map(|key| {
            let of = self.copies.iter().filter(|c| c.unredacted.key_id == key.id);
            let copies = sorted(of.map(|c| c.unredacted.recipient.clone()).collect());
            KeyCoverage {
                key_id: key.id,
                current: copies.contains(&custody),
                copies,
            }
        });
        let guard_keys = self.guard_keys.iter().map(|key| {
            let of = self.guard_copies.iter();
            let of = of.filter(|c| c.unredacted.guard_key_id == key.id);
            let copies = sorted(of.map(|c| c.unredacted.recipient.clone()).collect());
            GuardCoverage {
                guard_key_id: key.id,
                current: copies.contains(&guard),
                copies,
            }
        });
        RecoveryCoverage {
            keys: keys.collect(),
            guard_keys: guard_keys.collect(),
            custody,
            guard,
        }
    }

    fn inventory(&self, pin: Option<&CheckpointPin>) -> RecoveryInventory {
        let coverage = self.coverage();
        let work = coverage.keys.iter().filter(|key| !key.current);
        RecoveryInventory {
            control: self.sequence(pin),
            head: self.head.clone(),
            seal_signature: self.seal.clone(),
            suite: SUITE,
            keys: self.keys.clone(),
            guard_keys: self.guard_keys.clone(),
            work: work
                .map(|key| KeyWork {
                    kind: KeyWorkKind::RewrapCustody,
                    principal_id: None,
                    material: KeyWorkMaterial::CustodialKeyId(key.key_id),
                })
                .collect(),
            coverage,
        }
    }

    fn context(&self, key: u64) -> CustodyKeyContext {
        CustodyKeyContext {
            cluster: self.cluster(),
            suite: SUITE,
            key: self.keys.iter().find(|k| k.id == key).unwrap().clone(),
        }
    }

    fn seal_key(&mut self, recipient: &RecipientEntry, key: u64, share: &Share) {
        let mut copy = custody::recovery_copy(recipient, &self.context(key), share, None).unwrap();
        self.last_copy += 1;
        copy.unredacted.id = self.last_copy;
        self.copies.push(copy);
    }

    /// An established key with its copy for the current custody recipient.
    fn establish(&mut self, id: u64, scope: Scope) -> Share {
        let share = Share::generate(SUITE).unwrap();
        let key = share.context(None, self.cluster(), id, scope, 1).unwrap();
        self.keys.push(key.key);
        let recipient = control::custody_recipient(&self.position.state).clone();
        self.seal_key(&recipient, id, &share);
        share
    }

    /// The request that a node of an entitled principal waits with.
    fn asks(&self, asking: &vault::Seed, principal: u32, key: u64) -> Join {
        let entitled = control::entitlement(&self.position.state, principal).unwrap();
        let entitlement = entitled.value.id;
        let key = self.context(key);
        let seat = auth::custodian::Seat {
            cluster: self.cluster(),
            principal,
            node: 2,
            suite: SUITE,
            entitlement,
            key: &key.key,
        };
        let receiver = custody::Receiver::new().unwrap();
        let head = self.position.control_head;
        let request = seat.request(&receiver, head, &asking.signer()).unwrap();
        let source = CustodySource {
            holder: CustodySourceHolder::CustodyEntitlementId(entitlement),
        };
        let call = custody::transfer_request(key.clone(), principal, &request, source);
        Join {
            principal,
            receiver,
            request,
            call,
            taken: None,
        }
    }

    /// The first guard version with its copy for the current guard
    /// recipient.
    fn establish_guard(&mut self) {
        let material = [6; 32];
        let guard = GuardKey {
            id: 1,
            version: PositiveU32(1),
            commitment: Some(custody::guard_commitment(&material)),
        };
        let to = control::guard_recipient(&self.position.state);
        let wrap = custody::seal_guard_copy(to, &self.cluster(), guard.version, &material);
        self.last_copy += 1;
        self.guard_copies
            .push(GuardKeyRecovery::from(LogicalGuardKeyRecovery {
                id: self.last_copy,
                guard_key_id: guard.id,
                recipient: to.into(),
                wrap: wrap.unwrap(),
            }));
        self.guard_keys.push(guard);
    }

    fn accepted(&self, submission: &ControlSubmission) -> Result<Verified, Failure> {
        let write = &submission.write;
        control::accept(
            &self.position,
            submission.control_seq.0,
            &write.changes,
            &write.signatures,
            vault::verify_control_key,
        )
        .map_err(refused)
    }

    fn commit(&mut self, next: Verified, write: ControlWrite) {
        self.candidate = None;
        self.position = next;
        self.writes.push(write);
        self.advance_head();
        self.decided
            .push((self.position.clone(), self.head.clone()));
    }

    /// `SubmitControl`: neither a change of the cluster CA nor a leader
    /// replacement, a handover from the head, and one node for each
    /// principal that joins the leader and the standbys with none bound.
    fn submitted(&mut self, submission: ControlSubmission) -> Result<(), Failure> {
        let next = self.accepted(&submission)?;
        let t = control::transition(&self.position.state, &next.state);
        hold(!t.ca_changed && !t.leader_rekeyed)?;
        if let Some(resume_from) = control::resume_from(&submission.write.changes) {
            hold(*resume_from == self.head)?;
        }
        let joined = t
            .members_joined
            .iter()
            .filter(|id| !self.bound.contains(id));
        let unbound: Vec<u32> = joined.copied().collect();
        hold(submission.nodes.len() == unbound.len())?;
        for id in &unbound {
            let key = &control::principal(&next.state, *id).unwrap().signing_key;
            hold(submission.nodes.iter().any(|node| {
                let node = &node.unredacted;
                node.signing_key.public_key.0 == key.public_key
                    && node.id == 0
                    && node.status == NodeLifecycleStatus::MemberActive
                    && node.capabilities.containers.is_none()
            }))?;
        }
        self.bound.extend(unbound);
        self.admitted.extend(submission.nodes);
        self.commit(next, submission.write);
        Ok(())
    }

    /// A decision that the signers of the root make on their own.
    fn decide(&mut self, build: impl FnOnce(&mut control::Decision<'_>)) {
        let mut decision = control::Decision::new(&self.position.state);
        build(&mut decision);
        let mut submission = vault::propose(&self.position, decision.finish()).unwrap();
        for key in &self.roots {
            let signers = control::root_signers(&self.position.state);
            if let Some(signer) = RootSigner::of(signers, key.clone()) {
                let role = SignatureRole::Root;
                vault::countersign(&self.position, &mut submission, &signer, role).unwrap();
            }
        }
        let next = self.accepted(&submission).unwrap();
        self.commit(next, submission.write);
    }

    fn interrupt(&mut self) {
        if self.interruptions == 0 {
            return;
        }
        self.interruptions -= 1;
        let mut policy = self.position.state.verification.value.clone();
        policy.worker_minimum = match policy.worker_minimum {
            VerificationLevel::Projection => VerificationLevel::Redacted,
            _ => VerificationLevel::Projection,
        };
        self.decide(|d| d.set_verification_policy(policy));
    }

    fn challenge(&self, id: ExchangeId) -> KeyChallenge {
        KeyChallenge {
            tenant: self.cluster(),
            challenge: [id.0 as u8; 32],
        }
    }

    fn signed_by_root(&self, signer: u32, digest: &[u8; 32], signature: &[u8; 64]) -> bool {
        control::root_signers(&self.position.state)
            .find(|principal| principal.id == signer)
            .is_some_and(|p| vault::verify_control_key(&p.signing_key, digest, signature))
    }

    fn proved(
        &self,
        id: ExchangeId,
        answer: &RootSignerAnswer,
        digest: fn(&KeyChallenge) -> [u8; 32],
    ) -> Result<(), Failure> {
        let digest = digest(&self.challenge(id));
        hold(self.signed_by_root(answer.signer_id, &digest, &answer.signature))
    }

    /// The proof of a write of the root as a verifier checks it.
    fn root_write(&mut self, write: ProposedWrite, expected: u32) -> Result<(), Failure> {
        self.interrupt();
        let position = &self.position;
        let header = &write.header;
        if header.author != u64::from(position.control_seq) {
            return Err(failure(Reason::Stale));
        }
        let proof = write.signature.as_ref();
        let proof = proof.and_then(|encoded| RootWriteProof::decode(&encoded.0).ok());
        let challenge = write.signing_event(None).ok().and_then(|event| {
            RootWriteProof::challenge(&position.cluster_id, &position.control_head, &event).ok()
        });
        let (Some(proof), Some(challenge)) = (proof, challenge) else {
            return Err(failure(Reason::Denied));
        };
        let signing = &position.state.root_signing.value;
        let signers: Vec<u32> = proof.signatures.iter().map(|s| s.signer_id).collect();
        hold(
            header.operation_id == expected
                && header.author_kind == AuthorKind::Root
                && header.session.is_none()
                && header.author_time <= NOW
                && signers.windows(2).all(|pair| pair[0] < pair[1])
                && signers.len() as u64 >= signing.threshold
                && proof
                    .signatures
                    .iter()
                    .all(|s| self.signed_by_root(s.signer_id, &challenge, &s.signature)),
        )?;
        match expected {
            operation::ADMIT_ADMIN => self.admitted(&write),
            operation::REWRAP_RECOVERY => self.rewrapped(&write)?,
            operation::RETIRE_RECOVERY_COPIES => self.retired(&write)?,
            _ => {}
        }
        self.written.push(write);
        Ok(())
    }

    /// The admin of an accepted `AdmitAdmin` with its first sign-in key.
    fn admitted(&mut self, write: &ProposedWrite) {
        let payload = |at: usize| write.mutations[at].body.payload.as_deref().unwrap();
        let mut user = User::decode(payload(0)).unwrap();
        let mut key = UserKey::decode(payload(2)).unwrap();
        user.unredacted.id = self.admins.len() as u64 + 1;
        key.id = user.unredacted.id;
        key.user_id = user.unredacted.id;
        self.admins.push(RootAdmin {
            user_id: user.unredacted.id,
            name: user.redacted.name.clone().unwrap().0,
            status: user.unredacted.status,
            user_version: 1,
            credentials: vec![key],
            user,
        });
    }

    /// Each mutation creates a copy with zero ID for the current recipient
    /// of its purpose, and no material has two copies for one reference.
    fn rewrapped(&mut self, write: &ProposedWrite) -> Result<(), Failure> {
        let (custody, guard) = self.current();
        let mut copies = self.copies.clone();
        let mut guard_copies = self.guard_copies.clone();
        for mutation in &write.mutations {
            let header = &mutation.header;
            let payload = mutation.body.payload.as_deref().unwrap_or_default();
            hold(header.kind == MutationKind::Create && header.entity_id == 0)?;
            self.last_copy += 1;
            if header.entity_type == EntityType::CustodialKeyRecovery as u32 {
                let mut copy = CustodialKeyRecovery::decode(payload).unwrap();
                let new = &copy.unredacted;
                hold(new.recipient == custody)?;
                let same = |c: &CustodialKeyRecovery| {
                    let c = &c.unredacted;
                    c.key_id == new.key_id && c.recipient == new.recipient
                };
                once(
                    !copies.iter().any(same),
                    &laws::CUSTODIAL_KEY_RECOVERY_ONE_PER_KEY,
                )?;
                copy.unredacted.id = self.last_copy;
                copies.push(copy);
            } else {
                hold(header.entity_type == EntityType::GuardKeyRecovery as u32)?;
                let mut copy = GuardKeyRecovery::decode(payload).unwrap();
                let new = &copy.unredacted;
                hold(new.recipient == guard)?;
                let same = |c: &GuardKeyRecovery| {
                    let c = &c.unredacted;
                    c.guard_key_id == new.guard_key_id && c.recipient == new.recipient
                };
                let law = &laws::GUARD_KEY_RECOVERY_ONE_PER_KEY;
                once(!guard_copies.iter().any(same), law)?;
                copy.unredacted.id = self.last_copy;
                guard_copies.push(copy);
            }
        }
        self.copies = copies;
        self.guard_copies = guard_copies;
        Ok(())
    }

    /// A copy cannot be deleted while it names the current recipient, or
    /// while no other copy of the same material names it.
    fn retired(&mut self, write: &ProposedWrite) -> Result<(), Failure> {
        let (custody, guard) = self.current();
        let mut copies = self.copies.clone();
        let mut guard_copies = self.guard_copies.clone();
        for mutation in &write.mutations {
            let header = &mutation.header;
            hold(header.kind == MutationKind::Delete && header.version == 2)?;
            if header.entity_type == EntityType::CustodialKeyRecovery as u32 {
                let id = header.entity_id;
                let at = copies.iter().position(|c| c.unredacted.id == id);
                let gone = copies
                    .remove(at.ok_or(failure(Reason::Conflict))?)
                    .unredacted;
                hold(
                    gone.recipient != custody
                        && copies.iter().any(|c| {
                            c.unredacted.key_id == gone.key_id && c.unredacted.recipient == custody
                        }),
                )?;
            } else {
                hold(header.entity_type == EntityType::GuardKeyRecovery as u32)?;
                let id = header.entity_id;
                let at = guard_copies.iter().position(|c| c.unredacted.id == id);
                let gone = guard_copies.remove(at.ok_or(failure(Reason::Conflict))?);
                let gone = gone.unredacted;
                hold(
                    gone.recipient != guard
                        && guard_copies.iter().any(|c| {
                            c.unredacted.guard_key_id == gone.guard_key_id
                                && c.unredacted.recipient == guard
                        }),
                )?;
            }
        }
        self.copies = copies;
        self.guard_copies = guard_copies;
        Ok(())
    }

    fn respond(&mut self, id: ExchangeId, message: impl Into<Message>) {
        let frame = Frame {
            id,
            message: message.into(),
        };
        self.driver
            .receive(Frame::decode(&frame.encode()).unwrap())
            .unwrap();
    }

    /// The refusal of a request that has to wait for its turn.
    fn turned_away(&mut self, message: &Message) -> Option<Message> {
        let busy = failure(Reason::Busy);
        let refused = match message {
            Message::RootRecovery(RootRecovery::Begin(_)) => RootRecovery::Refused(busy).into(),
            Message::RootAdmins(RootAdmins::Begin(_)) => RootAdmins::Refused(busy).into(),
            Message::RecoveryCopies(RecoveryCopies::Begin(_)) => {
                RecoveryCopies::Refused(busy).into()
            }
            Message::SubmitControl(_) => SubmitControl::Refused(busy).into(),
            Message::RotateClusterCa(RotateClusterCa::Begin(_)) => {
                RotateClusterCa::Refused(busy).into()
            }
            Message::AdmitAdmin(_) => AdmitAdmin::Refused(busy).into(),
            Message::RecoverRootAdmin(_) => RecoverRootAdmin::Refused(busy).into(),
            Message::RewrapRecovery(_) => RewrapRecovery::Refused(busy).into(),
            Message::RetireRecoveryCopies(_) => RetireRecoveryCopies::Refused(busy).into(),
            Message::RestoreCustody(_) => RestoreCustody::Refused(busy).into(),
            _ => return None,
        };
        if let Some(left) = self.turns.checked_sub(1) {
            self.turns = left;
            self.attempts += 1;
            return None;
        }
        self.turns = self.refill;
        Some(refused)
    }

    fn serve(&mut self, frame: Frame) {
        let id = frame.id;
        if let Some(refused) = self.turned_away(&frame.message) {
            self.respond(id, refused);
            self.served.push("busy");
            return;
        }
        let name = match frame.message {
            Message::AuthMethods(AuthMethods::Request(_)) => {
                let state = &self.position.state;
                let methods = LoginMethods {
                    passkey_enabled: false,
                    local_ca_available: false,
                    admin: Some(AdminContext {
                        tenant: self.named,
                        signing: state.root_signing.value.clone(),
                        relying_party_id: String::new(),
                        issued_at: NOW,
                        control_seq: EntityVersion(self.position.control_seq),
                        control_head: self.position.control_head,
                        signers: control::root_signers(state).cloned().collect(),
                    }),
                };
                self.respond(id, AuthMethods::Result(methods));
                "methods"
            }
            Message::RootRecovery(RootRecovery::Begin(_)) => {
                self.respond(id, RootRecovery::Challenge(self.challenge(id)));
                "inventory"
            }
            Message::RootRecovery(RootRecovery::Proof(proof)) => {
                let digest = datamodel::authority::root_recovery_digest;
                match self.proved(id, &proof, digest) {
                    Ok(()) => {
                        let mut inventory = self.inventory(proof.checkpoint.as_ref());
                        (self.forge)(&mut inventory);
                        self.respond(id, RootRecovery::Result(Box::new(inventory)));
                    }
                    Err(refusal) => self.respond(id, RootRecovery::Refused(refusal)),
                }
                "inventory proof"
            }
            Message::RootAdmins(RootAdmins::Begin(_)) => {
                self.respond(id, RootAdmins::Challenge(self.challenge(id)));
                "admins"
            }
            Message::RootAdmins(RootAdmins::Proof(proof)) => {
                let digest = datamodel::authority::root_admins_digest;
                match self.proved(id, &proof, digest) {
                    Ok(()) => self.respond(id, RootAdmins::Result(self.admins.clone())),
                    Err(refusal) => self.respond(id, RootAdmins::Refused(refusal)),
                }
                "admins proof"
            }
            Message::RecoveryCopies(RecoveryCopies::Begin(_)) => {
                self.respond(id, RecoveryCopies::Challenge(self.challenge(id)));
                "copies"
            }
            Message::RecoveryCopies(RecoveryCopies::Proof(request)) => {
                let digest = datamodel::authority::recovery_copies_digest;
                match self.proved(id, &request.proof, digest) {
                    Ok(()) => {
                        let mut list = RecoveryCopyList {
                            keys: self.copies.clone(),
                            guard_keys: self.guard_copies.clone(),
                        };
                        list.keys.retain(|copy| {
                            let copy = &copy.unredacted;
                            copy.recipient == request.recipient
                                && request.keys.contains(&copy.key_id)
                        });
                        list.guard_keys.retain(|copy| {
                            let copy = &copy.unredacted;
                            copy.recipient == request.recipient
                                && request.guard_keys.contains(&copy.guard_key_id)
                        });
                        self.respond(id, RecoveryCopies::Result(list));
                    }
                    Err(refusal) => self.respond(id, RecoveryCopies::Refused(refusal)),
                }
                "copies proof"
            }
            Message::SubmitControl(SubmitControl::Request(submission)) => {
                match self.submitted(*submission) {
                    Ok(()) => self.respond(id, SubmitControl::Result(Empty {})),
                    Err(refusal) => self.respond(id, SubmitControl::Refused(refusal)),
                }
                "decision"
            }
            Message::RotateClusterCa(RotateClusterCa::Begin(request)) => {
                let digest = request.digest(&self.cluster());
                if request.control_head != self.position.control_head {
                    self.respond(id, RotateClusterCa::Refused(failure(Reason::Stale)));
                } else if !self.signed_by_root(request.signer_id, &digest, &request.signature) {
                    self.respond(id, RotateClusterCa::Refused(failure(Reason::Denied)));
                } else {
                    let head = self.position.control_head;
                    let pending = self.candidate.filter(|(of, _)| *of == head);
                    let (_, fingerprint) = *self.candidate.insert(pending.unwrap_or_else(|| {
                        self.next_ca[0] += 1;
                        (head, self.next_ca)
                    }));
                    let mut offer = ClusterCaOffer {
                        fingerprint,
                        signature: [0; 64],
                    };
                    let signature = self.seed.signer().sign(&offer.digest(&digest));
                    offer.signature = signature.as_ref().try_into().unwrap();
                    self.respond(id, RotateClusterCa::Offer(offer));
                }
                "ca"
            }
            Message::RotateClusterCa(RotateClusterCa::Request(submission)) => {
                self.interrupt();
                let pending = self.candidate;
                let accepted = self.accepted(&submission).and_then(|next| {
                    let fingerprint = next.state.cluster_identity.value.cluster_ca_fingerprint;
                    hold(pending == Some((self.position.control_head, fingerprint)))?;
                    Ok(next)
                });
                match accepted {
                    Ok(next) => {
                        self.commit(next, submission.write);
                        self.respond(id, RotateClusterCa::Result(Empty {}));
                    }
                    Err(refusal) => self.respond(id, RotateClusterCa::Refused(refusal)),
                }
                "ca decision"
            }
            Message::AdmitAdmin(AdmitAdmin::Request(write)) => {
                match self.root_write(write, operation::ADMIT_ADMIN) {
                    Ok(()) => self.respond(id, AdmitAdmin::Result(Empty {})),
                    Err(refusal) => self.respond(id, AdmitAdmin::Refused(refusal)),
                }
                "admit"
            }
            Message::RecoverRootAdmin(RecoverRootAdmin::Request(write)) => {
                match self.root_write(write, operation::RECOVER_ROOT_ADMIN) {
                    Ok(()) => self.respond(id, RecoverRootAdmin::Result(Empty {})),
                    Err(refusal) => self.respond(id, RecoverRootAdmin::Refused(refusal)),
                }
                "recover"
            }
            Message::RewrapRecovery(RewrapRecovery::Request(write)) => {
                match self.root_write(write, operation::REWRAP_RECOVERY) {
                    Ok(()) => self.respond(id, RewrapRecovery::Result(Empty {})),
                    Err(refusal) => self.respond(id, RewrapRecovery::Refused(refusal)),
                }
                "rewrap"
            }
            Message::RetireRecoveryCopies(RetireRecoveryCopies::Request(write)) => {
                match self.root_write(write, operation::RETIRE_RECOVERY_COPIES) {
                    Ok(()) => self.respond(id, RetireRecoveryCopies::Result(Empty {})),
                    Err(refusal) => self.respond(id, RetireRecoveryCopies::Refused(refusal)),
                }
                "retire"
            }
            Message::RestoreCustody(RestoreCustody::Request(request)) => {
                let digest = request.digest(&self.cluster());
                assert!(self.signed_by_root(request.signer_id, &digest, &request.signature));
                assert_eq!(request.control_head, self.position.control_head);
                let taken = |join: &&Join| join.taken.is_none();
                let asked = self.joins.iter().filter(taken).take(self.together);
                let asked: Vec<_> = asked.map(|join| join.call.join_id).collect();
                for answer in request.transfers {
                    let mut joins = self.joins.iter_mut();
                    let join = joins.find(|join| join.call.join_id == answer.join_id);
                    let join = join.unwrap();
                    assert_eq!(request.principal_id, join.principal);
                    let key = join.call.custody.clone();
                    let (_, offer) = custody::join_offer(
                        None,
                        key,
                        join.principal,
                        &join.request,
                        answer.transfer,
                    )
                    .unwrap();
                    let taken = join.receiver.accept(join.principal, &join.request, &offer);
                    join.taken = Some(taken.unwrap().0);
                }
                // A worker asks for its next key after this answer.
                let left = || self.joins.iter().filter(taken);
                let waiting = left().filter(|join| asked.contains(&join.call.join_id));
                let status = CustodyRestoreStatus {
                    waiting: waiting.map(|join| join.call.clone()).collect(),
                    missing: left().map(|join| join.call.custody.key.id).collect(),
                };
                self.respond(id, RestoreCustody::Result(status));
                "restore"
            }
            Message::ControlStatus(ControlStatus::Request(_)) => {
                let inventory = self.inventory(None);
                let report = ControlStatusReport {
                    control_seq: EntityVersion(self.position.control_seq),
                    control_head: self.position.control_head,
                    state: self.position.state.clone(),
                    coverage: inventory.coverage,
                    work: inventory.work,
                };
                self.respond(id, ControlStatus::Result(Box::new(report)));
                "status"
            }
            other => panic!("unexpected request {other:?}"),
        };
        self.served.push(name);
    }

    /// Answers the request that the operation sent, if it sent one.
    fn step(&mut self) -> bool {
        let Some(bytes) = self.driver.outgoing.next_bytes().now_or_never() else {
            return false;
        };
        let bytes = bytes.unwrap();
        let frame = Frame::decode(&bytes).unwrap();
        self.requests.push(bytes);
        self.serve(frame);
        true
    }

    /// Runs an operation to its end and answers each of its requests.
    fn run<T>(&mut self, operation: impl Future<Output = T>) -> T {
        let mut operation = pin!(operation);
        loop {
            if let Some(result) = operation.as_mut().now_or_never() {
                return result;
            }
            assert!(self.step(), "the operation waits for no request");
        }
    }

    /// As `run` for an operation that also sleeps.
    async fn attend<T>(&mut self, operation: impl Future<Output = T>) -> T {
        let mut operation = pin!(operation);
        loop {
            if let Some(result) = operation.as_mut().now_or_never() {
                return result;
            }
            if !self.step() {
                tokio::task::yield_now().await;
            }
        }
    }

    fn served(&mut self) -> Vec<&'static str> {
        std::mem::take(&mut self.served)
    }
}

fn redact(proposal: &mut Proposal<'_>) -> Result<()> {
    proposal.verification.worker_minimum = VerificationLevel::Redacted;
    Ok(())
}

fn roles(added: &[datamodel::control::ControlSignature]) -> Vec<(u32, SignatureRole)> {
    added.iter().map(|s| (s.principal_id, s.role)).collect()
}

#[test]
fn a_wrong_pin_stops_before_the_client_names_itself_or_sends_proof() {
    let (mut op, mut leader) = fixture();
    op.cluster[0] ^= 1;
    assert!(leader.run(op.inventory()).is_err());
    assert_eq!(leader.served(), ["methods"]);

    // A leader that names the pinned cluster still has to challenge for it.
    leader.named = op.cluster;
    assert!(leader.run(op.inventory()).is_err());
    assert_eq!(leader.served(), ["methods", "inventory"]);
    assert!(leader.run(op.root_admins()).is_err());
    assert_eq!(leader.served(), ["methods", "inventory"]);
}

#[test]
fn a_phrase_outside_the_root_stops_before_the_inventory_exchange() {
    let (mut op, mut leader) = fixture();
    op.keys = root();
    let error = leader.run(op.inventory()).unwrap_err();
    assert!(error.to_string().contains("not a signer"));
    assert_eq!(leader.served(), ["methods"]);
}

#[test]
fn an_authenticated_inventory_allows_large_frames_without_a_user_session() {
    let (op, mut leader) = fixture();
    let inventory = leader.run(op.inventory()).unwrap();
    assert_eq!(inventory.position, leader.position);
    assert_eq!(inventory.head, leader.head);
    assert_eq!(inventory.leader_time, NOW);
    assert_eq!(op.signer(&inventory.position).unwrap().id, 1);
    let connection = op.client.0.lock().unwrap();
    let connection = connection.as_ref().unwrap();
    assert!(connection.session.is_none());
    assert_eq!(connection.limit, crate::framing::SESSION_LIMIT);
}

#[test]
fn a_forged_or_cut_control_sequence_is_rejected() {
    let (op, mut leader) = fixture();
    leader.interruptions = 2;
    leader.interrupt();
    leader.interrupt();
    let inventory = leader.run(op.inventory()).unwrap();
    assert_eq!(inventory.position.control_seq, 3);
    assert_eq!(inventory.control.writes.len(), 3);
    leader.served();

    let forgeries: [fn(&mut RecoveryInventory); 14] = [
        |i| i.control.writes[2].signatures[0].signature[0] ^= 1,
        |i| i.control.writes[2].signatures.clear(),
        |i| i.control.writes[1].changes.mutations[0].header.version.0 += 1,
        |i| {
            let stranger = RootSigner::new(1, root().signing);
            let signature = &mut i.control.writes[2].signatures[0];
            *signature = stranger.sign_head(&[7; 32], SignatureRole::Root);
        },
        |i| {
            let mut founding = i.control.writes[0].changes.mutations.iter_mut();
            let identity = founding.find_map(|m| match &mut m.body {
                Some(ControlMutationBody::ClusterIdentity(identity)) => Some(identity),
                _ => None,
            });
            identity.unwrap().nonce = [6; 32];
        },
        |i| {
            let signature = i.control.writes[1].signatures[0].clone();
            i.control.writes[0].signatures.push(signature);
        },
        |i| {
            i.control.writes.remove(0);
        },
        |i| {
            i.control.writes.remove(1);
        },
        |i| i.control.writes.swap(1, 2),
        |i| i.control.writes.clear(),
        |i| i.control.first = EntityVersion(2),
        |i| {
            let replayed = i.control.writes[2].clone();
            i.control.writes.push(replayed);
        },
        |i| {
            let founding = &i.control.writes[0];
            let founded = control::genesis(&founding.changes, &[]).unwrap();
            i.control.checkpoint = Some(control::checkpoint(&founded, i.head.clone()));
            i.control.first = EntityVersion(2);
            i.control.writes.remove(0);
        },
        |i| i.coverage.custody.version = EntityVersion(2),
    ];
    for forge in forgeries {
        leader.forge = forge;
        assert!(leader.run(op.inventory()).is_err());
        assert_eq!(leader.served(), ["methods", "inventory", "inventory proof"]);
    }
}

#[test]
fn a_verified_inventory_requires_the_leaders_signature_on_this_head() {
    let (op, mut leader) = fixture();
    for forge in [
        (|i| i.head.write_seq += 1) as fn(&mut RecoveryInventory),
        |i| i.head.core_head_hash[0] ^= 1,
        |i| i.seal_signature.clear(),
    ] {
        leader.forge = forge;
        assert!(leader.run(op.inventory()).is_err());
    }
    leader.forge = |_| {};
    let other = vault::Seed::generate().unwrap();
    let seed = std::mem::replace(&mut leader.seed, other);
    leader.advance_head();
    assert!(leader.run(op.inventory()).is_err());
    leader.seed = seed;
    leader.advance_head();
    leader.run(op.inventory()).unwrap();
}

#[test]
fn a_pinned_checkpoint_resumes_and_a_wrong_pin_is_rejected() {
    let (mut op, mut leader) = fixture();
    leader.run(op.decide(&[], |p, _| redact(p))).unwrap();
    let from_genesis = leader.run(op.inventory()).unwrap();
    assert_eq!(from_genesis.control.first, EntityVersion(1));

    let pin = checkpoint_pin(&leader.checkpoint(2));
    assert_eq!(pin.control_seq, EntityVersion(2));
    op.checkpoint = Some(pin.clone());
    leader
        .run(op.decide(&[], |p, _| {
            p.verification.custodian_minimum = VerificationLevel::AuthenticatedReplay;
            Ok(())
        }))
        .unwrap();
    let resumed = leader.run(op.inventory()).unwrap();
    assert!(resumed.control.checkpoint.is_some());
    assert_eq!(resumed.control.first, EntityVersion(3));
    assert_eq!(resumed.control.writes.len(), 1);
    assert_eq!(resumed.position, leader.position);
    assert_eq!(resumed.position.control_seq, 3);

    let exported = ControlSequence::decode(&resumed.control.encoded()).unwrap();
    let position = verify(&op.cluster, Some(&pin), &exported).unwrap();
    assert_eq!(position, leader.position);
    assert!(verify(&op.cluster, None, &exported).is_err());
    assert!(verify(&[1; 32], Some(&pin), &exported).is_err());
    assert!(verify(&op.cluster, Some(&pin), &from_genesis.control).is_err());

    // The leader answers a pin it does not hold with the sequence from
    // genesis, which the pin of the operator cannot check.
    let mut wrong = pin.clone();
    wrong.digest[0] ^= 1;
    op.checkpoint = Some(wrong.clone());
    let error = leader.run(op.inventory()).unwrap_err();
    assert!(error.to_string().contains("pinned checkpoint"));
    assert!(verify(&op.cluster, Some(&wrong), &exported).is_err());

    // A leader that sends another checkpoint under the pinned number.
    op.checkpoint = Some(pin);
    leader.forge = |i| {
        let checkpoint = i.control.checkpoint.as_mut().unwrap();
        checkpoint.state.root_signing.value.threshold = 0;
    };
    assert!(leader.run(op.inventory()).is_err());
    leader.forge = |i| i.control.first = EntityVersion(2);
    assert!(leader.run(op.inventory()).is_err());
}

#[test]
fn a_decision_collects_two_of_three_signatures_through_a_file() {
    let ([a, b, c], mut leader) = three();
    let inventory = leader.run(a.inventory()).unwrap();
    let mut proposal = Proposal::new(&inventory.position);
    redact(&mut proposal).unwrap();
    let submission = proposal.finish().unwrap();
    assert!(submission.write.signatures.is_empty());
    let status = decision_status(&inventory.position, &submission).unwrap();
    assert_eq!(status.candidate.control_seq, 2);
    assert!(!status.authorised);
    assert_eq!(
        status.outstanding,
        Outstanding {
            root: 2,
            root_signers: vec![1, 2, 3],
            ..Outstanding::default()
        }
    );

    // Each signer verifies the control sequence on its own device and
    // signs the file as it reads it.
    let read = |file: &str| match read_file(file).unwrap() {
        SignerFile::Decision(submission) => submission,
        SignerFile::Writes(_) => panic!(),
    };
    let mut file = decision_file(&submission);
    assert!(file.starts_with("decision ") && file.ends_with('\n'));
    assert_eq!(file.lines().count(), 1);
    let sign = |leader: &mut Leader, file: &mut String, operator: &Operator| {
        let position = leader.run(operator.inventory()).unwrap().position;
        let mut submission = read(file);
        let added = sign_decision(&position, &mut submission, &operator.keys.signing);
        *file = decision_file(&submission);
        let status = decision_status(&position, &submission).unwrap();
        (added.map(|added| roles(&added)), status)
    };

    let (added, status) = sign(&mut leader, &mut file, &c);
    assert_eq!(added.unwrap(), [(3, SignatureRole::Root)]);
    assert!(!status.authorised);
    assert_eq!(
        status.outstanding,
        Outstanding {
            root: 1,
            root_signers: vec![1, 2],
            ..Outstanding::default()
        }
    );
    let (again, unchanged) = sign(&mut leader, &mut file, &c);
    assert!(again.is_err());
    assert_eq!(unchanged, status);

    let short = read(&file);
    let refusal = leader.run(submit_decision(&b.client, short)).unwrap_err();
    assert!(!is_stale(&refusal));
    assert_eq!(leader.position.control_seq, 1);

    let (added, status) = sign(&mut leader, &mut file, &a);
    assert_eq!(added.unwrap(), [(1, SignatureRole::Root)]);
    assert!(status.authorised);
    assert_eq!(status.outstanding.root, 0);
    assert_eq!(status.outstanding.root_signers, [2]);

    let signed = read(&file);
    assert_eq!(signed.write.changes, submission.write.changes);
    leader
        .run(submit_decision(&b.client, signed.clone()))
        .unwrap();
    assert_eq!(leader.position.control_seq, 2);
    assert_eq!(leader.position.control_head, status.candidate.control_head);
    assert_eq!(leader.position.state, status.candidate.state);

    // The file is of the head before it. A signer and the leader both
    // say so, and the proposer prepares the decision again.
    let position = leader.run(b.inventory()).unwrap().position;
    assert!(is_stale(&decision_status(&position, &signed).unwrap_err()));
    let mut late = signed.clone();
    let error = sign_decision(&position, &mut late, &b.keys.signing).unwrap_err();
    assert!(is_stale(&error));
    let refusal = leader.run(submit_decision(&a.client, signed)).unwrap_err();
    assert!(is_stale(&refusal));
    assert_eq!(leader.position.control_seq, 2);
}

#[test]
fn one_call_decides_only_where_the_phrase_reaches_the_threshold() {
    let ([a, _, _], mut leader) = three();
    let error = leader.run(a.decide(&[], |p, _| redact(p))).unwrap_err();
    assert!(error.to_string().contains("1 more signatures of the root"));
    assert!(!leader.served().contains(&"decision"));
    assert_eq!(leader.position.control_seq, 1);

    let (op, mut leader) = fixture();
    leader.run(op.decide(&[], |p, _| redact(p))).unwrap();
    let policy = &leader.position.state.verification.value;
    assert_eq!(policy.worker_minimum, VerificationLevel::Redacted);
    let unchanged = leader.run(op.decide(&[], |p, _| redact(p)));
    assert!(unchanged.is_err());
    assert_eq!(leader.position.control_seq, 2);
}

#[test]
fn a_change_of_signers_takes_the_signatures_of_the_incoming_root() {
    let ([a, b, c], mut leader) = three();
    let fresh = root();
    let inventory = leader.run(a.inventory()).unwrap();
    let position = &inventory.position;
    let mut proposal = Proposal::new(position);
    let joining = proposal.create_principal(fresh.signing_key());
    assert_eq!(joining, 5);
    proposal.root.signers = vec![1, joining];
    let mut submission = proposal.finish().unwrap();
    let status = decision_status(position, &submission).unwrap();
    assert_eq!(
        status.outstanding,
        Outstanding {
            root: 2,
            root_signers: vec![1, 2, 3],
            incoming: 2,
            incoming_signers: vec![1, 5],
            grantees: vec![],
        }
    );

    // A signer of the current root signs before one of the incoming root.
    assert!(sign_decision(position, &mut submission, &fresh.signing).is_err());
    assert!(submission.write.signatures.is_empty());
    let added = sign_decision(position, &mut submission, &b.keys.signing).unwrap();
    assert_eq!(roles(&added), [(2, SignatureRole::Root)]);
    let added = sign_decision(position, &mut submission, &fresh.signing).unwrap();
    assert_eq!(roles(&added), [(5, SignatureRole::IncomingRoot)]);
    let status = decision_status(position, &submission).unwrap();
    assert!(!status.authorised);
    assert_eq!(
        status.outstanding,
        Outstanding {
            root: 1,
            root_signers: vec![1, 3],
            incoming: 1,
            incoming_signers: vec![1],
            grantees: vec![],
        }
    );
    let short = submission.clone();
    assert!(leader.run(submit_decision(&a.client, short)).is_err());

    // The signer that stays signs for both roots in one step.
    let added = sign_decision(position, &mut submission, &a.keys.signing).unwrap();
    assert_eq!(
        roles(&added),
        [(1, SignatureRole::Root), (1, SignatureRole::IncomingRoot)]
    );
    let status = decision_status(position, &submission).unwrap();
    assert!(status.authorised);
    assert!(sign_decision(position, &mut submission, &a.keys.signing).is_err());
    assert!(sign_decision(position, &mut submission, &root().signing).is_err());
    let added = sign_decision(position, &mut submission, &c.keys.signing).unwrap();
    assert_eq!(roles(&added), [(3, SignatureRole::Root)]);

    leader.run(submit_decision(&c.client, submission)).unwrap();
    assert_eq!(leader.position.state.root_signing.value.signers, [1, 5]);
    let joined = Operator {
        client: a.client.clone(),
        cluster: a.cluster,
        checkpoint: None,
        keys: fresh,
    };
    let inventory = leader.run(joined.inventory()).unwrap();
    assert_eq!(joined.signer(&inventory.position).unwrap().id, 5);
    assert!(leader.run(b.inventory()).is_err());
}

#[test]
fn one_phrase_replaces_its_own_key_with_the_incoming_key_beside_it() {
    let (op, mut leader) = fixture();
    let next = root();
    let alone = leader.run(op.decide(&[], |p, _| p.replace_principal_key(1, next.signing_key())));
    assert!(
        alone
            .unwrap_err()
            .to_string()
            .contains("1 of the incoming root")
    );
    let incoming = [next.signing.clone()];
    leader
        .run(op.decide(&incoming, |p, _| {
            p.replace_principal_key(1, next.signing_key())
        }))
        .unwrap();
    assert!(leader.run(op.inventory()).is_err());
    let moved = Operator { keys: next, ..op };
    leader.run(moved.inventory()).unwrap();
}

#[test]
fn a_grantee_decides_within_its_permissions() {
    let (op, mut leader) = fixture();
    let provider = signing_key(&[7; 32]).unwrap();
    leader
        .run(op.decide(&[], |p, _| {
            let id = p.create_principal(principal_key(&provider));
            p.set_grant(id, vec![ControlPermission::ManageStandbys]);
            Ok(())
        }))
        .unwrap();
    assert_eq!(control::grant(&leader.position.state, 3).unwrap().id, 1);

    // The grantee is no signer of the root. It verifies the control
    // sequence that a signer exported, from the cluster ID it holds.
    let exported = leader.run(op.inventory()).unwrap().control.encoded();
    let exported = ControlSequence::decode(&exported).unwrap();
    let position = verify(&op.cluster, None, &exported).unwrap();
    assert_eq!(position, leader.position);

    let machine = vault::Seed::generate().unwrap();
    let mut proposal = Proposal::new(&position);
    let standby = proposal.create_principal(machine.principal_key());
    proposal.appoint_standby(standby);
    proposal.admit(member_node(&machine, "standby"));
    let mut submission = proposal.finish().unwrap();
    assert_eq!(submission.nodes.len(), 1);
    let status = decision_status(&position, &submission).unwrap();
    assert_eq!(status.outstanding.grantees, [3]);
    assert_eq!(status.outstanding.root, 1);
    let added = sign_decision(&position, &mut submission, &provider).unwrap();
    assert_eq!(roles(&added), [(3, SignatureRole::Grantee)]);
    let status = decision_status(&position, &submission).unwrap();
    assert!(status.authorised);
    assert_eq!(status.outstanding, Outstanding::default());
    assert!(sign_decision(&position, &mut submission, &op.keys.signing).is_err());
    assert_eq!(submission.write.signatures.len(), 1);

    leader.run(submit_decision(&op.client, submission)).unwrap();
    let standbys: Vec<u32> = control::standbys(&leader.position.state)
        .map(|p| p.id)
        .collect();
    assert_eq!(standbys, [standby]);
    assert_eq!(leader.admitted.len(), 1);

    // What the grant does not cover takes the root.
    let position = leader.position.clone();
    let mut proposal = Proposal::new(&position);
    proposal.appoint_distributor(standby);
    let mut submission = proposal.finish().unwrap();
    let status = decision_status(&position, &submission).unwrap();
    assert!(status.outstanding.grantees.is_empty());
    assert!(sign_decision(&position, &mut submission, &provider).is_err());
    assert!(submission.write.signatures.is_empty());
    let added = sign_decision(&position, &mut submission, &op.keys.signing).unwrap();
    assert_eq!(roles(&added), [(1, SignatureRole::Root)]);
    assert!(sign_decision(&position, &mut submission, &provider).is_err());

    // A node for a principal that joins nothing is refused at once.
    let mut proposal = Proposal::new(&position);
    proposal.appoint_distributor(standby);
    proposal.admit(member_node(&machine, "standby"));
    assert!(proposal.finish().is_err());

    // The root revokes the grant, and the grantee signs nothing more.
    leader
        .run(op.decide(&[], |p, _| {
            p.set_grant(3, vec![]);
            Ok(())
        }))
        .unwrap();
    let position = leader.position.clone();
    let mut proposal = Proposal::new(&position);
    proposal.remove_standby(standby).unwrap();
    let mut submission = proposal.finish().unwrap();
    assert!(sign_decision(&position, &mut submission, &provider).is_err());
}

#[test]
fn a_promotion_resumes_from_the_sealed_head_of_the_inventory() {
    let (op, mut leader) = fixture();
    let machine = vault::Seed::generate().unwrap();
    leader
        .run(op.decide(&[], |p, inventory| {
            let standby = p.create_principal(machine.principal_key());
            p.appoint_standby(standby);
            p.admit(member_node(&machine, "standby"));
            assert!(p.promote(1, inventory.head.clone()).is_err());
            assert!(p.remove_standby(standby).is_err());
            Ok(())
        }))
        .unwrap();
    let outgoing = control::leader(&leader.position.state).id;
    assert_eq!(outgoing, 2);

    let stale = leader.head.clone();
    leader.advance_head();
    let behind = leader.run(op.decide(&[], |p, _| p.promote(3, stale.clone())));
    assert!(behind.is_err());
    leader
        .run(op.decide(&[], |p, inventory| p.promote(3, inventory.head.clone())))
        .unwrap();
    let state = &leader.position.state;
    assert_eq!(control::leader(state).id, 3);
    assert_eq!(control::leadership_epoch(state), 2);
    assert!(control::standby_assignment(state, outgoing).is_some());

    // The seal of the next head is by the leader of the new epoch.
    assert!(leader.run(op.inventory()).is_err());
    leader.seed = machine;
    leader.advance_head();
    let inventory = leader.run(op.inventory()).unwrap();
    assert_eq!(control::leader(&inventory.position.state).id, 3);

    // The outgoing leader leaves: it holds no assignment afterwards.
    let returning = vault::Seed::generate().unwrap();
    leader
        .run(op.decide(&[], |p, inventory| {
            let next = p.create_principal(returning.principal_key());
            p.set_leader(next, inventory.head.clone());
            p.admit(member_node(&returning, "next"));
            Ok(())
        }))
        .unwrap();
    let state = &leader.position.state;
    assert_eq!(control::leader(state).id, 4);
    assert!(!control::is_member(state, 3));
    assert_eq!(leader.admitted.len(), 2);
}

#[test]
fn a_write_of_the_root_collects_two_signatures_and_is_rebuilt_on_a_new_head() {
    let ([a, b, c], mut leader) = three();
    let inventory = leader.run(a.inventory()).unwrap();
    let position = &inventory.position;
    let mut write = inventory.admit_admin("Ada".into(), vec![1; 32], passkey());
    assert_eq!(write.header.author, 1);
    assert_eq!(write.header.author_time, NOW);
    assert_eq!(
        write_status(position, &write).unwrap(),
        WriteStatus {
            operation_id: operation::ADMIT_ADMIN,
            signed: vec![],
            missing: 2,
            unsigned: vec![1, 2, 3],
        }
    );
    assert!(sign_write(position, &mut write, &root().signing).is_err());
    assert_eq!(
        sign_write(position, &mut write, &c.keys.signing).unwrap(),
        3
    );
    assert!(sign_write(position, &mut write, &c.keys.signing).is_err());
    let short = write.clone();
    assert!(leader.run(submit_write(&a.client, short)).is_err());
    assert!(leader.written.is_empty());

    // The second signer reads the file on its own device.
    let file = write_file(std::slice::from_ref(&write));
    assert!(file.starts_with("write ") && file.ends_with('\n'));
    assert_eq!(file.lines().count(), 1);
    let theirs = leader.run(a.inventory()).unwrap().position;
    let SignerFile::Writes(writes) = read_file(&file).unwrap() else {
        panic!()
    };
    let [mut write] = <[ProposedWrite; 1]>::try_from(writes).unwrap();
    assert_eq!(sign_write(&theirs, &mut write, &a.keys.signing).unwrap(), 1);
    assert_eq!(
        write_status(&theirs, &write).unwrap(),
        WriteStatus {
            operation_id: operation::ADMIT_ADMIN,
            signed: vec![1, 3],
            missing: 0,
            unsigned: vec![2],
        }
    );
    let mut forged = write.clone();
    forged.header.author_time += 1;
    assert!(write_status(&theirs, &forged).is_err());

    // Another decision lands first. The leader refuses the write as
    // stale, and so does a signer that verified the new head.
    leader.interruptions = 1;
    let refusal = leader
        .run(submit_write(&a.client, write.clone()))
        .unwrap_err();
    assert!(is_stale(&refusal));
    assert!(leader.written.is_empty());
    let inventory = leader.run(b.inventory()).unwrap();
    let position = &inventory.position;
    assert!(is_stale(&write_status(position, &write).unwrap_err()));
    assert!(is_stale(
        &sign_write(position, &mut write, &b.keys.signing).unwrap_err()
    ));

    let mut rebuilt = inventory.rebuilt(&write);
    assert_eq!(rebuilt.mutations, write.mutations);
    assert_eq!(rebuilt.header.author, 2);
    assert_ne!(rebuilt.header.nonce, write.header.nonce);
    assert!(rebuilt.signature.is_none());
    assert_eq!(
        sign_write(position, &mut rebuilt, &b.keys.signing).unwrap(),
        2
    );
    assert_eq!(
        sign_write(position, &mut rebuilt, &a.keys.signing).unwrap(),
        1
    );
    assert_eq!(write_status(position, &rebuilt).unwrap().signed, [1, 2]);
    leader
        .run(submit_write(&c.client, rebuilt.clone()))
        .unwrap();
    assert_eq!(leader.written, [rebuilt]);
}

#[test]
fn one_call_admits_an_admin_and_starts_again_on_a_stale_refusal() {
    let (op, mut leader) = fixture();
    leader.interruptions = 2;
    let material = passkey();
    leader
        .run(op.admit_admin("Ada", &[1; 32], &material))
        .unwrap();
    assert_eq!(leader.position.control_seq, 3);
    assert_eq!(leader.written.len(), 1);
    assert_eq!(leader.written[0].header.author, 3);
    let admits = leader.served().into_iter().filter(|name| *name == "admit");
    assert_eq!(admits.count(), 3);

    leader.interruptions = ATTEMPTS;
    let error = leader
        .run(op.admit_admin("Bea", &[2; 32], &material))
        .unwrap_err();
    assert!(is_stale(&error));
    assert_eq!(leader.written.len(), 1);

    let ([a, _, _], mut leader) = three();
    let error = leader
        .run(a.admit_admin("Ada", &[1; 32], &material))
        .unwrap_err();
    assert!(error.to_string().contains("1 more signatures of the root"));
    assert!(!leader.served().contains(&"admit"));
}

#[test]
fn the_root_replaces_the_keys_of_an_admin_that_the_leader_lists() {
    let (op, mut leader) = fixture();
    let material = passkey();
    leader
        .run(op.admit_admin("Ada", &[1; 32], &material))
        .unwrap();
    leader.served();
    let admins = leader.run(op.root_admins()).unwrap();
    assert_eq!(
        leader.served(),
        [
            "methods",
            "inventory",
            "inventory proof",
            "admins",
            "admins proof"
        ]
    );
    let inventory = leader.run(op.inventory()).unwrap();
    assert_eq!(admins.len(), 1);
    assert_eq!(admins[0].name, "Ada");

    // The old key is revoked and the new one created.
    let write = inventory.recover_admin(&admins[0], passkey()).unwrap();
    assert_eq!(write.header.operation_id, operation::RECOVER_ROOT_ADMIN);
    assert_eq!(write.header.author, 1);
    let kinds: Vec<_> = write.mutations.iter().map(|m| m.header.kind).collect();
    assert_eq!(kinds, [MutationKind::Update, MutationKind::Create]);
    let mut renamed = admins[0].clone();
    renamed.name = "Bea".into();
    assert!(inventory.recover_admin(&renamed, passkey()).is_err());

    leader.interruptions = 1;
    leader.run(op.recover_admin(&admins[0], &material)).unwrap();
    assert_eq!(leader.written.len(), 2);
    let header = &leader.written[1].header;
    assert_eq!(header.operation_id, operation::RECOVER_ROOT_ADMIN);
    assert_eq!(header.author, 2);

    let stranger = Operator { keys: root(), ..op };
    assert!(leader.run(stranger.root_admins()).is_err());
    assert_eq!(leader.served().last(), Some(&"methods"));
}

/// Keys 1 and 2 and the first guard version, each with a copy for the
/// recipients of the founding root, and key 3 with a copy under the same
/// reference that no phrase of the root opens.
fn with_keys(leader: &mut Leader) {
    leader.establish(1, Scope::Ingress);
    leader.establish(2, Scope::Space(SpaceNumber(4)));
    leader.establish_guard();
    let lost = Share::generate(SUITE).unwrap();
    let cluster = leader.cluster();
    let key = lost.context(None, cluster, 3, Scope::Space(SpaceNumber(5)), 1);
    leader.keys.push(key.unwrap().key);
    let mut elsewhere = control::custody_recipient(&leader.position.state).clone();
    elsewhere.value.wrapping_key = root().custody.wrapping_key();
    leader.seal_key(&elsewhere, 3, &lost);
}

#[test]
fn check_recovery_reports_what_a_phrase_opens_and_what_it_does_not() {
    let ([a, b, _], mut leader) = three();
    with_keys(&mut leader);
    let inventory = leader.run(a.inventory()).unwrap();
    assert_eq!(inventory.coverage, leader.coverage());
    assert!(inventory.work.is_empty());
    let checks = leader.run(a.check_recovery(&inventory)).unwrap();
    assert_eq!(
        checks,
        [
            RecoveryCheck {
                recipient: reference(2, 1),
                current: true,
                keys: vec![],
                keys_unopened: vec![],
                guard_keys: vec![1],
                guard_keys_unopened: vec![],
            },
            RecoveryCheck {
                recipient: reference(1, 1),
                current: true,
                keys: vec![1, 2],
                keys_unopened: vec![3],
                guard_keys: vec![],
                guard_keys_unopened: vec![],
            },
        ]
    );
    assert_eq!(
        leader.served(),
        [
            "methods",
            "inventory",
            "inventory proof",
            "copies",
            "copies proof",
            "copies",
            "copies proof"
        ]
    );

    // Another signer holds no recovery key of this cluster.
    let inventory = leader.run(b.inventory()).unwrap();
    let checks = leader.run(b.check_recovery(&inventory)).unwrap();
    assert_eq!(checks.len(), 2);
    assert_eq!(checks[0].guard_keys_unopened, [1]);
    assert_eq!(checks[1].keys_unopened, [1, 2, 3]);
    assert!(checks.iter().all(|check| check.keys.is_empty()));
    assert!(checks.iter().all(|check| check.guard_keys.is_empty()));

    // A copy that the leader withholds or damages does not open.
    leader.copies.remove(1);
    let CustodialKeyRecovery { redacted, .. } = &mut leader.copies[0];
    let datamodel::partitions::redacted::CustodialKeyRecoveryMaterial::Standard(sealed) =
        &mut redacted.material
    else {
        panic!()
    };
    sealed.wrapped_private_key.ciphertext.0[0] ^= 1;
    let checks = leader.run(a.check_recovery(&inventory)).unwrap();
    assert_eq!(checks[1].keys_unopened, [1, 2, 3]);
    assert_eq!(checks[0].guard_keys, [1]);

    // The leader answers with a copy that was not asked for.
    let mut other = leader.guard_copies[0].clone();
    other.unredacted.guard_key_id = 2;
    leader.guard_copies.push(other);
    leader.guard_keys.push(GuardKey {
        id: 2,
        version: PositiveU32(2),
        commitment: None,
    });
    let inventory = leader.run(a.inventory()).unwrap();
    let asked = a.recovery_copies(&inventory, reference(2, 1), vec![], vec![1, 2]);
    assert_eq!(leader.run(asked).unwrap().guard_keys.len(), 2);
    leader.guard_copies[1].unredacted.recipient = reference(2, 2);
    leader.guard_copies[1].unredacted.guard_key_id = 1;
    let mut inventory = inventory;
    inventory.coverage.guard_keys[0].copies = vec![reference(2, 2)];
    let stranger = Operator {
        client: a.client.clone(),
        cluster: a.cluster,
        checkpoint: None,
        keys: root(),
    };
    assert!(leader.run(stranger.check_recovery(&inventory)).is_err());
}

#[test]
fn a_recipient_key_rotates_then_the_operator_rewraps_and_retires_the_old_copies() {
    let phrase = Phrase::generate().unwrap();
    let (op, mut leader) = founded_by(&phrase);
    with_keys(&mut leader);
    let before = leader.run(op.inventory()).unwrap();
    assert!(before.coverage.keys.iter().all(|key| key.current));
    let nothing = leader.run(op.rewrap(&before)).unwrap();
    assert!(nothing.writes.is_empty());
    assert!(nothing.keys_left.is_empty());

    // The operator keeps the private half before the decision goes out.
    let mut kept = None;
    leader
        .run(op.decide(&[], |p, _| {
            kept = Some(p.rotate_recipient(Purpose::Custody)?);
            Ok(())
        }))
        .unwrap();
    let (old, new) = (reference(1, 1), reference(1, 2));
    let inventory = leader.run(op.inventory()).unwrap();
    assert_eq!(inventory.coverage.custody, new);
    assert_eq!(inventory.coverage.guard, reference(2, 1));
    assert!(inventory.coverage.keys.iter().all(|key| !key.current));
    assert!(inventory.coverage.guard_keys[0].current);
    assert_eq!(inventory.work.len(), 3);

    // No holder is left. The phrase opens the copies of the old reference
    // and seals them to the new key, which it does not hold.
    let made = leader.run(op.rewrap(&inventory)).unwrap();
    assert_eq!(made.keys, [1, 2]);
    assert_eq!(made.keys_left, [3]);
    assert!(made.guard_keys.is_empty() && made.guard_keys_left.is_empty());
    let [write] = made.writes.as_slice() else {
        panic!("two copies fit one write")
    };
    assert_eq!(write.header.operation_id, operation::REWRAP_RECOVERY);
    assert_eq!(write.mutations.len(), 2);
    assert_eq!(leader.copies.len(), 3);

    leader.interruptions = 1;
    let made = leader.run(op.rewrap_recovery()).unwrap();
    assert_eq!(made.keys, [1, 2]);
    assert_eq!(leader.copies.len(), 5);
    assert_eq!(leader.written.len(), 1);
    assert_eq!(leader.written[0].header.author, 3);
    let again = leader.run(op.rewrap_recovery()).unwrap();
    assert!(again.writes.is_empty() && again.keys.is_empty());
    assert_eq!(again.keys_left, [3]);
    assert_eq!(leader.written.len(), 1);

    let inventory = leader.run(op.inventory()).unwrap();
    let coverage = &inventory.coverage;
    assert_eq!(coverage.keys[0].copies, [old.clone(), new.clone()]);
    assert!(coverage.keys[0].current && coverage.keys[1].current);
    assert!(!coverage.keys[2].current);
    let opened = |checks: Vec<RecoveryCheck>, recipient: &WrappingKeyRef| {
        let check = checks.into_iter().find(|c| c.recipient == *recipient);
        check.unwrap().keys
    };
    let checks = leader.run(op.check_recovery(&inventory)).unwrap();
    assert_eq!(opened(checks.clone(), &old), [1, 2]);
    assert!(opened(checks.clone(), &new).is_empty());
    assert_eq!(unrecovered(&inventory, &checks).keys, [1, 2, 3]);
    let mut holder = Operator {
        client: op.client.clone(),
        cluster: op.cluster,
        checkpoint: None,
        keys: RootKeys::of(&phrase),
    };
    holder.hold(Purpose::Custody, kept.unwrap());
    let checks = leader.run(holder.check_recovery(&inventory)).unwrap();
    assert!(opened(checks.clone(), &old).is_empty());
    assert_eq!(opened(checks.clone(), &new), [1, 2]);
    let guard = checks.iter().find(|c| c.recipient == reference(2, 1));
    assert_eq!(guard.unwrap().guard_keys, [1]);
    let left = Material {
        keys: vec![3],
        guard_keys: vec![],
    };
    assert_eq!(unrecovered(&inventory, &checks), left);

    // Retiring is a request of its own. The current copies stay, and so
    // does the only copy of key 3.
    for other in [new.clone(), reference(2, 1), reference(1, 7)] {
        assert!(leader.run(holder.retire(&inventory, other)).is_err());
    }
    let writes = leader.run(holder.retire(&inventory, old.clone())).unwrap();
    let [write] = <[ProposedWrite; 1]>::try_from(writes).unwrap();
    assert_eq!(write.header.operation_id, operation::RETIRE_RECOVERY_COPIES);
    assert_eq!(write.mutations.len(), 2);
    assert_eq!(leader.copies.len(), 5);

    let mut last = write.clone();
    last.mutations[0].header.entity_id = leader.copies[2].unredacted.id;
    sign_write(&inventory.position, &mut last, &op.keys.signing).unwrap();
    assert!(leader.run(submit_write(&op.client, last)).is_err());
    let mut current = write;
    current.mutations[0].header.entity_id = leader.copies[4].unredacted.id;
    sign_write(&inventory.position, &mut current, &op.keys.signing).unwrap();
    assert!(leader.run(submit_write(&op.client, current)).is_err());
    assert_eq!(leader.copies.len(), 5);

    let retired = leader.run(holder.retire_recovery_copies(old.clone()));
    assert_eq!(retired.unwrap(), 2);
    let left: Vec<_> = leader.copies.iter().map(|copy| &copy.unredacted).collect();
    assert_eq!(left.len(), 3);
    assert_eq!((left[0].key_id, &left[0].recipient), (3, &old));
    assert!(left[1..].iter().all(|copy| copy.recipient == new));
    assert!(leader.run(holder.retire_recovery_copies(old)).is_err());
    assert_eq!(leader.copies.len(), 3);
}

#[test]
fn copies_are_retired_only_by_a_device_that_opens_the_current_ones() {
    let (op, mut leader) = fixture();
    leader.establish(1, Scope::Ingress);
    let share = leader.establish(2, Scope::Space(SpaceNumber(4)));
    let mut kept = None;
    leader
        .run(op.decide(&[], |p, _| {
            kept = Some(p.rotate_recipient(Purpose::Custody)?);
            Ok(())
        }))
        .unwrap();
    leader.run(op.rewrap_recovery()).unwrap();
    let (old, new) = (reference(1, 1), reference(1, 2));

    // The phrase opens the old copies alone, whatever the leader flags.
    let refused = leader.run(op.retire_recovery_copies(old.clone()));
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("custodial keys 1, 2,"), "{refused}");
    assert_eq!(leader.copies.len(), 4);

    // Nor does the new key open a copy that the leader sealed to another
    // key under the current reference.
    let mut holder = op;
    let phrase = holder.keys.custody.wrapping_key();
    holder.hold(Purpose::Custody, kept.unwrap());
    let current = leader.copies.pop().unwrap();
    assert_eq!(current.unredacted.recipient, new);
    assert_eq!(current.unredacted.key_id, 2);
    let mut elsewhere = control::custody_recipient(&leader.position.state).clone();
    elsewhere.value.wrapping_key = phrase;
    leader.seal_key(&elsewhere, 2, &share);
    let refused = leader.run(holder.retire_recovery_copies(old.clone()));
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("custodial keys 2,"), "{refused}");
    assert_eq!(leader.copies.len(), 4);

    leader.copies.pop();
    leader.copies.push(current);
    let retired = leader.run(holder.retire_recovery_copies(old));
    assert_eq!(retired.unwrap(), 2);
    assert_eq!(leader.copies.len(), 2);
}

#[test]
fn a_current_copy_opens_under_the_recipient_of_the_verified_state() {
    let (op, mut leader) = fixture();
    let share = leader.establish(1, Scope::Ingress);
    leader
        .run(op.decide(&[], |p, _| {
            p.rotate_recipient(Purpose::Custody)?;
            Ok(())
        }))
        .unwrap();
    // The leader seals the key to the phrase and says that it is current.
    let mut elsewhere = control::custody_recipient(&leader.position.state).clone();
    elsewhere.value.wrapping_key = op.keys.custody.wrapping_key();
    leader.seal_key(&elsewhere, 1, &share);
    let inventory = leader.run(op.inventory()).unwrap();
    assert!(inventory.coverage.keys[0].current);
    let checks = leader.run(op.check_recovery(&inventory)).unwrap();
    assert_eq!(unrecovered(&inventory, &checks).keys, [1]);
}

#[test]
fn the_writes_of_many_copies_go_through_a_file_that_can_be_sent_again() {
    let ([a, b, _], mut leader) = three();
    for id in 1..=400 {
        leader.establish(id, Scope::Space(SpaceNumber(id)));
    }
    let position = leader.position.clone();
    let mut proposal = Proposal::new(&position);
    let kept = proposal.rotate_recipient(Purpose::Custody).unwrap();
    let mut submission = proposal.finish().unwrap();
    for op in [&a, &b] {
        sign_decision(&position, &mut submission, &op.keys.signing).unwrap();
    }
    leader.run(submit_decision(&a.client, submission)).unwrap();

    let through_a_file = |writes: Vec<ProposedWrite>, at: &Verified| {
        let mut file = write_file(&writes);
        assert_eq!(file.lines().count(), writes.len());
        for op in [&a, &b] {
            let SignerFile::Writes(mut writes) = read_file(&file).unwrap() else {
                panic!()
            };
            sign_writes(at, &mut writes, &op.keys.signing).unwrap();
            file = write_file(&writes);
        }
        let SignerFile::Writes(writes) = read_file(&file).unwrap() else {
            panic!()
        };
        writes
    };
    let guest = |leader: &mut Leader| {
        let (client, driver) = Client::connect();
        leader.driver = driver;
        client
    };
    let inventory = leader.run(a.inventory()).unwrap();
    let at = &inventory.position;
    let made = leader.run(a.rewrap(&inventory)).unwrap();
    assert_eq!(made.keys.len(), 400);
    assert_eq!(made.writes.len(), 2);
    let writes = through_a_file(made.writes, at);
    let status = writes_status(at, &writes).unwrap();
    assert_eq!((status.signed, status.missing), (vec![1, 2], 0));
    let mut uneven = writes.clone();
    uneven[1].signature = None;
    assert!(writes_status(at, &uneven).is_err());
    assert!(writes_status(at, &[]).is_err());

    // The first submission stops after one write.
    let client = guest(&mut leader);
    leader
        .run(submit_write(&client, writes[0].clone()))
        .unwrap();
    let held = leader.copies.len();
    let client = guest(&mut leader);
    let sent = leader
        .run(submit_writes(&client, writes.clone(), idle))
        .unwrap();
    let (accepted, repeated) = (1, 1);
    assert_eq!(sent, Submitted { accepted, repeated });
    assert!(held < leader.copies.len());
    assert_eq!(leader.copies.len(), 800);
    let sent = leader.run(submit_writes(&client, writes, idle)).unwrap();
    let (accepted, repeated) = (0, 2);
    assert_eq!(sent, Submitted { accepted, repeated });

    // Another refusal ends the submission and says how far it came.
    let refused = leader
        .run(submit_writes(&client, uneven, idle))
        .unwrap_err();
    let refused = refused.to_string();
    assert!(refused.contains("took 1 of the 2 writes"), "{refused}");
    assert_eq!(leader.copies.len(), 800);

    let mut holder = Operator {
        client: guest(&mut leader),
        cluster: a.cluster,
        checkpoint: None,
        keys: RootKeys {
            signing: a.keys.signing.clone(),
            ..root()
        },
    };
    holder.hold(Purpose::Custody, kept);
    let inventory = leader.run(holder.inventory()).unwrap();
    let writes = leader.run(holder.retire(&inventory, reference(1, 1)));
    let writes = through_a_file(writes.unwrap(), &inventory.position);
    let client = guest(&mut leader);
    let sent = leader
        .run(submit_writes(&client, writes.clone(), idle))
        .unwrap();
    assert_eq!((sent.accepted, sent.repeated), (writes.len(), 0));
    assert_eq!(leader.copies.len(), 400);
    let sent = leader
        .run(submit_writes(&client, writes.clone(), idle))
        .unwrap();
    assert_eq!((sent.accepted, sent.repeated), (0, writes.len()));
}

#[test]
fn a_file_of_more_writes_than_the_leader_takes_at_once_waits_for_its_turns() {
    let ([a, b, _], mut leader) = three();
    let mut proposal = Proposal::new(&leader.position);
    proposal.rotate_recipient(Purpose::Custody).unwrap();
    let mut submission = proposal.finish().unwrap();
    for id in 1..=12 {
        leader.establish(id, Scope::Space(SpaceNumber(id)));
    }
    for op in [&a, &b] {
        sign_decision(&leader.position, &mut submission, &op.keys.signing).unwrap();
    }
    leader.run(submit_decision(&a.client, submission)).unwrap();
    let inventory = leader.run(a.inventory()).unwrap();
    let made = leader.run(a.rewrap(&inventory)).unwrap();
    let mut writes: Vec<_> = made.writes[0]
        .mutations
        .iter()
        .map(|copy| ProposedWrite {
            mutations: vec![copy.clone()],
            ..made.writes[0].clone()
        })
        .collect();
    for op in [&a, &b] {
        sign_writes(&inventory.position, &mut writes, &op.keys.signing).unwrap();
    }

    let pauses = Cell::new(0);
    let pause = || {
        pauses.set(pauses.get() + 1);
        idle()
    };
    leader.turns = 3;
    let sent = leader.run(submit_writes(&a.client, writes.clone(), pause));
    let (accepted, repeated) = (12, 0);
    assert_eq!(sent.unwrap(), Submitted { accepted, repeated });
    assert_eq!((pauses.get(), leader.copies.len()), (9, 24));

    // A repetition gets past the writes that the leader took before.
    let sent = leader.run(submit_writes(&a.client, writes.clone(), pause));
    let (accepted, repeated) = (0, 12);
    assert_eq!(sent.unwrap(), Submitted { accepted, repeated });

    // A leader that stays busy ends the submission.
    (leader.turns, leader.refill) = (0, 0);
    let refused = leader
        .run(submit_writes(&a.client, writes, idle))
        .unwrap_err();
    assert!(refused.to_string().contains("took 0 of the 12 writes"));
}

/// The pause of a submission that has its turns.
async fn idle() {}

#[test]
fn a_write_of_deletes_stays_below_the_limits_of_a_guest() {
    let ([a, _, _], mut leader) = three();
    let inventory = leader.run(a.inventory()).unwrap();
    let deletes = (0..5_000).map(|id| datamodel::operations::Mutation::Delete {
        entity_type: EntityType::CustodialKeyRecovery,
        id: u64::MAX - id,
        version: 2,
    });
    let writes = inventory.writes(operation::RETIRE_RECOVERY_COPIES, deletes);
    let count: usize = writes.iter().map(|write| write.mutations.len()).sum();
    assert_eq!(count, 5_000);
    for write in &writes {
        assert!(write.mutations.len() <= 1_024);
        assert!(write.encoded().len() < protocol::framing::GUEST_LIMIT / 2);
    }
}

#[test]
fn a_recovery_key_is_kept_as_bytes_or_as_the_phrase_that_derives_it() {
    let phrase = Phrase::generate().unwrap();
    let words = format!("{}\n", *phrase.words());
    for (purpose, derived) in [
        (Purpose::Custody, phrase.custody_recovery()),
        (Purpose::Guard, phrase.guard_recovery()),
    ] {
        assert_eq!(recovery_key(purpose, words.as_bytes()), Some(derived));
        assert_eq!(*recovery_key(purpose, &[7; 32]).unwrap(), [7; 32]);
        for other in [&[7; 31][..], &[7; 33], b"", b"twelve words"] {
            assert!(recovery_key(purpose, other).is_none());
        }
    }
}

#[test]
fn the_phrase_of_a_signer_that_left_opens_its_copies_beside_a_current_one() {
    let phrase = Phrase::generate().unwrap();
    let (op, mut leader) = founded_by(&phrase);
    leader.establish(1, Scope::Ingress);
    leader.establish_guard();
    let next = root();
    let before = leader.position.clone();
    let both = [Purpose::Custody, Purpose::Guard];
    let of = |signer| both.map(|purpose| Stranded { purpose, signer });
    assert_eq!(stranded(&before, Some(&op.keys), &[1]), of(Some(1)));
    assert_eq!(stranded(&before, Some(&next), &[1]), of(None));
    assert_eq!(stranded(&before, None, &[1]), of(None));
    assert_eq!(stranded(&before, Some(&op.keys), &[]), []);
    let incoming = [next.signing.clone()];
    leader
        .run(op.decide(&incoming, |p, _| {
            let id = p.create_principal(next.signing_key());
            p.root.signers = vec![id];
            p.delete_principal(1)
        }))
        .unwrap();
    assert!(leader.run(op.inventory()).is_err());

    let mut operator = Operator { keys: next, ..op };
    let inventory = leader.run(operator.inventory()).unwrap();
    let checks = leader.run(operator.check_recovery(&inventory)).unwrap();
    let lost = unrecovered(&inventory, &checks);
    assert_eq!(lost.to_string(), "custodial keys 1 and guard keys 1");
    for purpose in both {
        let key = recovery_key(purpose, phrase.words().as_bytes()).unwrap();
        operator.hold(purpose, key);
    }
    let checks = leader.run(operator.check_recovery(&inventory)).unwrap();
    assert!(unrecovered(&inventory, &checks).is_empty());
}

#[test]
fn a_rotation_leaves_no_recovery_key_with_a_phrase() {
    let ([a, b, _], mut leader) = three();
    let position = leader.position.clone();
    // Another signer cannot tell whose phrase the founding root took.
    let unknown = stranded(&position, Some(&b.keys), &[1]);
    assert!(unknown.iter().all(|found| found.signer.is_none()));
    assert_eq!(unknown.len(), 2);
    assert_eq!(stranded(&position, Some(&b.keys), &[2]), []);
    assert_eq!(stranded(&position, Some(&a.keys), &[2, 3]), []);
    leader.decide(|d| {
        d.replace_recipient_key(1, root().custody.wrapping_key());
    });
    let left = stranded(&leader.position, Some(&a.keys), &[1]);
    let (purpose, signer) = (Purpose::Guard, Some(1));
    assert_eq!(left, [Stranded { purpose, signer }]);
}

/// The lines of a file, read as another signer reads it.
fn changes(leader: &mut Leader, operator: &Operator, writes: &[ProposedWrite]) -> Vec<String> {
    let SignerFile::Writes(writes) = read_file(&write_file(writes)).unwrap() else {
        panic!()
    };
    let inventory = leader.run(operator.inventory()).unwrap();
    writes_status(&inventory.position, &writes).unwrap();
    let stated = leader.run(operator.stated(&inventory, &writes)).unwrap();
    report::write_changes(&inventory.position, &writes, &stated)
}

#[test]
fn a_signer_is_shown_whom_a_write_admits_or_recovers() {
    let (op, mut leader) = fixture();
    let inventory = leader.run(op.inventory()).unwrap();
    let ed25519 = |byte| {
        UserKeyMaterial::ExternalSigningKey(datamodel::entities::core::ExternalSigningKey {
            public_key: [byte; 32],
        })
    };
    let fingerprint = |key: &[u8]| hex(ring::digest::digest(&ring::digest::SHA256, key).as_ref());
    let name = "Ada\n+ Write trust";
    let write = inventory.admit_admin(name.into(), vec![1; 32], ed25519(0xab));
    assert_eq!(
        changes(&mut leader, &op, std::slice::from_ref(&write)),
        [
            r#"Creates the user "Ada\n+ Write trust" as a cluster admin, under an ID that the leader gives"#.to_owned(),
            format!(
                r#"Sign-in key of "Ada\n+ Write trust": Ed25519 key {}, SHA-256 fingerprint {}"#,
                "ab".repeat(32),
                fingerprint(&[0xab; 32])
            ),
        ]
    );

    // A write of another form is shown as it is, mutation by mutation.
    let mut wider = write.clone();
    wider.mutations.push(write.mutations[2].clone());
    let shown = changes(&mut leader, &op, &[wider]);
    assert_eq!(shown.len(), 4);
    assert!(
        shown
            .iter()
            .all(|line| line.starts_with("NOT RECOGNISED: Create"))
    );
    assert!(shown[3].contains(&"ab".repeat(32)));

    leader
        .run(op.admit_admin("Ada", &[1; 32], &passkey()))
        .unwrap();
    let admins = leader.run(op.root_admins()).unwrap();
    let recover = inventory.recover_admin(&admins[0], ed25519(0xcd)).unwrap();
    let passkey = fingerprint(&[2; 65]);
    let shown = changes(&mut leader, &op, std::slice::from_ref(&recover));
    assert_eq!(
        shown,
        [
            r#"Recovers the cluster admin "Ada", user 1, as the leader names it"#.to_owned(),
            format!("Revokes sign-in key 1 of user 1: passkey with SHA-256 fingerprint {passkey}"),
            format!(
                "New sign-in key of user 1: Ed25519 key {}, SHA-256 fingerprint {}",
                "cd".repeat(32),
                fingerprint(&[0xcd; 32])
            ),
        ]
    );
    let mut elsewhere = recover.clone();
    elsewhere.mutations[1] = {
        let mut key = UserKey::decode(recover.mutations[1].body.payload.as_deref().unwrap());
        let key = key.as_mut().unwrap();
        key.user_id = 9;
        datamodel::operations::Mutation::Create(key.clone().into()).into()
    };
    let shown = changes(&mut leader, &op, &[elsewhere]);
    assert!(shown[0].starts_with("Of no cluster admin"), "{shown:?}");
    assert!(shown[2].starts_with("New sign-in key of user 9: Ed25519 key"));
}

#[test]
fn a_signer_is_shown_the_material_and_the_recipient_of_recovery_copies() {
    let (op, mut leader) = fixture();
    with_keys(&mut leader);
    let mut kept = vec![];
    leader
        .run(op.decide(&[], |p, _| {
            for purpose in [Purpose::Custody, Purpose::Guard] {
                kept.push(p.rotate_recipient(purpose)?);
            }
            Ok(())
        }))
        .unwrap();
    let inventory = leader.run(op.inventory()).unwrap();
    let made = leader.run(op.rewrap(&inventory)).unwrap();
    let shown = [
        "New recovery copies of custodial keys 1, 2 for recipient 1 version 2, the current \
         custody recipient",
        "New recovery copies of guard keys 1 for recipient 2 version 2, the current guard \
         recipient",
    ];
    assert_eq!(changes(&mut leader, &op, &made.writes), shown);
    let mut elsewhere = made.writes.clone();
    let copy = &mut elsewhere[0].mutations[0];
    let mut stated = CustodialKeyRecovery::decode(copy.body.payload.as_deref().unwrap()).unwrap();
    stated.unredacted.recipient = reference(7, 1);
    *copy = datamodel::operations::Mutation::Create(stated.into()).into();
    elsewhere[0].mutations[1].header.source_id = 5;
    let shown = changes(&mut leader, &op, &elsewhere);
    assert!(
        shown.contains(
            &"New recovery copies of custodial keys 1 for recipient 7 version 1, not the current \
          custody recipient"
                .to_owned()
        )
    );
    assert!(shown.last().unwrap().starts_with("NOT RECOGNISED: Create"));

    leader.run(op.rewrap_recovery()).unwrap();
    let mut holder = op;
    for (purpose, secret) in [Purpose::Custody, Purpose::Guard].into_iter().zip(kept) {
        holder.hold(purpose, secret);
    }
    let inventory = leader.run(holder.inventory()).unwrap();
    let mut writes = leader
        .run(holder.retire(&inventory, reference(1, 1)))
        .unwrap();
    let shown = "Deletes the recovery copies of custodial keys 1 (copy 1), 2 (copy 2) for \
                 recipient 1 version 1, not the current custody recipient";
    assert_eq!(changes(&mut leader, &holder, &writes), [shown]);
    writes[0].mutations[1].header.entity_id = 77;
    let shown = changes(&mut leader, &holder, &writes);
    assert_eq!(
        shown[1],
        "Deletes the recovery copies 77 of custodial keys, which this device has not read from \
         the leader"
    );
}

#[test]
fn a_signer_is_shown_the_keys_the_nodes_and_the_block_of_a_decision() {
    let (op, mut leader) = fixture();
    let inventory = leader.run(op.inventory()).unwrap();
    let position = &inventory.position;
    let machine = vault::Seed::generate().unwrap();
    let mut proposal = Proposal::new(position);
    let next = proposal.create_principal(machine.principal_key());
    proposal.set_leader(next, inventory.head.clone());
    proposal.admit(member_node(&machine, "next\nSigned by"));
    let guard = proposal.rotate_recipient(Purpose::Guard).unwrap();
    let guard =
        custody::RecoverySecret::new(datamodel::control::WrappingScheme::MlKem768X25519, guard);
    let submission = proposal.finish().unwrap();
    let shown = report::decision_changes(position, &submission).unwrap();
    let key = hex(&machine.principal_key().public_key);
    let head = &inventory.head;
    for line in [
        format!(
            "+ Recipient 2: version 2, ml-kem-768-x25519 {}",
            hex(&guard.wrapping_key().public_key)
        ),
        format!("+ Principal {next}: ed25519 {key}"),
        format!(
            "The leader resumes from block {}, write {}, core head {}, reported head {}",
            head.block_seq,
            head.write_seq,
            hex(&head.core_head_hash),
            hex(&head.reported_head_hash)
        ),
        format!(r#"Admits the control-only node "next\nSigned by" at 10.0.0.4, signing key {key}"#),
    ] {
        assert!(shown.contains(&line), "{line} is not in {shown:#?}");
    }
}

#[test]
fn a_new_recipient_takes_over_and_a_guard_copy_follows_it() {
    let (mut op, mut leader) = fixture();
    with_keys(&mut leader);
    let mut kept = None;
    leader
        .run(op.decide(&[], |p, _| {
            kept = Some(p.select_new_recipient(Purpose::Guard)?);
            Ok(())
        }))
        .unwrap();
    let state = &leader.position.state;
    assert_eq!(state.recovery_policy.value.guard, 3);
    assert_eq!(state.recovery_policy.value.custody, 1);
    assert_eq!(state.wrapping_recipients.len(), 3);

    let made = leader.run(op.rewrap_recovery()).unwrap();
    assert_eq!(made.guard_keys, [1]);
    assert!(made.keys.is_empty() && made.keys_left.is_empty());
    assert_eq!(leader.guard_copies.len(), 2);
    assert_eq!(leader.guard_copies[1].unredacted.recipient, reference(3, 1));
    let refused = leader.run(op.retire_recovery_copies(reference(2, 1)));
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("guard keys 1,"), "{refused}");
    op.hold(Purpose::Guard, kept.unwrap());
    let retired = leader.run(op.retire_recovery_copies(reference(2, 1)));
    assert_eq!(retired.unwrap(), 1);
    assert_eq!(leader.guard_copies.len(), 1);

    let inventory = leader.run(op.inventory()).unwrap();
    let checks = leader.run(op.check_recovery(&inventory)).unwrap();
    assert_eq!(checks[0].recipient, reference(3, 1));
    assert_eq!(checks[0].guard_keys, [1]);

    // The recipient that the policy left goes with a decision of its own.
    leader
        .run(op.decide(&[], |p, _| {
            assert!(p.delete_recipient(9).is_err());
            assert!(
                p.replace_recipient_key(9, root().guard.wrapping_key())
                    .is_err()
            );
            p.delete_recipient(2)
        }))
        .unwrap();
    assert_eq!(leader.position.state.wrapping_recipients.len(), 2);
}

#[test]
fn a_stale_refusal_refreshes_the_head_of_a_cluster_ca_without_sending_the_phrase() {
    let phrase = Phrase::generate().unwrap();
    let (op, mut leader) = founded_by(&phrase);
    leader.interruptions = 1;
    let fingerprint = leader.run(op.rotate_cluster_ca()).unwrap();
    assert_eq!(fingerprint, leader.next_ca);
    let identity = &leader.position.state.cluster_identity.value;
    assert_eq!(identity.cluster_ca_fingerprint, fingerprint);
    assert_eq!(leader.position.control_seq, 3);
    assert_eq!(leader.position.history.retired_ca_fingerprints, [[8; 32]]);
    assert_eq!(
        leader.served(),
        [
            "methods",
            "inventory",
            "inventory proof",
            "ca",
            "ca decision",
            "methods",
            "inventory",
            "inventory proof",
            "ca",
            "ca decision"
        ]
    );
    let secrets = [
        phrase.words().as_bytes().to_vec(),
        phrase.custody_recovery().to_vec(),
        phrase.guard_recovery().to_vec(),
    ];
    assert_eq!(leader.requests.len(), 10);
    for request in &leader.requests {
        for secret in &secrets {
            assert!(!request.windows(secret.len()).any(|b| b == secret));
        }
    }

    // An offer that the leader did not sign, or of a CA it had before.
    let inventory = leader.run(op.inventory()).unwrap();
    let other = vault::Seed::generate().unwrap();
    let seed = std::mem::replace(&mut leader.seed, other);
    assert!(leader.run(op.begin_cluster_ca(&inventory)).is_err());
    leader.seed = seed;
    leader.candidate = None;
    leader.next_ca = [8; 32];
    leader.next_ca[0] -= 1;
    let retired = leader.run(op.begin_cluster_ca(&inventory)).unwrap_err();
    assert!(retired.to_string().contains("retired"));
    assert_eq!(leader.position.control_seq, 3);
}

#[test]
fn a_cluster_ca_takes_the_signatures_of_the_threshold_through_a_file() {
    let ([a, b, c], mut leader) = three();
    let alone = leader.run(a.rotate_cluster_ca()).unwrap_err();
    assert!(alone.to_string().contains("1 more signatures of the root"));
    assert_eq!(leader.position.control_seq, 1);

    // The first signer begins and passes the decision on with its
    // signature. Its exchange ends there.
    let inventory = leader.run(a.inventory()).unwrap();
    let position = &inventory.position;
    let mut rotation = leader.run(a.begin_cluster_ca(&inventory)).unwrap();
    let fingerprint = rotation.fingerprint;
    assert_eq!(fingerprint, leader.next_ca);
    sign_decision(position, &mut rotation.submission, &a.keys.signing).unwrap();
    let file = decision_file(&rotation.submission);
    drop(rotation);

    let SignerFile::Decision(mut submission) = read_file(&file).unwrap() else {
        panic!()
    };
    let short = leader.run(b.submit_cluster_ca(&inventory, submission.clone()));
    let short = short.unwrap_err().to_string();
    assert!(short.contains("1 more signatures of the root"));
    sign_decision(position, &mut submission, &b.keys.signing).unwrap();

    // The decision of a CA is not relayed as other decisions are.
    let relayed = submission.clone();
    assert!(leader.run(submit_decision(&b.client, relayed)).is_err());

    // A leader that lost the CA it offered offers another one.
    let kept = leader.candidate.take();
    let lost = leader.run(b.submit_cluster_ca(&inventory, submission.clone()));
    assert!(lost.unwrap_err().to_string().contains("another cluster CA"));
    assert_eq!(leader.position.control_seq, 1);
    leader.candidate = kept;

    // The last signer sends the file in an exchange of its own, where the
    // leader offers the same CA under the same control head.
    let theirs = leader.run(b.inventory()).unwrap();
    leader.served();
    let sent = leader.run(b.submit_cluster_ca(&theirs, submission.clone()));
    assert_eq!(sent.unwrap(), fingerprint);
    assert_eq!(leader.served(), ["ca", "ca decision"]);
    let identity = &leader.position.state.cluster_identity.value;
    assert_eq!(identity.cluster_ca_fingerprint, fingerprint);

    // The file is of the head before it.
    let theirs = leader.run(c.inventory()).unwrap();
    let late = leader.run(c.submit_cluster_ca(&theirs, submission));
    assert!(is_stale(&late.unwrap_err()));

    // Signers at one device sign within the exchange of the offer.
    let mut rotation = leader.run(c.begin_cluster_ca(&theirs)).unwrap();
    for key in [&c.keys.signing, &a.keys.signing] {
        sign_decision(&theirs.position, &mut rotation.submission, key).unwrap();
    }
    let fingerprint = rotation.fingerprint;
    leader.run(rotation.commit()).unwrap();
    let identity = &leader.position.state.cluster_identity.value;
    assert_eq!(identity.cluster_ca_fingerprint, fingerprint);
    assert_eq!(leader.position.control_seq, 3);
}

#[test]
fn a_bundle_of_several_signers_holds_the_signature_of_each() {
    let keys = [root(), root(), root()];
    let mut file = bundle_of(
        keys.iter().map(RootKeys::signing_key).collect(),
        2,
        keys[0].custody.wrapping_key(),
        keys[0].guard.wrapping_key(),
    );
    let digest = bundle_digest(&file);
    assert!(verify_bundle(&file).is_err());
    assert!(sign_bundle(&mut file, &root().signing).is_err());
    assert_eq!(sign_bundle(&mut file, &keys[2].signing).unwrap(), 3);
    assert!(sign_bundle(&mut file, &keys[2].signing).is_err());
    assert_eq!(sign_bundle(&mut file, &keys[0].signing).unwrap(), 1);
    assert!(verify_bundle(&file).is_err());
    assert_eq!(sign_bundle(&mut file, &keys[1].signing).unwrap(), 2);
    verify_bundle(&file).unwrap();
    assert_eq!(bundle_digest(&file), digest);

    let read = datamodel::entities::core::RootBundleFile::decode(&file.encoded()).unwrap();
    verify_bundle(&read).unwrap();
    let mut other = read.clone();
    other.bundle.threshold = 1;
    assert!(verify_bundle(&other).is_err());
    assert_ne!(bundle_digest(&other), digest);

    let alone = bundle(&keys[0]);
    verify_bundle(&alone).unwrap();
    assert_eq!(alone.bundle.signers.len(), 1);
    assert_ne!(bundle_digest(&alone), digest);
}

#[test]
fn a_file_of_the_signers_says_what_it_holds() {
    let (op, mut leader) = fixture();
    let inventory = leader.run(op.inventory()).unwrap();
    let mut proposal = Proposal::new(&inventory.position);
    redact(&mut proposal).unwrap();
    let submission = proposal.finish().unwrap();
    let write = inventory.admit_admin("Ada".into(), vec![1; 32], passkey());

    let decision = decision_file(&submission);
    let root_write = write_file(std::slice::from_ref(&write));
    assert_eq!(
        read_file(&decision).unwrap(),
        SignerFile::Decision(submission)
    );
    let twice = write_file(&[write.clone(), write.clone()]);
    assert_eq!(twice, [root_write.as_str(); 2].concat());
    assert_eq!(
        read_file(&root_write).unwrap(),
        SignerFile::Writes(vec![write.clone()])
    );
    assert_eq!(
        read_file(&twice.replace('\n', "\r\n")).unwrap(),
        SignerFile::Writes(vec![write.clone(), write])
    );
    let upper = decision
        .trim_end()
        .replacen("decision ", "", 1)
        .to_uppercase();
    assert_eq!(
        read_file(&format!("  decision {upper}\r\n")).unwrap(),
        read_file(&decision).unwrap()
    );

    let hex = |file: &str| file.trim_end().split_once(' ').unwrap().1.to_string();
    for damaged in [
        String::new(),
        hex(&decision),
        format!("bundle {}", hex(&decision)),
        format!("decision {}", hex(&root_write)),
        format!("write {}", hex(&decision)),
        format!("decision {}", &hex(&decision)[1..]),
        format!("decision {}zz", hex(&decision)),
        format!("decision {}00", hex(&decision)),
        format!("decision  {}", hex(&decision)),
        [decision.as_str(); 2].concat(),
        [decision.as_str(), &root_write].concat(),
        [root_write.as_str(), &decision].concat(),
        [root_write.as_str(), "\n", &root_write].concat(),
        format!("{root_write}{}", hex(&root_write)),
    ] {
        assert!(read_file(&damaged).is_err(), "{damaged}");
    }
}

#[test]
fn a_status_report_is_compared_with_the_verified_position() {
    let (op, mut leader) = fixture();
    let position = leader.run(op.inventory()).unwrap().position;
    let report = leader.run(op.client.control_status()).unwrap();
    check_status(&position, &report).unwrap();
    let mut forged = report.clone();
    forged.state.root_signing.value.threshold = 2;
    assert!(check_status(&position, &forged).is_err());
    leader.interruptions = 1;
    leader.interrupt();
    let report = leader.run(op.client.control_status()).unwrap();
    let error = check_status(&position, &report).unwrap_err();
    assert!(error.to_string().contains("control_seq 2"));
}

#[tokio::test]
async fn the_root_gives_an_entitled_principal_the_key_it_recovers() {
    let (op, mut leader) = fixture();
    let asking = vault::Seed::generate().unwrap();
    leader
        .run(op.decide(&[], |p, _| {
            let id = p.create_principal(asking.principal_key());
            p.set_entitlement(id, vec![Selector::AllSpaces(AllSpaces {})]);
            Ok(())
        }))
        .unwrap();
    let principal = 3;
    let share = leader.establish(1, Scope::Space(SpaceNumber(4)));

    let unentitled = leader.run(op.restore_custody(1)).unwrap_err();
    assert!(unentitled.to_string().contains("no custody entitlement"));

    // A request that the principal did not sign gets no key.
    leader.served();
    let mut forged = leader.asks(&asking, principal, 1);
    forged.call.request.signature[0] ^= 1;
    leader.joins = vec![forged];
    let error = leader.attend(op.restore_custody(principal)).await;
    assert!(error.unwrap_err().to_string().contains("did not request"));
    assert_eq!(
        leader.served(),
        ["methods", "inventory", "inventory proof", "restore"]
    );

    leader.joins = vec![leader.asks(&asking, principal, 1)];
    let lacked = leader.attend(op.restore_custody(principal)).await.unwrap();
    assert_eq!(lacked, 1);
    let taken = leader.joins.pop().unwrap().taken.unwrap();
    assert_eq!(taken.public(), share.public());
    assert_eq!(
        leader.served,
        [
            "methods",
            "inventory",
            "inventory proof",
            "restore",
            "copies",
            "copies proof",
            "restore"
        ]
    );
}

#[tokio::test]
async fn a_restore_after_a_rotation_takes_the_key_of_the_rotated_recipient() {
    let (mut op, mut leader) = fixture();
    let asking = vault::Seed::generate().unwrap();
    let share = leader.establish(1, Scope::Space(SpaceNumber(4)));
    let mut kept = None;
    leader
        .run(op.decide(&[], |p, _| {
            let id = p.create_principal(asking.principal_key());
            p.set_entitlement(id, vec![Selector::AllSpaces(AllSpaces {})]);
            kept = Some(p.rotate_recipient(Purpose::Custody)?);
            Ok(())
        }))
        .unwrap();
    let principal = 3;

    // The phrase opens the copy of its own version until it is retired.
    leader.joins = vec![leader.asks(&asking, principal, 1)];
    let lacked = leader.attend(op.restore_custody(principal)).await.unwrap();
    assert_eq!(lacked, 1);
    assert_eq!(leader.run(op.rewrap_recovery()).unwrap().keys, [1]);
    let mut holder = Operator {
        client: op.client.clone(),
        cluster: op.cluster,
        checkpoint: None,
        keys: RootKeys {
            signing: op.keys.signing.clone(),
            ..root()
        },
    };
    let secret = kept.unwrap();
    holder.hold(Purpose::Custody, secret.clone());
    leader.joins = vec![leader.asks(&asking, principal, 1)];
    leader.served();
    let lacked = leader.attend(holder.restore_custody(principal)).await;
    assert_eq!(lacked.unwrap(), 1);
    let served = leader.served();
    let reads = served.iter().filter(|served| **served == "copies").count();
    assert_eq!(reads, 1, "the copy for the current recipient is read first");
    let phrase = op.keys.signing.clone();
    op.hold(Purpose::Custody, secret);
    let retired = leader.run(op.retire_recovery_copies(reference(1, 1)));
    assert_eq!(retired.unwrap(), 1);
    leader.joins = vec![leader.asks(&asking, principal, 1)];
    let alone = Operator {
        client: op.client.clone(),
        cluster: op.cluster,
        checkpoint: None,
        keys: RootKeys {
            signing: phrase,
            ..root()
        },
    };
    let error = leader.attend(alone.restore_custody(principal)).await;
    assert_eq!(
        error.unwrap_err().to_string(),
        "the custody recovery key of this device opens no recovery copy of key 1"
    );

    leader.joins = vec![leader.asks(&asking, principal, 1)];
    let lacked = leader.attend(op.restore_custody(principal)).await.unwrap();
    assert_eq!(lacked, 1);
    let taken = leader.joins.pop().unwrap().taken.unwrap();
    assert_eq!(taken.public(), share.public());
}

/// A leader with keys that an entitled principal 3 lacks, each asked for.
fn lacking(count: u64) -> (Operator, Leader, Vec<Share>) {
    let (op, mut leader) = fixture();
    let asking = vault::Seed::generate().unwrap();
    leader
        .run(op.decide(&[], |p, _| {
            let id = p.create_principal(asking.principal_key());
            p.set_entitlement(id, vec![Selector::AllSpaces(AllSpaces {})]);
            Ok(())
        }))
        .unwrap();
    let ids = 1..=count;
    let shares = ids
        .clone()
        .map(|id| leader.establish(id, Scope::Space(SpaceNumber(id))));
    let shares = shares.collect();
    leader.joins = ids.map(|id| leader.asks(&asking, 3, id)).collect();
    (op, leader, shares)
}

async fn restores(count: u64, together: usize, turns: usize) -> Leader {
    let (op, mut leader, shares) = lacking(count);
    (leader.together, leader.turns, leader.attempts) = (together, turns, 0);
    leader.served();
    let lacked = leader.attend(op.restore_custody(3)).await.unwrap();
    assert_eq!(lacked as u64, count);
    for (join, share) in leader.joins.iter().zip(&shares) {
        assert_eq!(join.taken.as_ref().unwrap().public(), share.public());
    }
    leader
}

#[tokio::test]
async fn a_restore_of_more_keys_than_the_leader_takes_at_once_completes() {
    // Every answer after the first two is Busy once. The transfers that met
    // it go out again, and the copies of all keys are read in one request.
    let mut leader = restores(3, 1, 2).await;
    let served = leader.served();
    let count = |name: &str| served.iter().filter(|served| **served == name).count();
    assert_eq!((count("copies"), count("restore")), (1, 6));
    assert_eq!(count("busy"), leader.attempts - 2);
}

#[tokio::test]
async fn a_restore_answers_all_keys_that_wait_at_once() {
    let leader = restores(20, usize::MAX, usize::MAX).await;
    // The inventory, the copies, the first poll and the answers.
    assert_eq!(leader.attempts, 4);
}

#[tokio::test]
async fn the_reads_of_the_root_wait_for_their_turn() {
    let (op, mut leader) = fixture();
    with_keys(&mut leader);
    leader.turns = 0;
    let inventory = leader.attend(op.inventory()).await.unwrap();
    let checks = leader.attend(op.check_recovery(&inventory)).await.unwrap();
    assert_eq!(unrecovered(&inventory, &checks).keys, [3]);
    leader.attend(op.root_admins()).await.unwrap();
}
