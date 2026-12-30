//! Exercise signed history through the same serialised frames workers see.
//! Reseal bad events as the legitimate leader to isolate author checks.
use super::*;
use crate::{
    control::ControlInput,
    operations::system,
    verifier::{AuthorityPolicy, CoreVerifier},
};
use ::control::{Founding, Verified};
use AuthorKind as Kind;
use EventHeaderSession::*;
use Mutation::*;
use auth::authority::{PreparedLink, copy_link, redeem, sign, signed_link_check};
use cluster::{Signer, pair};
use datamodel::{
    Record,
    block::{StreamHead, WriteEvent},
    control::WriteTrust,
    operation_id::client::*,
    wire::{CoreEvent, CoreStreamFrame},
};
use datamodel::{authority::CopyKey, protocols::ProposedWrite};
use ring::signature::KeyPair;

mod custodial;
mod decisions;
mod proofs;

/// The seed of the key of principal 1, the one root signer of the fixture.
/// The leader `pair(2)` is principal 2, bound to node 1.
const ROOT_SEED: u8 = 200;

fn admission<'a>(keys: impl IntoIterator<Item = &'a UserKey>) -> [u8; 32] {
    let keys: Vec<_> = keys.into_iter().map(datamodel::views::of).collect();
    datamodel::authority::admission(keys.iter().map(|k| k.as_ref()))
}

fn pk(n: u8) -> [u8; 32] {
    pair(n).public_key().as_ref().try_into().unwrap()
}

fn signer(id: u32, seed: u8) -> Signer {
    Signer {
        id,
        key: pair(seed),
    }
}

fn root_bundle() -> RootBundle {
    cluster::bundle(&[&pair(ROOT_SEED)], 1)
}

fn root_signer() -> auth::vault::RootSigner {
    auth::vault::RootSigner::new(1, pair(ROOT_SEED))
}

fn issuer_key() -> UserSigningKey {
    UserSigningKey {
        id: 1,
        user_key_id: 1,
        user_id: 1,
        public_key: pk(5),
        lifetime: 976,
        status: UserSigningKeyStatus::Active,
    }
}

fn issuer_session() -> UserSession {
    UserSession::from(LogicalUserSession {
        user_key_id: None,
        id: 1,
        user_id: 1,
        lifetime: 977,
        session_id: NonEmptyString("test".into()),
        token_hash: Some(NonEmptyBytes(vec![1; 32])),
        status: UserSessionStatus::Active,
        requesting_address: String::new(),
        user_agent: String::new(),
    })
}

// Supply the registration record a holder would receive from CheckSignedLink.
fn sign_redemption(tenant: &[u8; 32], link: &PreparedLink, event: &mut WriteEvent) {
    let mut copy = CopyKey::from_create(&link.create).unwrap();
    match &mut copy {
        CopyKey::Invite(k) => k.id = 1,
        CopyKey::Recovery(k) => k.id = 1,
        _ => unreachable!(),
    }
    redeem(tenant, &copy, &link.fragment(1), event).unwrap();
}

fn assigned_create(create: ProposedWrite, id: u64) -> WriteEvent {
    let key = CopyKey::from_create(&create).unwrap();
    let header = create.signing_event(None).unwrap().header;
    WriteEvent {
        header,
        signature: create.signature,
        mutations: vec![Mutation::Create(key.assigned(id)).into()],
    }
}

fn credential(id: u64, user_id: u64, seed: u8) -> UserKey {
    UserKey {
        id,
        user_id,
        material: UserKeyMaterial::ExternalSigningKey(ExternalSigningKey {
            public_key: pk(seed),
        }),
        status: UserKeyStatus::Active,
        label: String::new(),
    }
}
fn event(op: u32, kind: Kind, id: u64, changes: Vec<Mutation>) -> WriteEvent {
    WriteEvent {
        header: EventHeader {
            author_kind: kind,
            author: id,
            session: None,
            author_time: 23,
            nonce: None,
            operation_id: op,
        },
        mutations: changes.into_iter().map(Into::into).collect(),
        signature: None,
    }
}
fn create(v: impl Into<Entity>) -> Mutation {
    Create(v.into())
}
fn update(v: impl Into<Entity>, version: u32) -> Mutation {
    Update {
        entity: v.into(),
        version,
    }
}

struct Chain {
    tenant: [u8; 32],
    /// The control state in force after the frames applied so far.
    control: Verified,
    verifier: CoreVerifier,
    head: StreamHead,
    seq: u64,
    write_seq: u64,
}

/// The founding of the fixture: the signers of a root, the leader `pair(2)`
/// as a principal of its own, no standby and no entitlement.
fn founding(trust: WriteTrust, root: RootBundle) -> Founding {
    cluster::founding(root, &pair(2), trust)
}

/// The founding of the fixture with its leader as the custodian of every
/// space and of the ingress scope.
fn custodian_founding(trust: WriteTrust) -> Founding {
    use datamodel::control::{AllSpaces, CustodyEntitlementSelectors, ExactScope};
    let mut founding = founding(trust, root_bundle());
    founding.leader_entitlement = Some(vec![
        CustodyEntitlementSelectors::AllSpaces(AllSpaces {}),
        CustodyEntitlementSelectors::ExactScope(ExactScope {
            scope: datamodel::custody::Scope::Ingress.into(),
        }),
    ]);
    founding
}

fn founding_write(founding: &Founding) -> ControlWrite {
    ControlWrite {
        changes: founding.changes(),
        signatures: vec![],
    }
}

/// The control state that a founding decision gives. It names the cluster.
fn genesis_state(founding: &Founding) -> Verified {
    ::control::genesis(&founding.changes(), &[]).unwrap()
}

/// The record of node 1 that the host supplies to the founding decision.
fn leader_record() -> Node {
    cluster::leader_node(&pair(2), true)
}

pub(super) fn trusted_genesis() -> (Founding, Node) {
    (
        founding(WriteTrust::TrustedLeader, root_bundle()),
        leader_record(),
    )
}

/// An engine with no block, as a replay starts.
fn fresh_engine(name: &str) -> (File, Engine) {
    let path = std::env::temp_dir().join(format!("engine-{}-{name}.mat", std::process::id()));
    let engine = Engine::create(&path, PageSize::new(16384).unwrap()).unwrap();
    (File(path), engine)
}

/// A leader on node 1 whose open first block holds the founding decision.
/// It checks the proof of every write, as a leader outside a fixture does.
fn found(name: &str, founding: &Founding) -> Result<(File, Engine)> {
    found_with(name, founding, vec![])
}

/// As `found`, with the nodes of the founding standbys.
fn found_with(name: &str, founding: &Founding, standbys: Vec<Node>) -> Result<(File, Engine)> {
    let (file, mut engine) = fresh_engine(name);
    engine.start_primary(1, 1, 0)?;
    let mut nodes = vec![leader_record()];
    nodes.extend(standbys);
    let input = ControlInput {
        nodes,
        leader: None,
    };
    engine.apply_control(23, 1, founding_write(founding), input)?;
    Ok((file, engine))
}

/// Sign a write of the root on a control head with the one signer of the
/// fixture bundle.
fn sign_as_root(control: &Verified, e: &mut WriteEvent, context: Option<[u8; 32]>) {
    e.header
        .nonce
        .get_or_insert_with(ProposedWrite::fresh_nonce);
    e.signature = None;
    auth::authority::sign_root(
        &control.cluster_id,
        control.control_seq,
        &control.control_head,
        e,
        context,
        &root_signer(),
    )
    .unwrap();
}

/// The proof of a root write with the signatures of the given keys, each
/// under the signer ID it claims, in the order given.
fn root_proof(
    control: &Verified,
    e: &WriteEvent,
    context: Option<[u8; 32]>,
    signers: &[Signer],
) -> NonEmptyBytes {
    let signers: Vec<_> = signers.iter().collect();
    cluster::root_proof(control, &signers, &CoreEvent::from_full(e), context).unwrap()
}

fn genesis() -> (Chain, Vec<WriteEvent>) {
    genesis_with(WriteTrust::VerifiedWrites)
}

fn genesis_with(write_trust: WriteTrust) -> (Chain, Vec<WriteEvent>) {
    genesis_of(write_trust, root_bundle())
}

fn genesis_of(write_trust: WriteTrust, root: RootBundle) -> (Chain, Vec<WriteEvent>) {
    genesis_from(&founding(write_trust, root))
}

fn genesis_from(founding: &Founding) -> (Chain, Vec<WriteEvent>) {
    let control = genesis_state(founding);
    let tenant = control.cluster_id;
    let leader = leader_record();
    let chain = Chain {
        tenant,
        control,
        verifier: CoreVerifier::authenticated(AuthorityPolicy {
            tenant,
            rp_id: "example.org".into(),
            origin: "https://example.org".into(),
        }),
        head: StreamHead {
            hash: [0; 32],
            state_root: [0; 32],
        },
        seq: 0,
        write_seq: 0,
    };
    let events = vec![
        event(
            crate::control::APPLY_CONTROL,
            Kind::Root,
            0,
            vec![create(founding_write(founding)), create(leader)],
        ),
        event(
            system::BOOTSTRAP_ACCESS,
            Kind::Root,
            0,
            cluster::first_guard(founding)
                .into_iter()
                .map(Create)
                .collect(),
        ),
        event(
            system::BOOTSTRAP_CLUSTER,
            Kind::ControlPrincipal,
            u64::from(::control::leader(&chain.control.state).id),
            vec![
                create(builtin::cluster_admin()),
                create(builtin::space_admin()),
            ],
        ),
    ];
    (chain, events)
}

impl Chain {
    fn previous(&self, e: &WriteEvent) -> Option<[u8; 32]> {
        let mut core = CoreEvent::from_full(e);
        core.write_seq = self.write_seq + 1;
        self.verifier
            .authorisation
            .clone()
            .apply_event(&self.tenant, self.seq + 1, 23, &core)
            .unwrap()
    }

    fn frame(&self, writes: &[WriteEvent]) -> CoreStreamFrame {
        let write_seq = self.write_seq + writes.len() as u64;
        let mut f = CoreStreamFrame {
            time: 23,
            epoch: ::control::leadership_epoch(&self.control.state).into(),
            block_seq: self.seq + 1,
            signature: vec![],
            reported_head_hash: [5; 32],
            core_head: self.head.clone(),
            write_seq,
            events: CoreStreamFrame::events_from_writes(write_seq, writes),
        };
        self.seal(&mut f);
        CoreStreamFrame::decode(&f.encoded()).unwrap()
    }

    fn seal(&self, f: &mut CoreStreamFrame) {
        f.core_head.hash = f.history_hash(&self.head.hash);
        f.signature = pair(2).sign(&f.seal_digest(&self.tenant)).as_ref().to_vec();
    }

    fn push(&mut self, writes: &[WriteEvent]) -> Result<()> {
        self.apply(self.frame(writes))
    }

    fn apply(&mut self, f: CoreStreamFrame) -> Result<()> {
        self.verifier.apply(&f)?;
        self.control = self.verifier.control().expect("a founded chain").clone();
        self.head = f.core_head;
        self.seq = f.block_seq;
        self.write_seq = f.write_seq;
        Ok(())
    }

    fn revoke_issuer(&self) -> WriteEvent {
        let mut key = issuer_key();
        key.status = UserSigningKeyStatus::Revoked;
        self.signed(REVOKE_USER_SIGNING_KEY, vec![update(key, 2)], 5)
    }

    fn signed(&self, op: u32, changes: Vec<Mutation>, seed: u8) -> WriteEvent {
        let mut e = event(op, Kind::User, 1, changes);
        let previous = self.previous(&e);
        sign(&self.tenant, &mut e, 1, &pair(seed), previous).unwrap();
        e
    }

    /// The two writes of a mint of a pending key by a holder whose node
    /// signs with the key of a seed: the contribution, then the
    /// establishment by the leader's node 1 with the recovery copy and,
    /// under TDH2a, the pair. The contribution, the copy and the pair take
    /// the ID given.
    fn mint(
        &self,
        suite: CustodySuite,
        pending: CustodialKey,
        holder: datamodel::custody::Holder,
        (_node, seed): (u64, u8),
        id: u64,
    ) -> [WriteEvent; 2] {
        let by = Minter {
            holder,
            leader: &pair(2),
            signer: &pair(seed),
        };
        let mut mint = Mint::new(&self.control, suite, pending, 23, by);
        mint.contribution.id = id;
        mint.recovery.unredacted.id = id;
        let mut establish = vec![update(mint.key, 2), create(mint.recovery)];
        if let Some(mut pair) = mint.pair {
            pair.id = id;
            establish.push(create(pair));
        }
        [
            WriteEvent {
                header: mint.header,
                signature: mint.signature,
                mutations: vec![create(mint.contribution).into()],
            },
            event(
                system::ACQUIRE_CUSTODY,
                Kind::ControlPrincipal,
                2,
                establish,
            ),
        ]
    }

    /// The entitlement of a leader that founded as a custodian.
    fn leader_holder(&self) -> datamodel::custody::Holder {
        let state = &self.control.state;
        let held = ::control::entitlement(state, ::control::leader(state).id);
        datamodel::custody::Holder::Entitlement(held.expect("a custodian leader").value.id)
    }

    /// A decision on the control state in force, signed by the one root
    /// signer of the fixture.
    fn decision(&self, edit: impl FnOnce(&mut ::control::Decision<'_>)) -> ControlWrite {
        let mut decision = ::control::Decision::new(&self.control.state);
        edit(&mut decision);
        cluster::sign(
            &self.control,
            decision.finish(),
            &[&signer(1, ROOT_SEED)],
            datamodel::control::SignatureRole::Root,
        )
    }

    /// The write of node 1 that applies a decision, with its effects.
    fn applies(&self, write: ControlWrite, effects: Vec<Mutation>) -> WriteEvent {
        let mut changes = vec![update(write, self.control.control_seq + 1)];
        changes.extend(effects);
        event(
            crate::control::APPLY_CONTROL,
            Kind::ControlPrincipal,
            u64::from(::control::leader(&self.control.state).id),
            changes,
        )
    }

    /// A write of the root on the control head in force.
    fn root(&self, op: u32, changes: Vec<Mutation>) -> WriteEvent {
        let mut e = event(op, Kind::Root, self.control.control_seq.into(), changes);
        let previous = self.previous(&e);
        sign_as_root(&self.control, &mut e, previous);
        e
    }
}

fn predecessor(cluster: &[u8; 32], scope: u64, history: [u8; 32]) -> Option<[u8; 32]> {
    datamodel::authorisation::predecessors(
        cluster,
        &std::collections::BTreeMap::from([(scope, history)]),
    )
}

fn scope_context(engine: &Engine, scope: u64) -> Option<[u8; 32]> {
    predecessor(
        &engine.control().unwrap().cluster_id,
        scope,
        engine.authorisation_head(scope).history,
    )
}

fn recovery(id: u64, space: u64) -> SpaceGrant {
    let mut g = permissions::local_admin(id, 1, space);
    g.terms.grant = SpaceGrantTermsGrant::SpaceTemplateBinding(SpaceTemplateBinding {
        template_id: 1,
        deployments: None,
        service_accounts: None,
        sources: None,
    });
    g
}

fn admin() -> User {
    let mut u = invites::invited();
    u.unredacted.id = 1;
    u.unredacted.status = UserStatus::Active;
    u.unredacted.invite = None;
    u
}

fn start() -> Result<Chain> {
    start_configured(None, WriteTrust::VerifiedWrites)
}

/// A cluster with a live signing key, used by custodian tests. Its leader
/// founds as a custodian of every space.
pub(crate) fn release_history(
    trust: WriteTrust,
) -> Result<(CoreVerifier, datamodel::protocols::ReleaseRequest)> {
    use datamodel::control::{AllSpaces, CustodyEntitlementSelectors};
    let mut founding = founding(trust, root_bundle());
    founding.leader_entitlement = Some(vec![CustodyEntitlementSelectors::AllSpaces(AllSpaces {})]);
    let chain = start_from(&founding, Some(config()))?;
    let request = release_request(chain.tenant, chain.seq, chain.control.control_head);
    Ok((chain.verifier, request))
}

fn release_request(
    tenant: [u8; 32],
    observed_block: u64,
    control_head: [u8; 32],
) -> datamodel::protocols::ReleaseRequest {
    use datamodel::protocols::{
        ReleaseContext, ReleasePurpose, ReleaseRecipient, ReleaseRequest, Requester,
    };
    let mut request = ReleaseRequest {
        context: ReleaseContext {
            cluster: tenant,
            requester: Requester::UserSigningKey,
            requester_id: 1,
            reference: SecretRef {
                secret_id: 7,
                version: PositiveU32(2),
            },
            observed_block,
            control_head,
            expires_at: 300,
            instance_id: None,
            purpose: ReleasePurpose::SessionReveal,
        },
        recipient: ReleaseRecipient {
            public_key: [7; 32],
        },
        signature: [0; 64],
    };
    request.signature = pair(5).sign(&request.digest()).as_ref().try_into().unwrap();
    request
}

fn start_configured(settings: Option<SystemConfig>, trust: WriteTrust) -> Result<Chain> {
    start_from(&founding(trust, root_bundle()), settings)
}

fn start_from(founding: &Founding, settings: Option<SystemConfig>) -> Result<Chain> {
    let (mut c, mut genesis) = genesis_from(founding);
    if let Some(settings) = settings {
        genesis.push(event(
            system::PROVISION_SETTINGS,
            Kind::Root,
            0,
            vec![create(settings)],
        ));
    }
    if founding.verification.write_trust == WriteTrust::TrustedLeader {
        c.verifier = CoreVerifier::default();
    }
    c.push(&genesis)?;
    let mut grant = permissions::admin_grant(1, 1);
    grant.terms.grant = ClusterGrantTermsGrant::ClusterGrantTemplateId(1);
    let create_admin = c.root(
        ADMIT_ADMIN,
        vec![
            create(admin()),
            create(invites::profile(1, "admin")),
            create(grant),
            create(credential(1, 1, 4)),
        ],
    );
    let key = UserSigningKey {
        id: 1,
        user_key_id: 1,
        user_id: 1,
        public_key: pk(5),
        lifetime: 976,
        status: UserSigningKeyStatus::Active,
    };
    let enable = c.signed(ENABLE_WRITES, vec![create(key)], 4);
    c.push(&[create_admin, enable])?;
    Ok(c)
}

#[test]
fn genesis_and_leader_are_pinned_before_authority_is_accepted() -> Result<()> {
    use datamodel::control::{ControlSignature, SignatureRole};
    let (mut c, events) = genesis();
    let refused = |c: &mut Chain, events: &[WriteEvent]| c.push(events).unwrap_err();
    let mut frame = c.frame(&events);
    frame.signature[0] ^= 1;
    assert!(c.verifier.apply(&frame).is_err());
    // The leader that the founding decision names seals the block, in the
    // leadership epoch of that decision.
    let mut frame = c.frame(&events);
    frame.signature = pair(ROOT_SEED)
        .sign(&frame.seal_digest(&c.tenant))
        .as_ref()
        .to_vec();
    assert!(c.verifier.apply(&frame).is_err());
    let mut frame = c.frame(&events);
    frame.epoch = 2;
    c.seal(&mut frame);
    assert!(matches!(
        c.verifier.apply(&frame),
        Err(Error::Law(&law::BLOCK_BLOCK_CONTROL_BOUNDARY))
    ));
    assert!(matches!(
        refused(&mut c, &events[1..]),
        Error::Chain("missing control genesis")
    ));

    // The pinned cluster ID commits to the whole founding decision.
    let decision = |write: ControlWrite| {
        let mut wrong = events.clone();
        wrong[0].mutations[0] = create(write).into();
        wrong
    };
    let mut other = founding(WriteTrust::VerifiedWrites, root_bundle());
    other.nonce[0] ^= 1;
    assert!(matches!(
        refused(&mut c, &decision(founding_write(&other))),
        Error::Law(&law::CONTROL_WRITE_COMMITMENT)
    ));
    let mut signed = founding_write(&founding(WriteTrust::VerifiedWrites, root_bundle()));
    signed.signatures.push(ControlSignature {
        principal_id: 1,
        role: SignatureRole::Root,
        signature: [0; 64],
    });
    assert!(matches!(
        refused(&mut c, &decision(signed)),
        Error::Law(&law::CONTROL_WRITE_UNSIGNED_GENESIS)
    ));
    let mut wrong = events.clone();
    *wrong[0].mutations[0]
        .body
        .payload
        .as_mut()
        .unwrap()
        .last_mut()
        .unwrap() ^= 1;
    assert!(c.push(&wrong).is_err());
    // The root writes the founding decision. No node exists before it.
    let mut wrong = events.clone();
    wrong[0].header.author_kind = Kind::Node;
    wrong[0].header.author = 1;
    assert!(matches!(
        refused(&mut c, &wrong),
        Error::Access(&law::CONTROL_WRITE_APPLY_CONTROL)
    ));

    // Node 1 holds the key of the leader and names its principal.
    let node = |node: Option<Node>| {
        let mut wrong = events.clone();
        wrong[0].mutations.pop();
        wrong[0].mutations.extend(node.map(|n| create(n).into()));
        wrong
    };
    let (mut independent, _) = genesis();
    independent.push(&node(None))?;
    let stranger = cluster::leader_node(&pair(3), true);
    assert!(matches!(
        refused(&mut c, &node(Some(stranger))),
        Error::Law(&law::CONTROL_EFFECTS_ADMIT_NODE)
    ));

    let mut wrong = events.clone();
    let mut guard = GuardKey::decode(wrong[1].mutations[0].body.payload.as_deref().unwrap())?;
    assert_eq!(guard.id, 1);
    guard.id = 2;
    guard.version = PositiveU32(2);
    guard.commitment = None;
    wrong[1].mutations[0] = create(guard.clone()).into();
    assert!(matches!(c.push(&wrong), Err(Error::Denied)));
    let mut wrong = events.clone();
    wrong[1]
        .mutations
        .push(create(permissions::admin_grant(1, 1)).into());
    assert!(matches!(c.push(&wrong), Err(Error::Denied)));
    let mut wrong = events.clone();
    wrong.push(event(
        system::BOOTSTRAP_CLUSTER,
        Kind::ControlPrincipal,
        2,
        vec![create(permissions::admin_grant(1, 1))],
    ));
    assert!(c.push(&wrong).is_err());
    c.push(&events)?;
    assert_eq!(c.control.cluster_id, c.tenant);
    assert_eq!(c.control.control_seq, 1);
    // No later write adds a guard version before the root may change one.
    let later = event(
        system::BOOTSTRAP_CLUSTER,
        Kind::ControlPrincipal,
        2,
        vec![create(guard)],
    );
    assert!(matches!(c.push(&[later]), Err(Error::Denied)));
    // A second founding decision is no successor of the first.
    let again = event(
        crate::control::APPLY_CONTROL,
        Kind::ControlPrincipal,
        2,
        vec![create(founding_write(&founding(
            WriteTrust::VerifiedWrites,
            root_bundle(),
        )))],
    );
    assert!(c.push(&[again]).is_err());
    Ok(())
}

#[test]
fn the_founding_write_holds_the_first_guard_key_and_its_copy_for_the_current_guard_recipient()
-> Result<()> {
    use datamodel::control::EntityVersion;
    let (founding, _) = trusted_genesis();
    let founded = |name: &str, access: Vec<Entity>| -> Result<(File, Engine)> {
        let (file, mut engine) = found(name, &founding)?;
        engine.bootstrap_access(23, access)?;
        engine.commit(&mut Log::default())?;
        Ok((file, engine))
    };
    let [Entity::GuardKey(guard), Entity::GuardKeyRecovery(copy)] =
        <[Entity; 2]>::try_from(cluster::first_guard(&founding)).unwrap()
    else {
        unreachable!()
    };
    let (guard, copy) = (*guard, *copy);
    let state = genesis_state(&founding).state;
    let current = WrappingKeyRef::from(::control::guard_recipient(&state));
    assert_eq!(copy.unredacted.recipient, current);
    let refused = |name: &str, access: Vec<Entity>| founded(name, access).map(|_| ()).unwrap_err();
    assert!(matches!(
        refused("guard-without-copy", vec![guard.clone().into()]),
        Error::Law(&law::GUARD_KEY_RECOVERY)
    ));
    let mut other = copy.clone();
    other.unredacted.recipient.version = EntityVersion(2);
    assert!(matches!(
        refused(
            "guard-copy-version",
            vec![guard.clone().into(), other.into()]
        ),
        Error::Law(&law::RECOVERY_COVERAGE_CURRENT_RECIPIENT)
    ));
    let mut other = copy.clone();
    other.unredacted.recipient = ::control::custody_recipient(&state).into();
    assert!(matches!(
        refused(
            "guard-copy-recipient",
            vec![guard.clone().into(), other.into()]
        ),
        Error::Law(&law::RECOVERY_COVERAGE_CURRENT_RECIPIENT)
    ));
    assert!(founded("guard-copy-alone", vec![copy.clone().into()]).is_err());
    let unestablished = GuardKey {
        commitment: None,
        ..guard.clone()
    };
    let later = GuardKey {
        version: PositiveU32(2),
        ..guard.clone()
    };
    assert!(matches!(
        refused(
            "guard-unestablished",
            vec![unestablished.into(), copy.clone().into()]
        ),
        Error::Law(&law::GUARD_KEY_RECOVERY_ESTABLISHED_VERSION)
    ));
    assert!(matches!(
        refused("guard-later", vec![later.into(), copy.clone().into()]),
        Error::Law(&law::GUARD_KEY_NEXT_VERSION)
    ));
    let (_file, engine) = founded("guard-founded", vec![guard.clone().into(), copy.into()])?;
    assert_eq!(engine.guard_key()?, guard);
    Ok(())
}

/// Three signers with a threshold of two. Signer 1 is the fixture root.
fn threshold_bundle() -> RootBundle {
    cluster::bundle(&[&pair(ROOT_SEED), &pair(11), &pair(12)], 2)
}

/// Proofs that a bundle of three signers with a threshold of two refuses,
/// each with the law it breaks. A proof that breaks none is denied.
fn refused_proofs() -> Vec<(Vec<Signer>, Option<&'static Law>)> {
    let (root, second, outside) = (ROOT_SEED, 11, 13);
    let unordered = Some(&law::ROOT_WRITE_PROOF_ORDERED_SIGNERS);
    [
        (vec![], None),
        (vec![(1, root)], None),
        (vec![(2, second)], None),
        (vec![(1, root), (1, root)], unordered),
        (vec![(2, second), (1, root)], unordered),
        (vec![(1, root), (4, outside)], None),
        (vec![(1, root), (2, outside)], None),
        (vec![(1, root), (2, second), (3, outside)], None),
    ]
    .into_iter()
    .map(|(signers, law)| {
        let signers = signers.into_iter().map(|(id, seed)| signer(id, seed));
        (signers.collect(), law)
    })
    .collect()
}

fn assert_refused(result: Result<()>, law: Option<&'static Law>) {
    match (result.unwrap_err(), law) {
        (Error::Law(broken), Some(law)) => assert_eq!(broken, law),
        (Error::Denied, None) => {}
        (error, _) => panic!("refused with {error}, expected {law:?}"),
    }
}

#[test]
fn a_root_write_holds_the_threshold_of_distinct_signers_of_the_control_head_it_names() -> Result<()>
{
    let (mut c, events) = genesis_of(WriteTrust::VerifiedWrites, threshold_bundle());
    c.push(&events)?;
    let mut grant = permissions::admin_grant(1, 1);
    grant.terms.grant = ClusterGrantTermsGrant::ClusterGrantTemplateId(1);
    let heads = predecessor(&c.tenant, 0, c.verifier.authorisation_head(0).history);
    let admit = |author: u64| {
        let mut e = event(
            ADMIT_ADMIN,
            Kind::Root,
            author,
            vec![
                create(admin()),
                create(invites::profile(1, "admin")),
                create(grant.clone()),
                create(credential(1, 1, 4)),
            ],
        );
        e.header.nonce = Some(ProposedWrite::fresh_nonce());
        e
    };
    let tenant = c.tenant;
    let control = c.control.clone();
    let proved = |control: &Verified, author, signers: &[Signer]| {
        let mut e = admit(author);
        e.signature = Some(root_proof(control, &e, heads, signers));
        e
    };
    for (signers, law) in refused_proofs() {
        assert_refused(c.push(&[proved(&control, 1, &signers)]), law);
    }
    let quorum = [signer(1, ROOT_SEED), signer(2, 11)];
    // The author is the control sequence number of the head signed.
    for author in [0, 2] {
        assert!(matches!(
            c.push(&[proved(&control, author, &quorum)]),
            Err(Error::Stale)
        ));
    }
    let mut other = control.clone();
    other.control_head[0] ^= 1;
    assert!(matches!(
        c.push(&[proved(&other, 1, &quorum)]),
        Err(Error::Denied)
    ));
    let mut unproved = proved(&control, 1, &quorum);
    unproved.signature = None;
    assert!(matches!(c.push(&[unproved]), Err(Error::Denied)));
    // Each signer adds its own signature, in any order.
    let sign_root = |e: &mut WriteEvent, signer: &auth::vault::RootSigner| {
        auth::authority::sign_root(
            &tenant,
            control.control_seq,
            &control.control_head,
            e,
            heads,
            signer,
        )
    };
    let mut signed = admit(1);
    for signer in [auth::vault::RootSigner::new(3, pair(12)), root_signer()] {
        assert!(sign_root(&mut signed, &signer).is_some());
        assert!(sign_root(&mut signed, &signer).is_none());
    }
    assert_eq!(
        signed.signature,
        Some(root_proof(
            &control,
            &signed,
            heads,
            &[signer(1, ROOT_SEED), signer(3, 12)]
        ))
    );
    assert!(sign_root(&mut admit(2), &root_signer()).is_none());
    c.push(&[signed])
}

#[test]
fn the_writer_refuses_a_root_write_below_the_threshold() -> Result<()> {
    let founding = founding(WriteTrust::VerifiedWrites, threshold_bundle());
    let (c, _) = genesis_from(&founding);
    let tenant = c.tenant;
    let control = &c.control;
    let (_file, mut engine) = found("root-threshold", &founding)?;
    let mut log = SignedLog(tenant, vec![]);
    engine.bootstrap_access(23, cluster::first_guard(&founding))?;
    engine.provision_settings(23, config())?;
    engine.provision_defaults(23)?;
    let founded = engine.commit(&mut log)?.unwrap();

    let proposal = datamodel::authority::admin_proposal(
        1,
        23,
        ProposedWrite::fresh_nonce(),
        "charlie".into(),
        vec![81; 32],
        credential(0, 1, 4).material,
    );
    let unsigned = WriteEvent {
        header: proposal.header.into(),
        signature: None,
        mutations: proposal.mutations,
    };
    let context = scope_context(&engine, 0);
    let quorum = [signer(1, ROOT_SEED), signer(2, 11)];
    let proved = |mut write: WriteEvent, signers: &[Signer]| {
        write.signature = Some(root_proof(control, &write, context, signers));
        write
    };
    for (signers, law) in refused_proofs() {
        let write = proved(unsigned.clone(), &signers);
        assert_refused(engine.admit_admin(23, submit(write)), law);
        assert!(!engine.has_pending_writes());
    }
    let mut later = unsigned.clone();
    later.header.author = 2;
    assert!(matches!(
        engine.admit_admin(23, submit(proved(later, &quorum))),
        Err(Error::Stale)
    ));
    assert!(!engine.has_pending_writes());
    engine.admit_admin(23, submit(proved(unsigned.clone(), &quorum)))?;
    let admitted = engine.commit(&mut log)?.unwrap();
    assert_eq!(admitted.writes[0].header.operation_id, ADMIT_ADMIN);
    let mut verifier = CoreVerifier::authenticated(AuthorityPolicy {
        tenant,
        origin: String::new(),
        rp_id: String::new(),
    });
    let (_replay_file, mut replay) = fresh_engine("root-threshold-replay");
    for block in [&founded, &admitted] {
        verifier.apply(&CoreStreamFrame::from_block(block))?;
        replay.replay(block)?;
    }
    assert_eq!(replay.key_record("charlie", &pk(4))?.key.id, 1);
    Ok(())
}

#[test]
fn a_fresh_value_is_sealed_under_the_newest_established_guard_version() -> Result<()> {
    let (founding, _) = trusted_genesis();
    let id = genesis_state(&founding).cluster_id;
    let (_file, mut engine) = found("seal-versions", &founding)?;
    engine.bootstrap_access(23, cluster::first_guard(&founding))?;
    engine.provision_settings(23, config())?;
    engine.provision_defaults(23)?;
    engine.commit(&mut SignedLog(id, vec![]))?;
    engine.write(24, |w| {
        let check = |seal| {
            let secret = Secret::from(LogicalSecret {
                id: w.next_id(SECRET),
                purpose: Some(SystemSecretPurpose::Administrator),
                space_id: None,
                ingress_hostname: None,
                sealed: Some(seal),
            });
            w.check_seal_versions(&w.prepare_changes([
                create(secret),
                create(secret_placement(w.next_id(SECRET), None, "fresh")),
            ])?)
        };
        let mut seal = crate::tests::content(Some(SpaceNumber(1)));
        seal.sealed_dek_wrap.guard_key_version = PositiveU32(2);
        assert!(matches!(check(seal.clone()), Err(Error::Stale)));
        seal.sealed_dek_wrap.guard_key_version = crate::custody::FIRST_GUARD_VERSION;
        // The current guard alone cannot substitute for an established epoch.
        assert!(matches!(
            check(seal),
            Err(Error::Law(&law::SECRET_KEY_EPOCH))
        ));
        Ok(())
    })
}

#[test]
fn reported_only_gaps_preserve_global_positions_and_core_history() -> Result<()> {
    let mut c = start()?;
    let mut frame = c.frame(&[
        c.signed(ENTITY_WRITES, vec![create(space(1, "one"))], 5),
        c.signed(ENTITY_WRITES, vec![create(space(2, "two"))], 5),
    ]);
    // Two omitted blocks, one report between writes, one at the end.
    frame.block_seq += 2;
    frame.write_seq += 4;
    frame.events[0].write_seq += 2;
    frame.events[1].write_seq += 3;
    c.seal(&mut frame);

    let mut moved = frame.clone();
    moved.events[0].write_seq += 1;
    assert!(c.verifier.apply(&moved).is_err());
    let mut shortened = frame.clone();
    shortened.write_seq -= 1;
    assert!(c.verifier.apply(&shortened).is_err());

    // Even a valid leader seal cannot make impossible positions valid.
    for (i, seq) in [
        (0, c.write_seq + 1),
        (1, frame.events[0].write_seq),
        (1, frame.write_seq + 1),
    ] {
        let mut bad = frame.clone();
        bad.events[i].write_seq = seq;
        c.seal(&mut bad);
        assert!(c.verifier.apply(&bad).is_err());
    }
    let mut missing = frame.clone();
    missing.core_head.hash = missing.history_hash(&[17; 32]);
    missing.signature = pair(2)
        .sign(&missing.seal_digest(&c.tenant))
        .as_ref()
        .to_vec();
    assert!(c.verifier.apply(&missing).is_err());
    c.verifier.apply(&frame)
}

#[test]
fn leader_cannot_forge_writes_or_use_revoked_ancestors() -> Result<()> {
    let mut c = start()?;
    let write = c.signed(ENTITY_WRITES, vec![create(space(1, "one"))], 5);
    let mut forged = write.clone();
    forged.mutations[0] = create(space(1, "two")).into();
    assert!(c.push(&[forged]).is_err());
    let mut unsigned = write.clone();
    unsigned.signature = None;
    assert!(c.push(&[unsigned]).is_err());
    let register = vec![create(credential(2, 1, 6))];
    assert!(
        c.push(&[c.signed(REGISTER_USER_KEY, register.clone(), 5)])
            .is_err()
    );
    c.push(&[c.signed(REGISTER_USER_KEY, register, 4)])?;
    let mut old = credential(1, 1, 4);
    old.status = UserKeyStatus::Revoked;
    let revoke = c.signed(REVOKE_USER_KEY, vec![update(old, 2)], 4);
    let before = c.verifier.authorisation_head(0);
    assert!(c.push(&[revoke.clone(), write.clone()]).is_err());
    assert_eq!(c.verifier.authorisation_head(0), before);
    c.push(&[write, revoke])?;
    assert_eq!(c.verifier.authorisation_head(0).seq, before.seq + 1);
    assert!(
        c.push(&[c.signed(ENTITY_WRITES, vec![create(space(2, "two"))], 5)])
            .is_err()
    );
    Ok(())
}

#[test]
fn grant_and_template_changes_require_the_user_key_for_the_whole_write() -> Result<()> {
    let mut c = start()?;
    let mut template = ClusterGrantTemplate {
        id: 2,
        name: Identifier("delegate".into()),
        builtin: ClusterTemplateBuiltin::None,
        spec: ClusterRules {
            rules: vec![permissions::template_rule()],
        },
    };
    let mut grant = permissions::space_management_grant(1);
    grant.id = 2;
    let mixed = vec![create(space(1, "team")), create(template.clone())];
    template.name = Identifier("delegated".into());
    let add_grant = vec![create(grant.clone())];
    grant.disabled = true;
    for changes in [
        mixed,
        vec![update(template, 2)],
        add_grant,
        vec![update(grant, 2)],
        vec![Delete {
            entity_type: EntityType::ClusterGrant,
            id: 2,
            version: 3,
        }],
        vec![Delete {
            entity_type: EntityType::ClusterGrantTemplate,
            id: 2,
            version: 3,
        }],
    ] {
        assert!(
            c.push(&[c.signed(ENTITY_WRITES, changes.clone(), 5)])
                .is_err()
        );
        c.push(&[c.signed(ENTITY_WRITES, changes, 4)])?;
    }
    Ok(())
}

#[test]
fn only_service_account_creation_requires_a_user_key() -> Result<()> {
    let mut c = start()?;
    let mut account = SpaceServiceAccount {
        space_id: SpaceNumber(1),
        id: 1,
        name: Label("builder".into()),
    };
    c.push(&[c.signed(ENTITY_WRITES, vec![create(space(1, "team"))], 5)])?;
    c.push(&[c.signed(ENTITY_WRITES, vec![create(recovery(1, 1))], 4)])?;
    let changes = vec![create(account.clone())];
    assert!(
        c.push(&[c.signed(ENTITY_WRITES, changes.clone(), 5)])
            .is_err()
    );
    c.push(&[c.signed(ENTITY_WRITES, changes, 4)])?;

    account.name = Label("runner".into());
    c.push(&[c.signed(ENTITY_WRITES, vec![update(account, 2)], 5)])?;
    let delete = Delete {
        entity_type: EntityType::SpaceServiceAccount,
        id: 1,
        version: 3,
    };
    c.push(&[c.signed(ENTITY_WRITES, vec![delete], 5)])
}

#[test]
fn revoking_a_link_requires_one_signed_status_change_and_the_original_commitment() -> Result<()> {
    let mut c = start()?;
    let mut invite = invites::user_link();
    invite.unredacted.id = 1;
    c.push(&[c.signed(CREATE_INVITE, vec![create(invite.clone())], 5)])?;
    invite.unredacted.status = UserInviteStatus::Revoked;
    let revoke = update(invite.clone(), 2);
    assert!(
        c.push(&[c.signed(VIEWED_UPDATES, vec![revoke.clone()], 5)])
            .is_err()
    );
    assert!(
        c.push(&[c.signed(
            REVOKE_LINK,
            vec![revoke.clone(), update(issuer_session(), 2)],
            5
        )])
        .is_err()
    );
    let signed = c.signed(REVOKE_LINK, vec![revoke], 5);
    let mut missing = signed.clone();
    missing.signature = None;
    assert!(c.push(&[missing]).is_err());
    let mut forged = c.frame(std::slice::from_ref(&signed));
    forged.events[0].mutations[0].commitments[0][0] ^= 1;
    c.seal(&mut forged);
    assert!(c.verifier.apply(&forged).is_err());
    invite.redacted.label = Some(Label("replacement".into()));
    assert!(matches!(
        c.push(&[c.signed(REVOKE_LINK, vec![update(invite, 2)], 5)]),
        Err(Error::Law(&law::USER_INVITE_FIXED_AFTER_CREATION))
    ));
    c.push(&[signed])
}

#[test]
fn pending_branch_requires_an_independent_admission_of_exact_keys() -> Result<()> {
    let mut c = start()?;
    let mut invite = invites::user_link();
    invite.unredacted.id = 1;
    let open = c.signed(CREATE_INVITE, vec![create(invite.clone())], 5);
    let mut u = invites::invited();
    u.unredacted.id = 2;
    let key = credential(2, 2, 6);
    let accept = event(
        ACCEPT_INVITE,
        Kind::UserInvite,
        1,
        vec![
            create(u.clone()),
            create(invites::profile(2, "guest")),
            create(key.clone()),
        ],
    );
    invite.unredacted.uses = 1;
    let consume = event(
        system::CONSUME_USER_INVITE,
        Kind::ControlPrincipal,
        2,
        vec![update(invite, 2)],
    );
    assert!(c.push(&[open.clone(), accept.clone()]).is_err());
    let mut reject_branch = start()?;
    assert!(
        reject_branch
            .push(&[open.clone(), accept.clone(), consume.clone()])
            .is_err()
    );
    // Registration and redemption use the same five-minute proposal window.
    let late = copy_link(&c.tenant, &pair(5), &issuer_key(), 23 - 300_001, 1, 0).unwrap();
    assert!(
        reject_branch
            .push(&[open.clone(), assigned_create(late.create, 1)])
            .is_err()
    );
    let fragment = copy_link(&c.tenant, &pair(5), &issuer_key(), 23, 1, 0).unwrap();
    let mut signed = accept.clone();
    sign_redemption(&c.tenant, &fragment, &mut signed);
    let issue = assigned_create(fragment.create.clone(), 1);
    let mut stale = signed.clone();
    stale.header.author_time -= 300_001;
    sign_redemption(&c.tenant, &fragment, &mut stale);
    assert!(
        reject_branch
            .push(&[open.clone(), issue.clone(), stale, consume.clone()])
            .is_err()
    );
    assert!(
        reject_branch
            .push(&[open.clone(), signed.clone(), consume.clone()])
            .is_err()
    );
    reject_branch.push(std::slice::from_ref(&open))?;
    reject_branch.push(std::slice::from_ref(&issue))?;
    // Restoring proposed IDs to zero must not hide a mismatched profile.
    let mut wrong = signed.clone();
    wrong.mutations[1] = create(invites::profile(3, "guest")).into();
    assert!(reject_branch.push(&[wrong, consume.clone()]).is_err());
    let mut missing = accept.clone();
    missing.mutations.remove(1);
    sign_redemption(&c.tenant, &fragment, &mut missing);
    assert!(reject_branch.push(&[missing, consume.clone()]).is_err());
    // A leader cannot replay the same signature under another ID.
    let duplicate = assigned_create(fragment.create.clone(), 2);
    assert!(reject_branch.push(&[duplicate]).is_err());
    let mut separated = reject_branch.frame(&[signed.clone(), consume.clone()]);
    separated.write_seq += 1;
    separated.events[1].write_seq += 1;
    reject_branch.seal(&mut separated);
    assert!(reject_branch.verifier.apply(&separated).is_err());
    reject_branch.push(&[signed.clone(), consume.clone()])?;
    c.push(&[open, issue, signed, consume])?;
    u.unredacted.status = UserStatus::Active;
    let mut rejected = u.clone();
    rejected.unredacted.status = UserStatus::Rejected;
    let mut reject = reject_branch.signed(USER_APPROVAL, vec![update(rejected, 2)], 5);
    sign(
        &reject_branch.tenant,
        &mut reject,
        1,
        &pair(5),
        Some(admission([&key])),
    )?;
    reject_branch.push(&[reject])?;

    let mut approve = c.signed(USER_APPROVAL, vec![update(u, 2)], 4);
    let previous = c.previous(&approve);
    assert!(c.push(&[approve.clone()]).is_err());
    sign(
        &c.tenant,
        &mut approve,
        1,
        &pair(4),
        datamodel::authorisation::signing_context(
            previous,
            Some(admission([&credential(2, 2, 7)])),
        ),
    )
    .unwrap();
    assert!(c.push(&[approve.clone()]).is_err());
    sign(
        &c.tenant,
        &mut approve,
        1,
        &pair(5),
        datamodel::authorisation::signing_context(previous, Some(admission([&key]))),
    )
    .unwrap();
    // Even a valid session signature over the exact pending keys is insufficient.
    assert!(c.push(&[approve.clone()]).is_err());
    sign(
        &c.tenant,
        &mut approve,
        1,
        &pair(4),
        datamodel::authorisation::signing_context(previous, Some(admission([&key]))),
    )?;
    c.push(&[approve])?;
    // The newly admitted user has an independent permanent credential.
    let mut old = credential(1, 1, 4);
    old.status = UserKeyStatus::Revoked;
    let revoke = c.signed(REVOKE_USER_KEY, vec![update(old, 2)], 4);
    assert!(matches!(
        c.push(std::slice::from_ref(&revoke)),
        Err(Error::Law(&law::USER_KEY_RETAIN_SIGNING_KEY))
    ));
    c.push(&[c.signed(REGISTER_USER_KEY, vec![create(credential(3, 1, 8))], 4)])?;
    assert!(matches!(c.push(&[revoke]), Err(Error::Denied)));
    let mut old = credential(1, 1, 4);
    old.status = UserKeyStatus::Revoked;
    c.push(&[c.signed(REVOKE_USER_KEY, vec![update(old, 2)], 4)])?;
    let mut enable = event(
        ENABLE_WRITES,
        Kind::User,
        2,
        vec![create(UserSigningKey {
            id: 2,
            user_id: 2,
            user_key_id: 2,
            public_key: pk(9),
            lifetime: 976,
            status: UserSigningKeyStatus::Active,
        })],
    );
    sign(&c.tenant, &mut enable, 2, &pair(6), None).unwrap();
    c.push(&[enable])
}

#[test]
fn the_enrolment_signature_covers_the_cluster_the_invite_and_the_three_keys() {
    let tenant = [3; 32];
    let check = |tenant: &[u8; 32], n: &Node| {
        let bytes = n.unredacted.encoded();
        let view = datamodel::views::unredacted::NodeView::validate(&bytes).unwrap();
        crate::verifier::proof::check_enrollment(tenant, &view)
    };
    let mut node = invites::enrollment("worker");
    invites::prove(&mut node, &tenant, &pair(7));
    check(&tenant, &node).unwrap();
    let changes: [fn(&mut Node); 6] = [
        |n| n.unredacted.invite = Some(2),
        |n| n.unredacted.reported.tls_key_fingerprint[0] ^= 1,
        |n| n.unredacted.reported.wg_public_key[0] ^= 1,
        |n| n.unredacted.signing_key = NodeSigningKey::ed25519(&pk(8)),
        |n| n.unredacted.enrollment_signature = None,
        |n| n.unredacted.enrollment_signature.as_mut().unwrap()[0] ^= 1,
    ];
    for change in changes {
        let mut changed = node.clone();
        change(&mut changed);
        assert!(matches!(
            check(&tenant, &changed),
            Err(Error::Law(&law::NODE_ENROLLMENT_PROOF))
        ));
    }
    assert!(check(&[2; 32], &node).is_err());
}

#[test]
fn node_invites_require_a_live_copy_and_bind_the_pending_machine() -> Result<()> {
    let mut c = start()?;
    let mut invite = NodeInvite::from(LogicalNodeInvite {
        id: 1,
        label: None,
        max_uses: Some(PositiveU32(2)),
        uses: 0,
        status: NodeInviteStatus::Active,
        expires_at: Some(200),
    });
    c.push(&[c.signed(ENTITY_WRITES, vec![create(invite.clone())], 5)])?;
    let mut proposal = CopyKey::node_proposal(&issuer_key(), 23, 1, pk(6));
    let mut issue = event(REGISTER_LINK_KEY, Kind::User, 1, vec![]);
    issue.header.nonce = Some(proposal.header.nonce);
    issue.mutations = proposal.mutations.clone();
    sign(&c.tenant, &mut issue, 1, &pair(5), None)?;
    proposal.signature = issue.signature;
    let mut forged = CopyKey::node_proposal(&issuer_key(), 23, 1, pk(8));
    forged.header.nonce = proposal.header.nonce;
    forged.signature = proposal.signature.clone();
    assert!(c.push(&[assigned_create(forged, 1)]).is_err());
    c.push(&[assigned_create(proposal.clone(), 1)])?;
    assert!(c.push(&[assigned_create(proposal, 2)]).is_err());

    let mut node = invites::enrollment("worker");
    node.unredacted.id = 2;
    let mut unproved = event(
        ENROLLMENT_REQUEST,
        Kind::NodeInvite,
        1,
        vec![create(node.clone())],
    );
    sign(&c.tenant, &mut unproved, 1, &pair(6), None)?;
    invites::prove(&mut node, &c.tenant, &pair(7));
    let mut request = event(
        ENROLLMENT_REQUEST,
        Kind::NodeInvite,
        1,
        vec![create(node.clone())],
    );
    invite.unredacted.uses = 1;
    let consume = event(
        system::CONSUME_NODE_INVITE,
        Kind::ControlPrincipal,
        2,
        vec![update(invite.clone(), 2)],
    );
    assert!(c.push(&[request.clone(), consume.clone()]).is_err());
    sign(&c.tenant, &mut request, 1, &pair(6), None)?;
    assert!(c.push(&[request.clone()]).is_err());
    assert!(matches!(
        c.push(&[unproved, consume.clone()]),
        Err(Error::Law(&law::NODE_ENROLLMENT_PROOF))
    ));
    let mut altered = request.clone();
    node.unredacted.signing_key.public_key = NonEmptyBytes(pk(8).to_vec());
    altered.mutations = vec![create(node.clone()).into()];
    assert!(c.push(&[altered, consume.clone()]).is_err());
    c.push(&[request, consume])?;

    node.unredacted.signing_key.public_key = NonEmptyBytes(pk(7).to_vec());
    let mut active = node.clone();
    active.unredacted.status = NodeLifecycleStatus::MemberActive;
    active.unredacted.operator.enrolled_time = Some(23);
    let accept = update(active.clone(), 2);
    assert!(
        c.push(&[c.signed(ENTITY_WRITES, vec![accept.clone()], 5)])
            .is_err()
    );
    c.push(&[c.signed(ENTITY_WRITES, vec![accept], 4)])?;
    active.unredacted.operator.name = Label("renamed".into());
    c.push(&[c.signed(ENTITY_WRITES, vec![update(active, 3)], 5)])?;

    c.push(&[c.revoke_issuer()])?;
    node.unredacted.id = 3;
    node.unredacted.reported.tls_key_fingerprint = [3; 32];
    invites::prove(&mut node, &c.tenant, &pair(9));
    let mut other = event(ENROLLMENT_REQUEST, Kind::NodeInvite, 1, vec![create(node)]);
    sign(&c.tenant, &mut other, 1, &pair(6), None)?;
    invite.unredacted.uses = 2;
    let consume = event(
        system::CONSUME_NODE_INVITE,
        Kind::ControlPrincipal,
        2,
        vec![update(invite, 3)],
    );
    c.push(&[other, consume])?;
    Ok(())
}

fn enrolled_worker(c: &mut Chain) -> Result<Node> {
    let mut node = requested_worker(c, invites::wg_key("worker"))?;
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    node.unredacted.operator.enrolled_time = Some(23);
    c.push(&[c.signed(ENTITY_WRITES, vec![update(node.clone(), 2)], 4)])?;
    Ok(node)
}

fn requested_worker(c: &mut Chain, wg_public_key: [u8; 32]) -> Result<Node> {
    let mut invite = NodeInvite::from(LogicalNodeInvite {
        id: 1,
        label: None,
        max_uses: Some(PositiveU32(2)),
        uses: 0,
        status: NodeInviteStatus::Active,
        expires_at: Some(200),
    });
    c.push(&[c.signed(ENTITY_WRITES, vec![create(invite.clone())], 5)])?;
    let mut proposal = CopyKey::node_proposal(&issuer_key(), 23, 1, pk(6));
    let mut issue = event(REGISTER_LINK_KEY, Kind::User, 1, vec![]);
    issue.header.nonce = Some(proposal.header.nonce);
    issue.mutations = proposal.mutations.clone();
    sign(&c.tenant, &mut issue, 1, &pair(5), None)?;
    proposal.signature = issue.signature;
    c.push(&[assigned_create(proposal, 1)])?;

    let mut node = invites::enrollment("worker");
    node.unredacted.id = 2;
    node.unredacted.reported.wg_public_key = wg_public_key;
    invites::prove(&mut node, &c.tenant, &pair(7));
    let mut request = event(
        ENROLLMENT_REQUEST,
        Kind::NodeInvite,
        1,
        vec![create(node.clone())],
    );
    sign(&c.tenant, &mut request, 1, &pair(6), None)?;
    invite.unredacted.uses = 1;
    let consume = event(
        system::CONSUME_NODE_INVITE,
        Kind::ControlPrincipal,
        2,
        vec![update(invite, 2)],
    );
    c.push(&[request, consume])?;
    Ok(node)
}

#[test]
fn a_verifier_refuses_a_second_member_of_a_wireguard_key_and_a_report_out_of_form() -> Result<()> {
    let taken = leader_record().unredacted.reported.wg_public_key;
    let report = |c: &Chain, n: &Node| {
        let mut report = event(
            datamodel::operation_id::cluster::NODE_REPORT,
            Kind::Node,
            2,
            vec![update(n.clone(), 3)],
        );
        sign(&c.tenant, &mut report, 2, &pair(7), None).unwrap();
        report
    };

    let mut c = start()?;
    let mut pending = requested_worker(&mut c, taken)?;
    pending.unredacted.status = NodeLifecycleStatus::MemberActive;
    pending.unredacted.operator.enrolled_time = Some(23);
    assert!(matches!(
        c.push(&[c.signed(ENTITY_WRITES, vec![update(pending, 2)], 4)]),
        Err(Error::Law(&law::NODE_MEMBER_WG_PUBLIC_KEY))
    ));

    let mut c = start()?;
    let node = enrolled_worker(&mut c)?;
    let mut rekeyed = node.clone();
    rekeyed.unredacted.reported.wg_public_key = [9; 32];
    assert!(matches!(
        c.push(&[report(&c, &rekeyed)]),
        Err(Error::Rule(Rule::NodeReportChangesMore))
    ));

    let v4 = |octets| NodeReportedHostAddresses::IPv4Address(IPv4Address { octets });
    let mapped = std::net::Ipv4Addr::new(10, 0, 0, 1)
        .to_ipv6_mapped()
        .octets();
    let mut mapped_underlay = node.clone();
    mapped_underlay.unredacted.reported.underlay_address =
        NodeReportedUnderlayAddress::IPv6Address(IPv6Address { octets: mapped });
    let hosts = |addresses| {
        let mut n = node.clone();
        n.unredacted.reported.host_addresses = addresses;
        n
    };
    for refused in [
        mapped_underlay,
        hosts(vec![NodeReportedHostAddresses::IPv6Address(IPv6Address {
            octets: mapped,
        })]),
        hosts(vec![v4([10, 0, 0, 2]), v4([10, 0, 0, 1])]),
        hosts(vec![v4([10, 0, 0, 9]), v4([10, 0, 0, 10])]),
    ] {
        assert!(matches!(
            c.push(&[report(&c, &refused)]),
            Err(Error::Rule(Rule::NodeReportForm))
        ));
    }
    let moved = hosts(vec![v4([10, 0, 0, 10]), v4([10, 0, 0, 9])]);
    c.push(&[report(&c, &moved)])
}

#[test]
fn route_publication_requires_the_appointed_principals_signature() -> Result<()> {
    let mut c = start()?;
    let tenant = c.tenant;
    let publish = |principal_id, signer| {
        let mut e = event(
            datamodel::operation_id::cluster::PUBLISH_CONNECTIVITY,
            Kind::ControlPrincipal,
            2,
            vec![create(ParticipantConnectivity {
                id: 1,
                principal_id,
                public: vec![],
                member: vec!["example.org:9443".into()],
            })],
        );
        sign(&tenant, &mut e, 2, &pair(signer), None).unwrap();
        e
    };
    assert!(c.push(&[publish(1, 2)]).is_err());
    assert!(c.push(&[publish(2, 1)]).is_err());
    let mut unsigned = publish(2, 2);
    unsigned.signature = None;
    assert!(c.push(&[unsigned]).is_err());
    c.push(&[publish(2, 2)])
}

#[test]
fn a_principal_can_report_only_its_own_inventory() -> Result<()> {
    let mut c = start()?;
    let report = |id| {
        let row = PrincipalInventory::from(LogicalPrincipalInventory {
            id: 1,
            principal_id: id,
            signing_key: cluster::signing_key(&pair(2)),
            material: KeyMaterialStatus {
                guard_keys: vec![1],
                private_keys: vec![],
                leader_shares: vec![],
                custodian_shares: vec![],
            },
        });
        let mut e = event(
            datamodel::operation_id::cluster::REPORT_INVENTORY,
            Kind::ControlPrincipal,
            2,
            vec![create(row)],
        );
        sign(&c.tenant, &mut e, 2, &pair(2), None).unwrap();
        e
    };
    let good = report(2);
    assert!(c.push(&[report(1)]).is_err());
    c.push(&[good])
}

#[test]
fn replay_rechecks_placements_and_ingresses_when_a_deny_is_enabled() -> Result<()> {
    let mut c = start()?;
    let mut allow = allow_nodes();
    allow.builtin = NodeAccessBuiltin::None;
    let mut nodes = allow.clone();
    nodes.id = 2;
    nodes.name = Name("deny placement".into());
    nodes.disabled = true;
    nodes.rule.effect = NodeAccessEffect::Deny;
    let mut domains = domain_policy(1);
    let mut ingress = crate::tests::https(2, "/");
    ingress.id = 1;
    c.push(&[
        c.signed(ENTITY_WRITES, vec![create(space(1, "default"))], 5),
        c.signed(ENTITY_WRITES, vec![create(recovery(1, 1))], 4),
        c.signed(
            ENTITY_WRITES,
            vec![
                create(allow),
                create(crate::tests::source(&[1])),
                create(nodes.clone()),
                create(domains.clone()),
            ],
            5,
        ),
        c.signed(
            ENTITY_WRITES,
            vec![create(crate::tests::deployment(2, 1, 1))],
            5,
        ),
        c.signed(ENTITY_WRITES, vec![create(ingress)], 5),
    ])?;

    nodes.disabled = false;
    domains.domains = vec![DomainPattern("other.example.org".into())];
    for deny in [update(nodes, 2), update(domains, 2)] {
        let write = c.signed(ENTITY_WRITES, vec![deny], 5);
        assert!(matches!(c.push(&[write]), Err(Error::Denied)));
    }
    Ok(())
}

#[test]
fn replay_of_a_certificate_move_requires_ingress_and_destination_access() -> Result<()> {
    let mut c = start()?;
    let mut allow = allow_nodes();
    allow.builtin = NodeAccessBuiltin::None;
    let secret = |id| {
        Secret::from(LogicalSecret {
            id,
            space_id: Some(SpaceNumber(id)),
            ingress_hostname: None,
            purpose: None,
            sealed: Some(crate::tests::content(Some(SpaceNumber(id)))),
        })
    };
    let ingress = |secret| crate::tests::certificate_ingress(1, secret);
    let mut domains = domain_policy(1);
    domains.space_id = SpaceNumber(2);
    c.push(&[
        c.signed(
            ENTITY_WRITES,
            vec![
                create(space(1, "source")),
                create(space(2, "destination")),
                create(allow),
            ],
            5,
        ),
        c.signed(
            ENTITY_WRITES,
            vec![create(recovery(1, 1)), create(recovery(2, 2))],
            4,
        ),
        c.signed(
            ENTITY_WRITES,
            vec![create(domains), create(crate::tests::source(&[2]))],
            5,
        ),
        c.signed(
            ENTITY_WRITES,
            vec![create(crate::tests::deployment(2, 2, 1))],
            5,
        ),
        c.signed(
            SECRET_VALUE,
            vec![
                create(secret(1)),
                create(secret_placement(1, Some(SpaceNumber(1)), "cert")),
            ],
            5,
        ),
        c.signed(ENTITY_WRITES, vec![create(ingress(1))], 5),
    ])?;
    let moved = c.signed(
        SECRET_MOVE,
        vec![
            Clone {
                entity: secret(2).into(),
                source_id: 1,
            },
            create(secret_placement(2, Some(SpaceNumber(2)), "cert")),
            update(ingress(2), 2),
            Delete {
                entity_type: EntityType::SecretPlacement,
                id: 1,
                version: 2,
            },
            Delete {
                entity_type: EntityType::Secret,
                id: 1,
                version: 2,
            },
        ],
        5,
    );
    // Keep administration rights while testing the two independent checks.
    for (version, restrict_secret) in [(2, false), (3, true)] {
        let mut grant = permissions::local_admin(2, 1, 2);
        let SpaceGrantTermsGrant::SpaceRules(rules) = &mut grant.terms.grant else {
            unreachable!()
        };
        for rule in &mut rules.rules {
            match &mut rule.kind {
                SpaceRuleKind::AuthzDeploymentRule(r) if !restrict_secret => r
                    .permissions
                    .retain(|p| *p != AuthzDeploymentPermission::ManageIngress),
                SpaceRuleKind::AuthzSecretRule(r) if restrict_secret => {
                    r.permissions.retain(|p| *p != AuthzSecretPermission::View)
                }
                _ => {}
            }
        }
        c.push(&[c.signed(ENTITY_WRITES, vec![update(grant, version)], 4)])?;
        assert!(matches!(
            c.push(std::slice::from_ref(&moved)),
            Err(Error::Denied)
        ));
    }
    let restore = c.signed(
        ENTITY_WRITES,
        vec![update(permissions::local_admin(2, 1, 2), 4)],
        4,
    );
    c.push(&[restore, moved])
}

#[test]
fn a_mount_replays_only_under_write_on_its_source_and_a_create_states_no_volume() -> Result<()> {
    use AuthzDeploymentPermission::{View, Write};
    let mut c = start()?;
    let stopped = |id, name: &str| {
        let mut d = crate::tests::deployment(id, 1, 1);
        d.unredacted.scheduling.running = false;
        d.unredacted.name = DeploymentName(name.into());
        d
    };
    let mut policy = allow_nodes();
    policy.builtin = NodeAccessBuiltin::None;
    c.push(&[
        c.signed(
            ENTITY_WRITES,
            vec![create(space(1, "default")), create(policy)],
            5,
        ),
        c.signed(ENTITY_WRITES, vec![create(recovery(1, 1))], 4),
        c.signed(ENTITY_WRITES, vec![create(crate::tests::source(&[1]))], 5),
        c.signed(
            ENTITY_WRITES,
            vec![create(stopped(2, "db")), create(stopped(3, "web"))],
            5,
        ),
    ])?;
    let mut stated = stopped(4, "other");
    stated.unredacted.volume_id = Some(9);
    assert!(matches!(
        c.push(&[c.signed(ENTITY_WRITES, vec![create(stated)], 5)]),
        Err(Error::Law(&law::DEPLOYMENT_VOLUME_FROM_MOVE))
    ));

    let grant = |deployments: Vec<u64>| {
        let access = SpaceRule {
            effect: SpaceRuleEffect::AuthzAllow(AuthzAllow {
                delegation_allowed: false,
            }),
            kind: SpaceRuleKind::AuthzSpaceAccessRule(AuthzSpaceAccessRule {
                permissions: vec![
                    AuthzSpaceAccessPermission::View,
                    AuthzSpaceAccessPermission::Manage,
                ],
            }),
        };
        let deployments = permissions::deployment_rule(vec![View, Write], Some(deployments));
        permissions::space_grant(1, 1, vec![access, deployments])
    };
    let mut web = stopped(3, "web");
    web.unredacted
        .dependencies
        .volumes
        .push(DeploymentVolume { deployment_id: 2 });
    let spec = web.redacted.spec.as_container_mut();
    spec.container
        .runtime
        .cross_deployment_mounts
        .push(CrossDeploymentMount {
            volume_index: 0,
            container_path: ContainerPath("/shared".into()),
            permission: FilePermission::ReadWrite,
        });
    let mount = |c: &Chain| c.signed(ENTITY_WRITES, vec![update(web.clone(), 2)], 5);
    c.push(&[c.signed(ENTITY_WRITES, vec![update(grant(vec![3]), 2)], 4)])?;
    assert!(matches!(c.push(&[mount(&c)]), Err(Error::Denied)));
    c.push(&[c.signed(ENTITY_WRITES, vec![update(grant(vec![2, 3]), 3)], 4)])?;
    c.push(&[mount(&c)])
}

#[test]
fn a_change_of_the_profile_of_a_node_replays_only_under_cluster_configure() -> Result<()> {
    use AuthzClusterAccessPermission as Access;
    use AuthzNodePermission::{Update as UpdateNode, View};
    let mut c = start()?;
    let mut node = enrolled_worker(&mut c)?;
    let grant = |configure: bool| {
        let rule = |kind| ClusterRule {
            effect: ClusterRuleEffect::AuthzAllow(AuthzAllow {
                delegation_allowed: false,
            }),
            kind,
        };
        let mut rules = vec![
            rule(ClusterRuleKind::AuthzNodeRule(AuthzNodeRule {
                permissions: vec![View, UpdateNode],
            })),
            rule(ClusterRuleKind::AuthzClusterAccessRule(
                AuthzClusterAccessRule {
                    permissions: vec![Access::View, Access::Manage],
                },
            )),
        ];
        if configure {
            rules.push(rule(ClusterRuleKind::AuthzClusterRule(AuthzClusterRule {
                permissions: vec![AuthzClusterPermission::Configure],
            })));
        }
        permissions::cluster_grant(1, 1, rules)
    };
    let write =
        |c: &Chain, n: &Node, version| c.signed(ENTITY_WRITES, vec![update(n.clone(), version)], 5);

    c.push(&[c.signed(ENTITY_WRITES, vec![update(grant(true), 2)], 4)])?;
    node.set_profile(Some(inline_profile("ops", "ssh-ed25519 AAAA")));
    c.push(&[write(&c, &node, 3)])?;
    node.set_profile(Some(inline_profile("ops", "ssh-ed25519 BBBB")));
    let mut other = node.clone();
    other.set_profile(Some(inline_profile("ops", "ssh-ed25519 CCCC")));
    let mut swapped = write(&c, &node, 4);
    swapped.mutations = write(&c, &other, 4).mutations;
    assert!(matches!(c.push(&[swapped]), Err(Error::Denied)));
    c.push(&[write(&c, &node, 4)])?;

    c.push(&[c.signed(ENTITY_WRITES, vec![update(grant(false), 3)], 4)])?;
    let mut edited = node.clone();
    edited.set_profile(Some(inline_profile("ops", "ssh-ed25519 CCCC")));
    let mut removed = node.clone();
    removed.set_profile(None);
    let mut renamed_and_edited = edited.clone();
    renamed_and_edited.unredacted.operator.name = Label("renamed".into());
    for refused in [edited, removed, renamed_and_edited] {
        assert!(matches!(
            c.push(&[write(&c, &refused, 5)]),
            Err(Error::Denied)
        ));
    }
    node.unredacted.operator.name = Label("renamed".into());
    c.push(&[write(&c, &node, 5)])?;
    node.unredacted.status = NodeLifecycleStatus::MemberDraining;
    c.push(&[write(&c, &node, 6)])?;
    node.unredacted.reported.underlay_address =
        NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
            octets: [10, 0, 1, 42],
        });

    let mut report = event(
        datamodel::operation_id::cluster::NODE_REPORT,
        Kind::Node,
        2,
        vec![update(node, 7)],
    );
    sign(&c.tenant, &mut report, 2, &pair(7), None)?;
    c.push(&[report])
}

#[test]
fn a_temporary_key_lifetime_is_bounded_and_starts_at_acceptance() -> Result<()> {
    let mut chain = start()?;
    let mut key = UserSigningKey {
        id: 2,
        public_key: pk(6),
        ..issuer_key()
    };
    for lifetime in [0, datamodel::authority::MAX_USER_KEY_LIFETIME + 1] {
        key.lifetime = lifetime;
        let issue = chain.signed(ENABLE_WRITES, vec![create(key.clone())], 4);
        assert!(matches!(
            chain.push(&[issue]),
            Err(Error::Law(&law::USER_SIGNING_KEY_LIFETIME_BOUND))
        ));
    }
    key.lifetime = 10;
    let mut issue = event(ENABLE_WRITES, Kind::User, 1, vec![create(key.clone())]);
    issue.header.author_time = 10;
    sign(&chain.tenant, &mut issue, 1, &pair(4), None)?;
    chain.push(&[issue])?;
    key.status = UserSigningKeyStatus::Revoked;
    let mut revoke = event(REVOKE_USER_SIGNING_KEY, Kind::User, 1, vec![update(key, 2)]);
    sign(&chain.tenant, &mut revoke, 2, &pair(6), None)?;
    let mut frame = chain.frame(&[revoke]);
    frame.time = 33;
    chain.seal(&mut frame);
    assert!(chain.verifier.apply(&frame).is_err());
    frame.time = 32;
    chain.seal(&mut frame);
    chain.apply(frame)
}

#[test]
fn revoking_one_signer_leaves_the_other_in_force() -> Result<()> {
    let mut c = start()?;
    let mut second = UserSigningKey {
        id: 2,
        public_key: pk(6),
        ..issuer_key()
    };
    c.push(&[c.signed(ENABLE_WRITES, vec![create(second.clone())], 4)])?;

    let mut first = issuer_key();
    let mut session = issuer_session();
    first.status = UserSigningKeyStatus::Revoked;
    second.status = UserSigningKeyStatus::Revoked;
    session.unredacted.status = UserSessionStatus::Revoked;
    let keys = vec![update(first, 2), update(second, 2)];
    for changes in [keys.clone(), vec![keys[0].clone(), update(session, 2)]] {
        assert!(
            c.push(&[c.signed(REVOKE_USER_SIGNING_KEY, changes, 5)])
                .is_err()
        );
    }
    c.push(&[c.revoke_issuer()])?;
    let mut revoke = c.signed(REVOKE_USER_SIGNING_KEY, vec![keys[1].clone()], 5);
    assert!(c.push(&[revoke.clone()]).is_err());
    sign(&c.tenant, &mut revoke, 2, &pair(6), None)?;
    c.push(&[revoke])
}

#[test]
fn a_registered_copy_survives_revoking_the_temporary_signing_key() -> Result<()> {
    let mut c = start()?;
    let mut invite = invites::user_link();
    invite.unredacted.id = 1;
    c.push(&[c.signed(CREATE_INVITE, vec![create(invite.clone())], 5)])?;
    let fragment = copy_link(&c.tenant, &pair(5), &issuer_key(), 23, 1, 0).unwrap();
    c.push(&[assigned_create(fragment.create.clone(), 1)])?;
    c.push(&[c.revoke_issuer()])?;
    let mut user = invites::invited();
    user.unredacted.id = 2;
    let mut accept = event(
        ACCEPT_INVITE,
        Kind::UserInvite,
        1,
        vec![
            create(user),
            create(invites::profile(2, "guest")),
            create(credential(2, 2, 6)),
        ],
    );
    sign_redemption(&c.tenant, &fragment, &mut accept);
    invite.unredacted.uses = 1;
    let consume = event(
        system::CONSUME_USER_INVITE,
        Kind::ControlPrincipal,
        2,
        vec![update(invite, 2)],
    );
    c.push(&[accept, consume])?;
    Ok(())
}

#[test]
fn recovery_always_verifies_both_proofs_and_requires_complete_replacement() -> Result<()> {
    let mut c = start()?;
    let mut recovery = UserRecovery {
        id: 1,
        user_id: 1,
        expires_at: 100,
        status: UserRecoveryStatus::Active,
    };
    c.push(&[c.signed(CREATE_RECOVERY, vec![create(recovery.clone())], 5)])?;
    let fragment = copy_link(&c.tenant, &pair(5), &issuer_key(), 23, 1, 1).unwrap();
    let mut u = admin();
    u.unredacted.status = UserStatus::RecoveringLocked;
    recovery.status = UserRecoveryStatus::Redeemed;
    let mut use_link = event(
        REDEEM_RECOVERY,
        Kind::UserRecovery,
        1,
        vec![
            update(u, 2),
            update(recovery, 2),
            create(credential(2, 1, 6)),
        ],
    );
    sign_redemption(&c.tenant, &fragment, &mut use_link);
    let issue = assigned_create(fragment.create.clone(), 1);
    assert!(c.push(&[issue.clone(), use_link.clone()]).is_err());
    let mut old = credential(1, 1, 4);
    old.status = UserKeyStatus::Revoked;
    use_link.mutations.insert(2, update(old, 2).into());
    assert!(c.push(&[issue.clone(), use_link.clone()]).is_err());
    let fake = copy_link(&c.tenant, &pair(7), &issuer_key(), 23, 1, 1).unwrap();
    sign_redemption(&c.tenant, &fake, &mut use_link);
    let forged = assigned_create(fake.create, 1);
    assert!(c.push(&[forged, use_link.clone()]).is_err());
    assert!(c.push(&[issue.clone(), use_link.clone()]).is_err());
    sign_redemption(&c.tenant, &fragment, &mut use_link);
    assert!(c.push(&[use_link.clone()]).is_err());
    let wrong = copy_link(&c.tenant, &pair(5), &issuer_key(), 23, 1, 2).unwrap();
    assert!(c.push(&[assigned_create(wrong.create, 1)]).is_err());
    c.push(&[issue])?;
    c.push(&[use_link.clone()])?;
    assert!(c.push(&[use_link]).is_err());
    assert!(
        c.push(&[c.signed(ENTITY_WRITES, vec![create(space(1, "one"))], 5)])
            .is_err()
    );
    Ok(())
}

#[test]
fn redacted_recovery_requires_the_exact_next_agent_invite_revocations() -> Result<()> {
    let mut c = start()?;
    let mut close = event(system::END_SESSIONS, Kind::ControlPrincipal, 2, vec![]);
    for id in 1..=3 {
        let mut link = invites::agent_link();
        link.unredacted.id = id;
        if id == 3 {
            link.unredacted.expires_at = 24;
        }
        c.push(&[c.signed(ENTITY_WRITES, vec![create(link.clone())], 5)])?;
        link.unredacted.status = AgentSessionInviteStatus::Revoked;
        close.mutations.push(update(link, 2).into());
    }
    let expired = close.mutations.pop().unwrap();
    let mut old = credential(1, 1, 4);
    old.status = UserKeyStatus::Revoked;
    let recover = c.root(
        RECOVER_ROOT_ADMIN,
        vec![update(old, 2), create(credential(2, 1, 6))],
    );
    close.header.author_time = 24;
    let frame = |writes: &[WriteEvent]| {
        let mut f = c.frame(writes);
        f.time = 24;
        c.seal(&mut f);
        f
    };
    let mut invalid = vec![
        frame(std::slice::from_ref(&recover)),
        frame(std::slice::from_ref(&close)),
    ];
    let mut omitted = close.clone();
    omitted.mutations.pop();
    let mut reversed = close.clone();
    reversed.mutations.reverse();
    let mut extra = close.clone();
    extra.mutations.push(expired);
    let mut altered = frame(&[recover.clone(), close.clone()]);
    altered.events[1].mutations[0].commitments[0][0] ^= 1;
    c.seal(&mut altered);
    invalid.push(altered);
    let mut mixed = close.clone();
    let mut session = issuer_session();
    session.unredacted.status = UserSessionStatus::Revoked;
    session.unredacted.user_id = 2;
    mixed.mutations.push(update(session.clone(), 2).into());
    for bad in [omitted, reversed, extra, mixed] {
        invalid.push(frame(&[recover.clone(), bad]));
    }
    let mut gap = frame(&[recover.clone(), close.clone()]);
    gap.write_seq += 1;
    gap.events[1].write_seq += 1;
    c.seal(&mut gap);
    invalid.push(gap);
    session.unredacted.user_id = 1;
    close.mutations.push(update(session, 2).into());
    let good = frame(&[recover, close]);
    for bad in invalid {
        assert!(c.apply(bad).is_err());
    }
    c.apply(good)
}

#[test]
fn approval_binds_agent_key_and_pickup_proves_possession() -> Result<()> {
    let mut c = start()?;
    let mut key = AgentSigningKey {
        id: 1,
        user_id: 1,
        user_key_id: Some(1),
        public_key: pk(7),
        lifetime: 1000,
        status: AgentSigningKeyStatus::AwaitingCollection,
    };
    let good = c.signed(APPROVE_AGENT_KEY, vec![create(key.clone())], 5);
    let mut bad = good.clone();
    bad.mutations
        .push(update(invites::request_agent("extra"), 2).into());
    assert!(c.push(&[bad]).is_err());
    let mut bad = good.clone();
    bad.header.operation_id = VIEWED_UPDATES;
    assert!(c.push(&[bad]).is_err());
    let mut wrong_key = key.clone();
    wrong_key.user_key_id = None;
    assert!(
        c.push(&[c.signed(APPROVE_AGENT_KEY, vec![create(wrong_key)], 5)])
            .is_err()
    );
    let mut fork = start()?;
    let mut approval = fork.frame(std::slice::from_ref(&good));
    approval.time = 24;
    fork.seal(&mut approval);
    fork.apply(approval)?;
    c.push(&[good])?;
    let tenant = c.tenant;
    let agent = |op, changes, seed, time| {
        let mut e = event(op, Kind::Agent, 1, changes);
        e.header.author_time = time;
        sign(&tenant, &mut e, 1, &pair(seed), None).unwrap();
        e
    };
    key.status = AgentSigningKeyStatus::Active;
    let pickup = |seed, time| {
        agent(
            COLLECT_AGENT_SESSION,
            vec![update(key.clone(), 2)],
            seed,
            time,
        )
    };
    assert!(c.push(&[pickup(6, 23)]).is_err());
    let mut bad = pickup(7, 23);
    bad.mutations[0].header.version = 4;
    assert!(c.push(&[bad]).is_err());
    // Approval was authored at 23 and accepted at 24. Reseal the same
    // fresh pickup on either side of the deadline.
    let mut frame = fork.frame(&[pickup(7, 900_023)]);
    frame.time = 900_024;
    fork.seal(&mut frame);
    assert!(matches!(
        fork.verifier.apply(&frame),
        Err(Error::Law(&law::AGENT_SIGNING_KEY_TRANSITION))
    ));
    frame.time -= 1;
    fork.seal(&mut frame);
    fork.apply(frame)?;
    c.push(&[pickup(7, 23)])?;
    assert!(c.push(&[pickup(7, 23)]).is_err());
    key.status = AgentSigningKeyStatus::Revoked;
    let revoke = |at| {
        agent(
            REVOKE_AGENT_SIGNING_KEY,
            vec![update(key.clone(), 3)],
            7,
            at,
        )
    };
    let mut frame = fork.frame(&[revoke(901_022)]);
    frame.time = 901_023;
    fork.seal(&mut frame);
    assert!(fork.verifier.apply(&frame).is_err());
    frame.time -= 1;
    fork.seal(&mut frame);
    fork.apply(frame)?;
    let mut old = credential(1, 1, 4);
    old.status = UserKeyStatus::Revoked;
    let remove = c.signed(REVOKE_USER_KEY, vec![update(old, 2)], 4);
    assert!(c.push(&[remove, revoke(23)]).is_err());
    c.push(&[revoke(23)])?;
    key.id = 2;
    key.status = AgentSigningKeyStatus::AwaitingCollection;
    let reused = c.signed(APPROVE_AGENT_KEY, vec![create(key)], 5);
    assert!(matches!(
        c.push(&[reused]),
        Err(Error::Law(&law::AGENT_SIGNING_KEY_ONE_KEY))
    ));
    Ok(())
}

struct SignedLog([u8; 32], Vec<Block>);

impl SignedLog {
    /// The frame of the last block after a change, sealed again by the
    /// leader where the block was signed.
    fn altered(&self, edit: impl FnOnce(&mut Block)) -> CoreStreamFrame {
        let mut block = self.1.last().expect("a block").clone();
        edit(&mut block);
        self.resealed(CoreStreamFrame::from_block(&block))
    }

    /// A changed frame of the last block, sealed again in the same way.
    fn resealed(&self, mut frame: CoreStreamFrame) -> CoreStreamFrame {
        let previous = &self.1[self.1.len() - 2];
        frame.core_head.hash = frame.history_hash(&previous.seal.core.hash);
        if !frame.signature.is_empty() {
            frame.signature = pair(2).sign(&frame.seal_digest(&self.0)).as_ref().to_vec();
        }
        frame
    }
}
impl BlockLog for SignedLog {
    fn sign(&mut self, p: &Proposal) -> io::Result<NonEmptyBytes> {
        Ok(NonEmptyBytes(
            pair(2).sign(&p.seal_digest(&self.0)).as_ref().to_vec(),
        ))
    }
    fn append(&mut self, b: &Block) -> io::Result<()> {
        self.1.push(b.clone());
        Ok(())
    }
}

fn webauthn(
    key: &ring::signature::EcdsaKeyPair,
    tenant: &[u8; 32],
    event: &mut WriteEvent,
    origin: &str,
) -> [u8; 16] {
    webauthn_proof(key, tenant, event, origin, None)
}

fn webauthn_proof(
    key: &ring::signature::EcdsaKeyPair,
    tenant: &[u8; 32],
    event: &mut WriteEvent,
    origin: &str,
    context: Option<[u8; 32]>,
) -> [u8; 16] {
    use base64ct::{Base64UrlUnpadded, Encoding};
    use datamodel::authority::WebAuthnAssertion;
    use sha2::{Digest, Sha256};
    let rng = ring::rand::SystemRandom::new();
    let mut proof = auth::authority::unsigned(1);
    event
        .header
        .nonce
        .get_or_insert_with(ProposedWrite::fresh_nonce);
    let nonce = auth::passkey::write_prefix().unwrap();
    let challenge = proof
        .challenge(tenant, &CoreEvent::from_full(event), context)
        .unwrap();
    let challenge = datamodel::authority::passkey_challenge(&nonce, &challenge);
    let encoded = Base64UrlUnpadded::encode_string(&challenge);
    let json = format!(r#"{{"type":"webauthn.get","challenge":"{encoded}","origin":"{origin}","crossOrigin":false}}"#).into_bytes();
    let mut data = Sha256::digest(b"example.org").to_vec();
    data.extend_from_slice(&[5, 0, 0, 0, 1]);
    let signed = [data.as_slice(), &Sha256::digest(&json)].concat();
    proof.signature = key.sign(&rng, &signed).unwrap().as_ref().to_vec();
    proof.scheme = datamodel::authority::ProofScheme::WebAuthn(WebAuthnAssertion {
        authenticator_data: data.try_into().unwrap(),
        client_data_json: json,
    });
    proof.compress_passkey(origin, &challenge);
    event.signature = Some(NonEmptyBytes(proof.encoded()));
    nonce
}

#[test]
fn native_signed_writes_replay_under_a_worker_policy() -> Result<()> {
    signed_flow(false, WriteTrust::VerifiedWrites)
}

#[test]
fn a_trusted_leader_also_requires_node_and_workload_signatures() -> Result<()> {
    signed_flow(false, WriteTrust::TrustedLeader)
}

#[test]
fn browser_admission_read_login_agent_pickup_and_logout_replay() -> Result<()> {
    signed_flow(true, WriteTrust::TrustedLeader)?;
    signed_flow(true, WriteTrust::VerifiedWrites)
}

fn submit(e: WriteEvent) -> Operation {
    Operation {
        signing_context_hint: None,
        header: e.header,
        signature: e.signature,
        changes: e
            .mutations
            .into_iter()
            .map(|m| m.try_into().unwrap())
            .collect(),
    }
}

fn test_passkey() -> (ring::signature::EcdsaKeyPair, UserKey) {
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = ring::signature::EcdsaKeyPair::generate_pkcs8(
        &ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING,
        &rng,
    )
    .unwrap();
    let passkey = ring::signature::EcdsaKeyPair::from_pkcs8(
        &ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING,
        pkcs8.as_ref(),
        &ring::rand::SystemRandom::new(),
    )
    .unwrap();
    let credential = UserKey {
        id: 1,
        user_id: 1,
        material: UserKeyMaterial::WebAuthnKey(WebAuthnKey {
            public_key: NonEmptyBytes(passkey.public_key().as_ref().to_vec()),
            credential_id: NonEmptyBytes(vec![2; 32]),
        }),
        status: UserKeyStatus::Active,
        label: String::new(),
    };
    (passkey, credential)
}

#[test]
fn origin_change_requires_a_permanent_key_and_an_exact_revocation_event() -> Result<()> {
    let (mut chain, mut events) = genesis();
    let mut settings = config();
    settings.unredacted.settings.auth.public_origin = Some("https://old.example.org".into());
    events.push(event(
        system::PROVISION_SETTINGS,
        Kind::Root,
        0,
        vec![create(settings.clone())],
    ));
    chain.push(&events)?;
    let mut grant = permissions::admin_grant(1, 1);
    grant.terms.grant = ClusterGrantTermsGrant::ClusterGrantTemplateId(1);
    let (_, mut passkey) = test_passkey();
    passkey.id = 2;
    let root = chain.root(
        ADMIT_ADMIN,
        vec![
            create(admin()),
            create(invites::profile(1, "admin")),
            create(grant),
            create(credential(1, 1, 4)),
        ],
    );
    let enable = chain.signed(ENABLE_WRITES, vec![create(issuer_key())], 4);
    chain.push(&[root])?;
    let register = chain.signed(REGISTER_USER_KEY, vec![create(passkey.clone())], 4);
    chain.push(&[register, enable])?;

    // Other settings can be signed with a temporary key.
    let datamodel::partitions::redacted::ClusterSettingsHost::SelfHosted(host) =
        &mut settings.redacted.settings.host
    else {
        unreachable!()
    };
    host.keep_local_copy.value = BoolSettingValue::Bool(true);
    chain.push(&[chain.signed(ENTITY_WRITES, vec![update(settings.clone(), 2)], 5)])?;
    settings.unredacted.settings.auth.public_origin = Some("https://new.example.org".into());
    let change = |seed| chain.signed(ENTITY_WRITES, vec![update(settings.clone(), 3)], seed);
    let by_signing_key = change(5);
    let by_key = change(4);
    passkey.status = UserKeyStatus::Revoked;
    let revoked = event(
        system::REVOKE_PASSKEYS,
        Kind::ControlPrincipal,
        2,
        vec![update(passkey, 2)],
    );
    assert!(chain.push(&[by_signing_key, revoked.clone()]).is_err());
    assert!(chain.push(std::slice::from_ref(&by_key)).is_err());
    assert!(chain.push(std::slice::from_ref(&revoked)).is_err());
    chain.push(&[by_key, revoked])?;
    settings.unredacted.settings.auth.public_origin = Some("https://old.example.org".into());
    chain.push(&[chain.signed(ENTITY_WRITES, vec![update(settings, 4)], 4)])?;
    Ok(())
}

#[test]
fn reverting_the_public_origin_does_not_restore_any_passkeys() -> Result<()> {
    let (_file, mut engine) = File::create("public-origin");
    let mut settings = config();
    settings.unredacted.settings.auth.public_origin = Some("https://example.org".into());
    engine.provision_settings(23, settings.clone())?;
    let mut log = Log::default();
    engine.commit(&mut log)?;
    let mut writer = engine.open_block(1, 24)?;
    let (_, first) = test_passkey();
    let mut second = first.clone();
    second.id = 3;
    second.material = UserKeyMaterial::WebAuthnKey(new_passkey(9));
    fixture(
        &mut writer,
        vec![
            create(admin()),
            create(invites::profile(1, "admin")),
            create(first),
            create(credential(2, 1, 4)),
            create(second),
        ],
    )?;
    writer.commit(&mut log)?;
    let mut changed = settings.clone();
    changed.unredacted.settings.auth.public_origin = None;
    engine.submit_fixture(25, op(vec![update(changed, 2)]), |_, _| Ok(()))?;
    engine.submit_fixture(25, op(vec![update(settings, 3)]), |_, _| Ok(()))?;
    engine.commit(&mut log)?;
    let frame = CoreStreamFrame::from_block(log.blocks.last().unwrap());
    assert_eq!(frame.events.len(), 3);
    let revoke = &frame.events[1];
    assert_eq!(revoke.header.operation_id, system::REVOKE_PASSKEYS);
    assert_eq!(
        revoke
            .mutations
            .iter()
            .map(|m| m.header.entity_id)
            .collect::<Vec<_>>(),
        [1, 3]
    );
    for id in 1..=3 {
        let key = engine.latest::<UserKey>(id)?.unwrap().value.unwrap();
        assert_eq!(key.status == UserKeyStatus::Revoked, id != 2);
    }
    Ok(())
}

fn signed_flow(browser: bool, trust: WriteTrust) -> Result<()> {
    let name = if browser {
        "signed-browser"
    } else if trust == WriteTrust::TrustedLeader {
        "trusted-machine"
    } else {
        "signed-writes"
    };
    let founding = custodian_founding(trust);
    let (_file, mut engine) = found(name, &founding)?;
    let (c, _) = genesis_from(&founding);
    let mut log = SignedLog(c.tenant, vec![]);
    engine.bootstrap_access(23, cluster::first_guard(&founding))?;
    let mut settings = config();
    settings.unredacted.settings.auth.public_origin = Some("https://example.org".into());
    engine.provision_settings(23, settings)?;
    engine.provision_defaults(23)?;
    engine.commit(&mut log)?;
    let policy = AuthorityPolicy {
        tenant: c.tenant,
        rp_id: "example.org".into(),
        origin: "https://example.org".into(),
    };
    let mut verifier = CoreVerifier::authenticated(policy.clone());
    verifier.apply(&CoreStreamFrame::from_block(&log.1[0]))?;
    let mut grant = permissions::admin_grant(2, 1);
    grant.terms.grant = ClusterGrantTermsGrant::ClusterGrantTemplateId(1);
    let (passkey, credential) = test_passkey();
    if browser {
        let UserKeyMaterial::WebAuthnKey(material) = credential.material else {
            unreachable!()
        };
        let proposal = datamodel::authority::admin_proposal(
            1,
            23,
            ProposedWrite::fresh_nonce(),
            "admin".into(),
            vec![9; 32],
            material,
        );
        let mut root = event(ADMIT_ADMIN, Kind::Root, 1, vec![]);
        root.header.nonce = Some(proposal.header.nonce);
        root.mutations = proposal.mutations;
        let context = scope_context(&engine, 0);
        root.signature = Some(root_proof(&c.control, &root, context, &[signer(1, 4)]));
        assert!(engine.admit_admin(23, submit(root.clone())).is_err());
        sign_as_root(&c.control, &mut root, context);
        engine.admit_admin(23, submit(root.clone()))?;
        assert!(engine.admit_admin(23, submit(root)).is_err());
        engine.commit(&mut log)?;
        let record = engine.passkey_record(vec![2; 32])?;
        engine.issue_session(23, record.revision, "browser".into(), [8; 32], 1)?;
        engine.commit(&mut log)?;
        assert!(
            CoreStreamFrame::from_block(log.1.last().unwrap())
                .events
                .is_empty()
        );
        let caller = Caller::UserSession(1);
        let key = UserSigningKey {
            id: 0,
            user_key_id: 1,
            user_id: 1,
            public_key: pk(5),
            lifetime: 976,
            status: UserSigningKeyStatus::Active,
        };
        let mut enable = event(ENABLE_WRITES, Kind::User, 1, vec![create(key.clone())]);
        let nonce = webauthn(&passkey, &c.tenant, &mut enable, &policy.origin);
        engine.credential_write(23, caller, &policy, nonce, submit(enable))?;
        engine.commit(&mut log)?;
        // Read access is revoked separately. A signing key can be used from
        // another bearer belonging to this user, including for releases.
        let record = engine.passkey_record(vec![2; 32])?;
        engine.issue_session(23, record.revision, "other".into(), [9; 32], 1)?;
        engine.commit(&mut log)?;
        let mut other = engine.latest::<UserSession>(2)?.unwrap().value.unwrap();
        other.redacted.token_hash = None;
        other.unredacted.status = UserSessionStatus::Revoked;
        let revoke_other = |seed| c.signed(VIEWED_UPDATES, vec![update(other.clone(), 2)], seed);
        assert!(engine.submit(23, caller, submit(revoke_other(6))).is_err());
        let alternate = Caller::UserSession(2);
        let request = release_request(
            c.tenant,
            engine.head().unwrap().block_seq.0,
            engine.control().unwrap().control_head,
        );
        engine.check_release(alternate, 23, &request)?;
        assert!(
            engine
                .submit(23, alternate, submit(revoke_other(5)))
                .is_err()
        );
        engine.submit(23, alternate, close_user_session(&engine, 2)?.at(23))?;
        engine.commit(&mut log)?;
        live_agent(&mut engine, &c, &mut log)?;
        if trust == WriteTrust::TrustedLeader {
            return Ok(());
        }
        live_links(&mut engine, &c, &mut log, &passkey, &policy)?;
        let mut key = key;
        key.id = 1;
        key.status = UserSigningKeyStatus::Revoked;
        let mut session = engine.latest::<UserSession>(1)?.unwrap().value.unwrap();
        let hidden = session.redacted.clone();
        session.redacted.requesting_address.clear();
        session.redacted.user_agent.clear();
        session.redacted.token_hash = None;
        session.unredacted.status = UserSessionStatus::Revoked;
        let revoke = |version| {
            c.signed(
                REVOKE_USER_SIGNING_KEY,
                vec![update(key.clone(), version)],
                5,
            )
        };
        let mixed = c.signed(
            REVOKE_USER_SIGNING_KEY,
            vec![update(key.clone(), 2), update(session, 2)],
            5,
        );
        for bad in [mixed, revoke(3)] {
            assert!(engine.submit(23, caller, submit(bad)).is_err());
            assert!(!engine.has_pending_writes());
        }
        engine.submit(24, caller, submit(revoke(2)))?;
        assert!(
            engine
                .submit(
                    24,
                    caller,
                    submit(c.signed(ENTITY_WRITES, vec![create(space(0, "blocked"))], 5))
                )
                .is_err()
        );
        engine.commit(&mut log)?;
        assert!(engine.session_identity(caller, 24).is_ok());
        engine.submit(24, caller, close_user_session(&engine, 1)?.at(24))?;
        engine.commit(&mut log)?;
        assert!(engine.session_identity(caller, 24).is_err());
        let stored = engine.latest::<UserSession>(1)?.unwrap().value.unwrap();
        assert_eq!(stored.redacted, hidden);
        assert_eq!(stored.unredacted.status, UserSessionStatus::Revoked);
        let mut worker = CoreVerifier::authenticated(AuthorityPolicy { ..policy.clone() });
        let (_replay_file, mut replay) = fresh_engine("signed-browser-replay");
        for b in &log.1 {
            for (i, write) in b.writes.iter().enumerate() {
                if write.header.operation_id == REDEEM_RECOVERY {
                    let mut missing = b.clone();
                    missing.writes.remove(i + 1);
                    assert!(matches!(replay.verify_next(&missing), Err(Error::Denied)));
                    for m in 0..2 {
                        let mut omit = b.clone();
                        omit.writes[i + 1].mutations.remove(m);
                        assert!(matches!(replay.verify_next(&omit), Err(Error::Denied)));
                    }
                    let mut extra = b.clone();
                    extra.writes[i + 1]
                        .mutations
                        .push(b.writes[0].mutations[0].clone());
                    assert!(matches!(replay.verify_next(&extra), Err(Error::Denied)));
                    let mut detached = b.clone();
                    detached.writes.remove(i);
                    assert!(matches!(replay.verify_next(&detached), Err(Error::Denied)));
                    let mut wrong = b.clone();
                    wrong.writes[i + 1].header.author += 1;
                    assert!(matches!(replay.verify_next(&wrong), Err(Error::Denied)));
                }
                let mut forged = b.clone();
                let mutation = &mut forged.writes[i].mutations[0];
                let value = mutation.body.payload.as_deref();
                mutation.body.payload = Some(match write.header.operation_id {
                    REVOKE_SESSION => {
                        let mut row = UserSession::decode(value.unwrap())?;
                        row.redacted.token_hash = None;
                        row.encoded()
                    }
                    REVOKE_AGENT_SESSION => {
                        let mut row = AgentSession::decode(value.unwrap())?;
                        let prior = replay
                            .latest::<AgentSession>(row.unredacted.id)?
                            .unwrap()
                            .value
                            .unwrap();
                        if prior.unredacted.status == AgentSessionStatus::Approved {
                            let mut premature = b.clone();
                            premature.writes[i].header.author_kind = Kind::Agent;
                            assert!(matches!(replay.verify_next(&premature), Err(Error::Denied)));
                        }
                        row.redacted.token.as_mut().unwrap().hash = None;
                        row.encoded()
                    }
                    REVOKE_LINK => {
                        let mut row = UserInvite::decode(value.unwrap())?;
                        row.redacted.label = None;
                        row.encoded()
                    }
                    _ => continue,
                });
                assert!(matches!(replay.verify_next(&forged), Err(Error::Denied)));
                let mut legacy = b.clone();
                legacy.writes[i].header.session = Some(UserSessionId(1));
                assert!(matches!(replay.verify_next(&legacy), Err(Error::Denied)));
            }
            if let Some(i) = b
                .writes
                .iter()
                .position(|w| w.header.operation_id == COLLECT_AGENT_SESSION)
            {
                let mut forged = b.clone();
                let session = &mut forged.writes[i + 1].mutations[0];
                let mut changed = AgentSession::decode(session.body.payload.as_deref().unwrap())?;
                changed.redacted.token.as_mut().unwrap().hash = Some(NonEmptyBytes(vec![15; 32]));
                session.body.payload = Some(changed.encoded());
                assert!(matches!(replay.verify_next(&forged), Err(Error::Denied)));
                let mut forged = b.clone();
                forged.writes.remove(i + 1);
                assert!(matches!(replay.verify_next(&forged), Err(Error::Denied)));
                let mut forged = b.clone();
                forged.writes[i].signature = None;
                assert!(matches!(replay.verify_next(&forged), Err(Error::Denied)));
            }
            replay.replay(b)?;
            let f = CoreStreamFrame::from_block(b);
            worker.apply(&f).unwrap_or_else(|err| {
                panic!(
                    "failed at block {} with operations {:?}: {err:?}",
                    f.block_seq,
                    f.events
                        .iter()
                        .map(|e| e.header.operation_id)
                        .collect::<Vec<_>>()
                )
            });
        }
        return Ok(());
    }
    let mut root = event(
        ADMIT_ADMIN,
        Kind::Root,
        1,
        vec![
            create(admin()),
            create(invites::profile(1, "admin")),
            create(grant),
            create(credential.clone()),
        ],
    );
    let context = scope_context(&engine, 0);
    sign_as_root(&c.control, &mut root, context);
    verifier.commit_signed(&mut engine, 23, None, root, &mut log)?;
    let record = engine.passkey_record(vec![2; 32])?;
    let caller = engine
        .issue_session(23, record.revision, "browser".into(), [9; 32], 1)?
        .caller;
    let login = engine.commit(&mut log)?.unwrap();
    assert_eq!(login.writes[0].header.operation_id, PASSKEY_LOGIN);
    assert_eq!(
        login.writes[0].mutations[0].header.entity_type,
        series::USER_SESSION
    );
    verifier.apply(&CoreStreamFrame::from_block(&login))?;

    let mut last = credential.clone();
    last.status = UserKeyStatus::Revoked;
    let mut revoke = event(REVOKE_USER_KEY, Kind::User, 1, vec![update(last, 2)]);
    let context = scope_context(&engine, 0);
    let nonce = webauthn_proof(&passkey, &c.tenant, &mut revoke, &policy.origin, context);
    assert!(matches!(
        engine.credential_write(23, caller, &policy, nonce, submit(revoke)),
        Err(Error::Law(&law::USER_KEY_RETAIN_SIGNING_KEY))
    ));
    let mut enable = event(ENABLE_WRITES, Kind::User, 1, vec![create(issuer_key())]);
    webauthn(
        &passkey,
        &c.tenant,
        &mut enable,
        "https://wrong.example.org",
    );
    assert!(
        verifier
            .commit_signed(&mut engine, 23, Some(caller), enable.clone(), &mut log)
            .is_err()
    );
    webauthn(&passkey, &c.tenant, &mut enable, &policy.origin);
    assert!(
        verifier
            .commit_signed(&mut engine, 23, None, enable.clone(), &mut log)
            .is_err()
    );
    let mut tampered = enable.clone();
    tampered.header.operation_id = PASSKEY_LOGIN;
    assert!(
        verifier
            .commit_signed(&mut engine, 23, Some(caller), tampered, &mut log)
            .is_err()
    );
    let mut mixed = enable.clone();
    mixed.mutations.insert(0, create(issuer_session()).into());
    assert!(
        verifier
            .commit_signed(&mut engine, 23, Some(caller), mixed, &mut log)
            .is_err()
    );
    assert!(!engine.has_pending_writes());
    let block = verifier.commit_signed(&mut engine, 23, Some(caller), enable, &mut log)?;
    assert_eq!(block.writes[0].mutations.len(), 1);
    assert_eq!(
        block.writes[0].mutations[0].header.entity_type,
        series::USER_SIGNING_KEY
    );
    let mut release = release_request(
        c.tenant,
        engine.head().unwrap().block_seq.0,
        engine.control().unwrap().control_head,
    );
    let before = engine.block_reference();
    engine.check_release(Caller::UserSession(1), 23, &release)?;
    assert_eq!(engine.block_reference(), before);
    assert!(
        engine
            .check_release(Caller::UserSession(2), 23, &release)
            .is_err()
    );
    release.signature = [0; 64];
    assert!(
        engine
            .check_release(Caller::UserSession(1), 23, &release)
            .is_err()
    );
    let before_profile = engine.authorisation_head(0);
    let identity = engine.latest::<User>(1)?;
    let mut profile = engine.latest::<UserProfile>(1)?.unwrap().value.unwrap();
    profile.redacted.name = Some(NonEmptyString("updated".into()));
    let mut altered = profile.clone();
    altered.redacted.email = Some(NonEmptyString("different".into()));
    let invalid = c.signed(ENTITY_WRITES, vec![update(altered, 2)], 5);
    assert!(matches!(
        engine.submit(23, caller, submit(invalid)),
        Err(Error::Denied)
    ));
    let mut write = event(
        ENTITY_WRITES,
        Kind::User,
        1,
        vec![create(space(2, "team")), update(profile, 2)],
    );
    sign(&c.tenant, &mut write, 1, &pair(5), None)?;
    verifier.commit_signed(
        &mut engine,
        23,
        Some(Caller::UserSession(1)),
        write,
        &mut log,
    )?;
    assert_eq!(
        engine
            .session_identity(Caller::UserSession(1), 23)?
            .principal_id,
        1
    );
    assert_eq!(engine.account(caller, 23)?.name.as_deref(), Some("updated"));
    assert_eq!(engine.authorisation_head(0), before_profile);
    assert_eq!(engine.latest::<User>(1)?, identity);
    assert_eq!(engine.history::<UserProfile>(1)?.len(), 2);
    // Explicit recovery installs the built-in local administrator. The
    // additional right to rotate the space key is a subsequent decision.
    for m in [
        create(recovery(0, 1)),
        update(permissions::local_admin(1, 1, 1), 2),
    ] {
        let mut grant = event(ENTITY_WRITES, Kind::User, 1, vec![m]);
        let context = scope_context(&engine, 1);
        let nonce = webauthn_proof(&passkey, &c.tenant, &mut grant, &policy.origin, context);
        engine.credential_write(23, caller, &policy, nonce, submit(grant))?;
        let block = engine.commit(&mut log)?.unwrap();
        verifier.apply(&CoreStreamFrame::from_block(&block))?;
    }
    custodial::rotate(&mut engine, &c, &mut log, &mut verifier)?;
    custodial::rotate_guard(&mut engine, &c, &mut log, &mut verifier)?;
    live_workload(&mut engine, &c, &mut log, &mut verifier, &passkey, &policy)?;
    if trust == WriteTrust::TrustedLeader {
        let (_file, mut replay) = fresh_engine("trusted-machine-replay");
        for block in &log.1 {
            replay.replay(block)?;
        }
        return Ok(());
    }
    proofs::live_native(&mut engine, &passkey, &policy)?;
    let block = engine.commit(&mut log)?.unwrap();
    verifier.apply(&CoreStreamFrame::from_block(&block))?;
    // The live writer accepts several independent requests before sealing.
    // A failed proof neither dirties the block nor consumes the nonce.
    let caller = Caller::UserSession(1);

    let key = UserSigningKey {
        id: 0,
        user_key_id: 1,
        user_id: 1,
        public_key: pk(6),
        lifetime: 975,
        status: UserSigningKeyStatus::Active,
    };
    let mut enable = event(ENABLE_WRITES, Kind::User, 1, vec![create(key)]);
    let nonce = webauthn(&passkey, &c.tenant, &mut enable, &policy.origin);
    assert!(
        engine
            .credential_write(23, caller, &policy, [0; 16], submit(enable.clone()))
            .is_err()
    );
    let mut empty = submit(enable.clone());
    empty.changes.clear();
    assert!(matches!(
        engine.credential_write(23, caller, &policy, nonce, empty),
        Err(Error::Denied)
    ));
    assert!(!engine.has_pending_writes());
    engine.credential_write(23, caller, &policy, nonce, submit(enable.clone()))?;
    // Losing the receipt and obtaining a fresh assertion does not change
    // the request identity, even though the leader issued another prefix.
    let mut retry = enable.clone();
    let fresh = webauthn(&passkey, &c.tenant, &mut retry, &policy.origin);
    assert_eq!(retry.header, enable.header);
    assert_ne!(retry.signature, enable.signature);
    for (prefix, attempt) in [(nonce, enable), (fresh, retry)] {
        assert!(
            engine
                .credential_write(23, caller, &policy, prefix, submit(attempt))
                .is_err()
        );
    }
    let mut write = c.signed(ENTITY_WRITES, vec![create(space(0, "new"))], 5);
    sign(&c.tenant, &mut write, 2, &pair(6), None).unwrap();
    let mut bad = write.clone();
    bad.signature = None;
    assert!(engine.submit(23, caller, submit(bad)).is_err());
    let mut bad = write.clone();
    bad.header.author_time = 22;
    assert!(engine.submit(23, caller, submit(bad)).is_err());
    engine.submit(23, caller, submit(write.clone()))?;
    assert!(engine.submit(23, caller, submit(write)).is_err());
    engine.commit(&mut log)?;
    verifier.apply(&CoreStreamFrame::from_block(log.1.last().unwrap()))?;
    assert_eq!(
        engine
            .signing_context(1, 23, "example.org", nonce)?
            .unwrap()
            .signing_keys
            .len(),
        2
    );
    let mut revoke_key = credential;
    revoke_key.status = UserKeyStatus::Revoked;
    let mut revoke = event(REVOKE_USER_KEY, Kind::User, 1, vec![update(revoke_key, 2)]);
    let context = scope_context(&engine, 0);
    // Native P-256 keys support login, so the last passkey can be removed.
    // Revocation still needs a permanent-key proof.
    let mut unsigned = revoke.clone();
    unsigned.signature = None;
    assert!(matches!(
        engine.submit(24, caller, submit(unsigned)),
        Err(Error::Denied)
    ));
    let nonce = webauthn_proof(&passkey, &c.tenant, &mut revoke, &policy.origin, context);
    engine.credential_write(24, caller, &policy, nonce, submit(revoke))?;
    assert!(
        engine
            .submit(
                24,
                caller,
                submit(c.signed(ENTITY_WRITES, vec![create(space(0, "blocked"))], 5))
            )
            .is_err()
    );
    engine.commit(&mut log)?;
    verifier.apply(&CoreStreamFrame::from_block(log.1.last().unwrap()))?;
    assert!(
        engine
            .signing_context(1, 24, "example.org", nonce)?
            .unwrap()
            .signing_keys
            .is_empty()
    );
    assert!(engine.session_identity(Caller::UserSession(1), 24).is_ok());
    let write = c.signed(ENTITY_WRITES, vec![create(space(4, "denied"))], 5);
    assert!(
        verifier
            .commit_signed(
                &mut engine,
                24,
                Some(Caller::UserSession(1)),
                write,
                &mut log
            )
            .is_err()
    );
    let mut worker = CoreVerifier::authenticated(policy);
    let (_file, mut replay) = fresh_engine("signed-credential-replay");
    for b in &log.1 {
        if let Some(i) = b
            .writes
            .iter()
            .position(|w| w.header.operation_id == REVOKE_USER_KEY)
        {
            let mut forged = b.clone();
            forged.writes[i].header.session = Some(UserSessionId(1));
            assert!(matches!(replay.verify_next(&forged), Err(Error::Denied)));
            let mut forged = b.clone();
            forged.writes[i].signature = None;
            assert!(matches!(replay.verify_next(&forged), Err(Error::Denied)));
        }
        replay.replay(b)?;
        worker.apply(&CoreStreamFrame::from_block(b))?;
    }
    Ok(())
}

#[test]
fn a_live_signature_needs_the_right_author_tenant_time_and_grant() -> Result<()> {
    let mut c = start()?;
    let write = c.signed(ENTITY_WRITES, vec![create(space(1, "team"))], 5);
    let mut changed = write.clone();
    sign(&[7; 32], &mut changed, 1, &pair(5), None).unwrap();
    assert!(c.push(&[changed.clone()]).is_err());
    changed.header.session = Some(UserSessionId(2));
    sign(&c.tenant, &mut changed, 1, &pair(5), None).unwrap();
    assert!(c.push(&[changed]).is_err());
    let mut late = c.frame(std::slice::from_ref(&write));
    late.time = 999;
    c.seal(&mut late);
    assert!(c.verifier.apply(&late).is_err());
    let remove = c.signed(
        ENTITY_WRITES,
        vec![Mutation::Delete {
            entity_type: EntityType::ClusterGrant,
            id: 1,
            version: 2,
        }],
        5,
    );
    assert!(c.push(std::slice::from_ref(&remove)).is_err());
    let mut remove = remove;
    let previous = c.previous(&remove);
    sign(&c.tenant, &mut remove, 1, &pair(4), previous)?;
    assert!(matches!(
        c.push(&[remove]),
        Err(Error::Law(&law::ACCESS_ADMIN_REMAINS))
    ));
    c.push(&[write])?;
    Ok(())
}

fn live_workload(
    engine: &mut Engine,
    c: &Chain,
    log: &mut SignedLog,
    verifier: &mut CoreVerifier,
    passkey: &ring::signature::EcdsaKeyPair,
    policy: &AuthorityPolicy,
) -> Result<()> {
    // This report has no core mutation. It still needs the member's own
    // proof, including when the cluster trusts the leader's history.
    let status =
        NodeReportedStatus::from(datamodel::entities::reported::LogicalNodeReportedStatus {
            node_id: 1,
            node_version: PositiveU32(1),
            missing_accounts: vec![],
            failures: Default::default(),
            proxy: None,
            runtime_versions: RuntimeVersions {
                containerd: Some(SoftwareVersion("1".into())),
                runc: None,
            },
            nvidia_driver_version: None,
            nvidia_container_toolkit_version: None,
        });
    let mut report = event(
        datamodel::operation_id::cluster::NODE_STATUS,
        Kind::Node,
        1,
        vec![create(status)],
    );
    report.header.nonce = Some(ProposedWrite::fresh_nonce());
    assert!(matches!(
        engine.submit(23, Caller::Node(1), submit(report.clone())),
        Err(Error::Denied)
    ));
    sign(&c.tenant, &mut report, 1, &pair(6), None)?;
    assert!(matches!(
        engine.submit(23, Caller::Node(1), submit(report.clone())),
        Err(Error::Denied)
    ));
    sign(&c.tenant, &mut report, 1, &pair(2), None)?;
    engine.submit(23, Caller::Node(1), submit(report))?;

    let user = Caller::UserSession(1);
    let account = SpaceServiceAccount {
        space_id: SpaceNumber(1),
        id: 0,
        name: Label("builder".into()),
    };
    let mut grant = permissions::space_grant(
        0,
        1,
        vec![
            SpaceRule {
                effect: SpaceRuleEffect::AuthzAllow(AuthzAllow {
                    delegation_allowed: false,
                }),
                kind: SpaceRuleKind::AuthzPlainValueRule(AuthzPlainValueRule {
                    permissions: vec![AuthzPlainValuePermission::Write],
                }),
            },
            SpaceRule {
                effect: SpaceRuleEffect::AuthzAllow(AuthzAllow {
                    delegation_allowed: false,
                }),
                kind: SpaceRuleKind::AuthzCustodyRule(AuthzCustodyRule {
                    permissions: vec![AuthzCustodyPermission::Rotate],
                }),
            },
        ],
    );
    grant.subjects = SpaceGrantSubjects::AuthzExactServiceAccounts(AuthzExactServiceAccounts {
        service_accounts: vec![1],
    });
    // Give both accounts the same ID and name. Only the cluster account
    // can read the cluster. Both have explicit space grants.
    let cluster_account = ClusterServiceAccount {
        id: 0,
        name: account.name.clone(),
    };
    let subject = AuthzExactClusterServiceAccounts {
        service_accounts: vec![1],
    };
    let mut cluster_grant = permissions::cluster_grant(
        0,
        1,
        vec![ClusterRule {
            effect: ClusterRuleEffect::AuthzAllow(AuthzAllow {
                delegation_allowed: false,
            }),
            kind: ClusterRuleKind::AuthzClusterRule(AuthzClusterRule {
                permissions: vec![AuthzClusterPermission::View],
            }),
        }],
    );
    cluster_grant.subjects =
        ClusterGrantSubjects::AuthzExactClusterServiceAccounts(subject.clone());
    let mut binding = grant.clone();
    binding.subjects = SpaceGrantSubjects::AuthzExactClusterServiceAccounts(subject);
    let mut deployment = crate::tests::deployment(0, 1, 1);
    deployment
        .unredacted
        .spec
        .as_container_mut()
        .service_account = Some(ServiceAccountRef::space(1));
    let mut another = deployment.clone();
    another.unredacted.name = DeploymentName("other".into());
    another.unredacted.spec.as_container_mut().service_account =
        Some(ServiceAccountRef::cluster(1));
    engine.submit(
        23,
        user,
        submit(c.signed(
            ENTITY_WRITES,
            vec![create(Source {
                id: 0,
                ..crate::tests::source(&[1])
            })],
            5,
        )),
    )?;
    for (scope, change) in [
        (1, create(account)),
        (0, create(cluster_account)),
        (0, create(cluster_grant)),
        (1, create(grant)),
        (1, create(binding)),
    ] {
        let before = engine.authorisation_head(scope);
        let unrelated = engine.authorisation_head(1 - scope);
        let mut write = event(ENTITY_WRITES, Kind::User, 1, vec![change]);
        let context = scope_context(engine, scope);
        sign(&c.tenant, &mut write, 1, &pair(5), context)?;
        assert!(!submit(write.clone()).needs_challenge());
        assert!(engine.submit(23, user, submit(write.clone())).is_err());
        let nonce = webauthn_proof(passkey, &c.tenant, &mut write, &policy.origin, context);
        assert!(submit(write.clone()).needs_challenge());
        engine.credential_write(23, user, policy, nonce, submit(write))?;
        let block = engine.commit(log)?.unwrap();
        verifier.apply(&CoreStreamFrame::from_block(&block))?;
        assert_eq!(engine.authorisation_head(scope).seq, before.seq + 1);
        assert_eq!(engine.authorisation_head(1 - scope), unrelated);
        assert_eq!(
            engine.authorisation_head(scope),
            verifier.authorisation_head(scope)
        );
    }
    for change in [create(deployment), create(another)] {
        engine.submit(23, user, submit(c.signed(ENTITY_WRITES, vec![change], 5)))?;
    }
    engine.commit(log)?;
    verifier.apply(&CoreStreamFrame::from_block(log.1.last().unwrap()))?;

    // Replace a key after the node signed the session. Even a valid
    // leader seal cannot make that substitution an authorised node write.
    let instances = engine.records::<Instance>()?;
    assert_eq!(instances.len(), 2);
    let session = |key, instance_id| {
        InstanceSession::from(LogicalInstanceSession {
            signing_public_key: Some(pk(key)),
            id: 0,
            instance_id,
            node_id: 1,
            service_account: if instance_id == instances[0].id {
                ServiceAccountRef::space(1)
            } else {
                ServiceAccountRef::cluster(1)
            },
            secret_hash: [9; 32],
        })
    };
    let op = datamodel::operation_id::cluster::INSTANCE_SESSION;
    let mut issue = event(
        op,
        Kind::Node,
        1,
        vec![create(session(41, instances[0].id))],
    );
    let mut missing = session(41, instances[0].id);
    missing.unredacted.signing_public_key = None;
    let mut no_key = event(op, Kind::Node, 1, vec![create(missing.clone())]);
    sign(&c.tenant, &mut no_key, 1, &pair(2), None)?;
    assert!(matches!(
        engine.submit(23, Caller::Node(1), submit(no_key.clone())),
        Err(Error::Denied)
    ));
    issue.header.nonce = Some(ProposedWrite::fresh_nonce());
    assert!(matches!(
        engine.submit(23, Caller::Node(1), submit(issue.clone())),
        Err(Error::Denied)
    ));
    sign(&c.tenant, &mut issue, 1, &pair(2), None)?;
    let mut forged = issue.clone();
    forged.mutations[0] = create(session(42, instances[0].id)).into();
    assert!(engine.submit(23, Caller::Node(1), submit(forged)).is_err());
    engine.submit(23, Caller::Node(1), submit(issue))?;
    // The second session has its own account and key.
    let mut wrong_account = session(42, instances[1].id);
    wrong_account.unredacted.service_account = ServiceAccountRef::space(1);
    let mut wrong = event(op, Kind::Node, 1, vec![create(wrong_account)]);
    sign(&c.tenant, &mut wrong, 1, &pair(2), None)?;
    assert!(engine.submit(23, Caller::Node(1), submit(wrong)).is_err());
    let mut second = event(
        op,
        Kind::Node,
        1,
        vec![create(session(42, instances[1].id))],
    );
    sign(&c.tenant, &mut second, 1, &pair(2), None).unwrap();
    engine.submit(23, Caller::Node(1), submit(second))?;
    engine.commit(log)?;
    let frame = CoreStreamFrame::from_block(log.1.last().unwrap());
    let verified = engine
        .control()
        .unwrap()
        .state
        .verification
        .value
        .write_trust
        == WriteTrust::VerifiedWrites;
    let reseal = |mut altered: CoreStreamFrame, log: &SignedLog| {
        let previous = &log.1[log.1.len() - 2].seal.core.hash;
        altered.core_head.hash = altered.history_hash(previous);
        altered.signature = pair(2)
            .sign(&altered.seal_digest(&c.tenant))
            .as_ref()
            .to_vec();
        altered
    };
    let mut bad = frame.clone();
    missing.unredacted.id = 1;
    bad.events[0].mutations[0].unredacted = Some(missing.unredacted.encoded());
    bad.events[0].header = no_key.header;
    bad.events[0].signature = no_key.signature.map(|v| v.0);
    assert!(verifier.apply(&reseal(bad.clone(), log)).is_err());
    if verified {
        let mut swapped = frame.clone();
        let mut replacement = session(42, instances[0].id).unredacted;
        replacement.id = 1;
        swapped.events[0].mutations[0].unredacted = Some(replacement.encoded());
        assert!(verifier.apply(&reseal(swapped, log)).is_err());
    } else {
        // Older trusted histories contained unsigned bearer-only sessions.
        let mut legacy = CoreVerifier::authenticated(policy.clone());
        for block in &log.1[..log.1.len() - 1] {
            legacy.apply(&CoreStreamFrame::from_block(block))?;
        }
        bad.events[0].signature = None;
        legacy.apply(&reseal(bad, log))?;
    }
    verifier.apply(&frame)?;

    let cluster_caller = Caller::InstanceSession(2);
    let local_caller = Caller::InstanceSession(1);
    assert!(
        !engine
            .permissions(local_caller, 23)?
            .cluster(AuthzClusterPermission::View)
    );
    assert!(
        engine
            .permissions(cluster_caller, 23)?
            .cluster(AuthzClusterPermission::View)
    );
    assert_eq!(
        engine.session_identity(cluster_caller, 23)?.kind,
        datamodel::protocols::SessionKind::ClusterInstance
    );
    let write = |id, key, kind| {
        let mut e = event(
            ENTITY_WRITES,
            kind,
            1,
            vec![create(VaultDirectory::from(LogicalVaultDirectory {
                id: 0,
                space_id: SpaceNumber(1),
                key: FileName(format!("built-{id}")),
                parent_id: None,
            }))],
        );
        e.header.session = Some(InstanceSessionId(id));
        sign(&c.tenant, &mut e, id, &pair(key), None).unwrap();
        e
    };
    let caller = Caller::InstanceSession(1);
    assert!(
        engine
            .submit(23, caller, submit(write(2, 42, Kind::SpaceServiceAccount)))
            .is_err()
    );
    for bad in [
        write(1, 42, Kind::SpaceServiceAccount),
        write(2, 41, Kind::SpaceServiceAccount),
    ] {
        assert!(engine.submit(23, caller, submit(bad)).is_err());
    }
    let mut unsigned = write(1, 41, Kind::SpaceServiceAccount);
    unsigned.signature = None;
    assert!(engine.submit(23, caller, submit(unsigned)).is_err());
    engine.submit(23, caller, submit(write(1, 41, Kind::SpaceServiceAccount)))?;
    engine.commit(log)?;
    let frame = CoreStreamFrame::from_block(log.1.last().unwrap());
    if verified {
        for invalid in [
            write(1, 42, Kind::SpaceServiceAccount),
            write(2, 41, Kind::SpaceServiceAccount),
        ] {
            let mut bad = frame.clone();
            bad.events[0].header = invalid.header;
            bad.events[0].signature = invalid.signature.map(|v| v.0);
            assert!(verifier.apply(&reseal(bad, log)).is_err());
        }
    }
    verifier.apply(&frame)?;

    // Even with the right session and signing key, claiming the matching
    // numeric ID from the other account type must fail.
    let wrong_kind = write(2, 42, Kind::SpaceServiceAccount);
    assert!(
        engine
            .submit(23, cluster_caller, submit(wrong_kind.clone()))
            .is_err()
    );
    engine.submit(
        23,
        cluster_caller,
        submit(write(2, 42, Kind::ClusterServiceAccount)),
    )?;
    let block = engine.commit(log)?.unwrap();
    let frame = CoreStreamFrame::from_block(&block);
    if verified {
        let mut altered = frame.clone();
        altered.events[0].header = wrong_kind.header;
        altered.events[0].signature = wrong_kind.signature.map(|s| s.0);
        assert!(verifier.apply(&reseal(altered, log)).is_err());
    }
    verifier.apply(&frame)?;

    // Finish the user's rotation before the workload requests the next epoch.
    engine.write(23, |w| establish_key_as(w, 3, &pair(2)))?;
    let block = engine.commit(log)?.unwrap();
    verifier.apply(&CoreStreamFrame::from_block(&block))?;
    let pending = CustodialKey {
        id: 0,
        scope: datamodel::custody::Scope::Space(SpaceNumber(1)).into(),
        epoch: PositiveU64(3),
        state: CustodialKeyState::Pending(Pending {}),
    };
    let mut request = event(
        ROTATE_CUSTODIAL_KEYS,
        Kind::SpaceServiceAccount,
        1,
        vec![create(pending)],
    );
    request.header.session = Some(InstanceSessionId(1));
    sign(&c.tenant, &mut request, 1, &pair(41), None)?;
    engine.submit(23, caller, submit(request))?;
    let block = engine.commit(log)?.unwrap();
    verifier.apply(&CoreStreamFrame::from_block(&block))?;
    Ok(())
}

fn live_agent(engine: &mut Engine, c: &Chain, log: &mut SignedLog) -> Result<()> {
    let owner = Caller::UserSession(1);
    let link = invites::agent_link();
    engine.submit(
        23,
        owner,
        submit(c.signed(ENTITY_WRITES, vec![create(link)], 5)),
    )?;
    engine.commit(log)?;
    // Both paths produce a replayable key revocation. Only the first
    // session activates the token prepared with its request.
    for (id, name, collect) in [(1, "agent", true), (2, "cancelled", false)] {
        // The second caller uses copy ID 2 of the same parent invite, ID 1.
        let prepared =
            auth::authority::copy_agent_link(&c.tenant, &pair(5), &issuer_key(), 23, 1).unwrap();
        let copy_id = engine.register_link_key(23, as_operation(prepared.create))?;
        engine.commit(log)?;
        let mut pending = invites::request_agent(name);
        let seed = 6 + id as u8;
        pending.unredacted.requested_signing_key = Some(pk(seed));
        let mut request = event(
            REQUEST_AGENT_SESSION,
            Kind::AgentSessionInvite,
            1,
            vec![create(pending)],
        );
        request.header.nonce = Some(ProposedWrite::fresh_nonce());
        assert!(
            engine
                .submit(
                    23,
                    Caller::AgentSessionInvite(copy_id + 1),
                    submit(request.clone())
                )
                .is_err()
        );
        engine.submit(23, Caller::AgentSessionInvite(copy_id), submit(request))?;
        engine.commit(log)?;
        let mut k = AgentSigningKey {
            id: 0,
            user_id: 1,
            user_key_id: Some(1),
            public_key: pk(6),
            lifetime: 800,
            status: AgentSigningKeyStatus::AwaitingCollection,
        };
        assert!(
            engine
                .session_identity(Caller::AgentSession(id), 23)
                .is_err()
        );
        let pending = engine.latest::<AgentSession>(id)?.unwrap().value.unwrap();
        let approve = |k| submit(c.signed(APPROVE_AGENT_KEY, vec![create(k)], 5));
        assert!(engine.submit(23, owner, approve(k.clone())).is_err());
        k.public_key = pk(seed);
        let mut unsigned = approve(k.clone());
        unsigned.signature = None;
        assert!(engine.submit(23, owner, unsigned).is_err());
        let mut wrong = k.clone();
        wrong.user_key_id = None;
        assert!(engine.submit(23, owner, approve(wrong)).is_err());
        assert!(
            engine
                .submit(
                    23,
                    owner,
                    submit(c.signed(VIEWED_UPDATES, vec![create(k.clone())], 5))
                )
                .is_err()
        );
        engine.submit(23, owner, approve(k.clone()))?;
        let b = engine.commit(log)?.unwrap();
        assert_eq!(b.writes.len(), 2);
        assert_eq!(b.writes[0].mutations.len(), 1);
        assert_eq!(
            b.writes[1].header.operation_id,
            system::APPROVE_AGENT_SESSION
        );
        let saved = engine.latest::<AgentSession>(id)?.unwrap().value.unwrap();
        assert_eq!(saved.unredacted.signing_key_id, Some(id));
        assert_eq!(saved.redacted, pending.redacted);
        assert!(
            engine
                .session_identity(Caller::AgentSession(id), 23)
                .is_err()
        );
        assert!(engine.collect_agent(23, id, None).is_err());
        k.id = id;
        let offer = datamodel::protocols::AgentPickup {
            status: AgentSessionStatus::Approved,
            cluster: c.tenant,
            pending_key: Some(k.clone()),
            issued_at: 23,
        };
        assert!(auth::authority::activate_agent(&c.tenant, 1, &offer, &pair(6)).is_none());
        let write = auth::authority::activate_agent(&c.tenant, 1, &offer, &pair(seed)).unwrap();
        let pickup = WriteEvent {
            header: write.header.into(),
            signature: write.signature,
            mutations: write.mutations,
        };
        if collect {
            let mut unsigned = pickup.clone();
            unsigned.signature = None;
            assert!(
                engine
                    .collect_agent(23, id, Some(submit(unsigned)))
                    .is_err()
            );
            let mut incomplete = pickup.clone();
            incomplete.mutations.pop();
            assert!(
                engine
                    .collect_agent(23, id, Some(submit(incomplete)))
                    .is_err()
            );
            assert_eq!(
                engine.collect_agent(23, id, Some(submit(pickup.clone())))?,
                AgentSessionStatus::Active
            );
            assert!(
                engine
                    .collect_agent(23, id, Some(submit(pickup.clone())))
                    .is_err()
            );
            engine.commit(log)?;
            let agent = Caller::AgentSession(id);
            let session = engine.session_identity(agent, 23)?;
            let mut request = release_request(
                c.tenant,
                engine.head().unwrap().block_seq.0,
                engine.control().unwrap().control_head,
            );
            request.context.requester = datamodel::protocols::Requester::AgentSigningKey;
            request.context.requester_id = id;
            request.context.expires_at = 900;
            request.signature = pair(seed)
                .sign(&request.digest())
                .as_ref()
                .try_into()
                .unwrap();
            engine.check_release(agent, 822, &request)?;
            assert!(engine.check_release(agent, 823, &request).is_err());
            assert!(engine.check_release(owner, 23, &request).is_err());
            let mut revoked = k.clone();
            revoked.status = AgentSigningKeyStatus::Revoked;
            let mut unsigned = event(
                REVOKE_AGENT_SIGNING_KEY,
                Kind::Agent,
                1,
                vec![update(revoked, 3)],
            );
            unsigned.header.nonce = Some(ProposedWrite::fresh_nonce());
            assert!(engine.submit(23, agent, submit(unsigned)).is_err());
            let context = engine.signing_context(1, 23, "", [0; 16])?.unwrap();
            assert_eq!(context.agent_key_times, [23]);
            assert_eq!(context.signing_key_times, [23]);
            assert_eq!(session.expires_at, 23 + 2_000_000);
            let keys = |now| {
                engine
                    .signing_context(1, now, "", [0; 16])
                    .map(|v| v.unwrap().agent_keys)
            };
            assert_eq!(keys(822)?.len(), 1);
            assert!(keys(823)?.is_empty());
            assert!(
                engine
                    .session_identity(Caller::AgentSession(id), 823)
                    .is_ok()
            );
            assert!(
                engine
                    .session_identity(Caller::AgentSession(id), session.expires_at)
                    .is_err()
            );
            engine.submit(23, owner, close_agent_session(engine, id)?.at(23))?;
            engine.commit(log)?;
            assert_eq!(
                engine
                    .latest::<AgentSigningKey>(id)?
                    .unwrap()
                    .value
                    .unwrap()
                    .status,
                AgentSigningKeyStatus::Active
            );
        }
        k.status = AgentSigningKeyStatus::Revoked;
        let version = if collect { 3 } else { 2 };
        engine.submit(
            23,
            owner,
            submit(c.signed(REVOKE_AGENT_SIGNING_KEY, vec![update(k, version)], 5)),
        )?;
        engine.commit(log)?;
        if !collect {
            assert!(engine.collect_agent(23, id, Some(submit(pickup))).is_err());
            assert!(!engine.has_pending_writes());
            assert_eq!(
                engine
                    .latest::<AgentSession>(id)?
                    .unwrap()
                    .value
                    .unwrap()
                    .unredacted
                    .status,
                AgentSessionStatus::Approved
            );
            engine.submit(23, owner, close_agent_session(engine, id)?.at(23))?;
            engine.commit(log)?;
        }
        assert!(
            engine
                .session_identity(Caller::AgentSession(id), 23)
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn revocation_does_not_retract_an_endorsed_sibling() -> Result<()> {
    let mut c = start()?;
    let second = c.signed(REGISTER_USER_KEY, vec![create(credential(2, 1, 7))], 4);
    c.push(&[second])?;
    let mut old = credential(1, 1, 4);
    old.status = UserKeyStatus::Revoked;
    let revoke = c.signed(REVOKE_USER_KEY, vec![update(old, 2)], 4);
    let mut enable = c.signed(
        ENABLE_WRITES,
        vec![create(UserSigningKey {
            id: 2,
            user_id: 1,
            user_key_id: 2,
            public_key: pk(8),
            lifetime: 976,
            status: UserSigningKeyStatus::Active,
        })],
        4,
    );
    sign(&c.tenant, &mut enable, 2, &pair(7), None).unwrap();
    c.push(&[revoke, enable])?;
    let mut write = c.signed(ENTITY_WRITES, vec![create(space(1, "live"))], 5);
    assert!(c.push(&[write.clone()]).is_err());
    sign(&c.tenant, &mut write, 2, &pair(8), None).unwrap();
    c.push(&[write])
}

#[test]
fn assigned_ids_cannot_authorize_replay_and_failed_frames_do_not_consume_the_nonce() -> Result<()> {
    let mut c = start()?;
    let first = c.signed(ENTITY_WRITES, vec![create(space(1, "team"))], 5);
    let mut second = first.clone();
    second.mutations = vec![create(space(2, "team")).into()];
    let proof = datamodel::authority::WriteProof::decode(&first.signature.as_ref().unwrap().0)?;
    assert_eq!(
        proof.challenge(&c.tenant, &CoreEvent::from_full(&first), None)?,
        proof.challenge(&c.tenant, &CoreEvent::from_full(&second), None)?
    );
    assert!(c.push(&[first.clone(), second.clone()]).is_err());
    c.push(&[first])?;
    let mut empty = c.frame(&[]);
    empty.write_seq += 1;
    empty.time = 1_000_000;
    c.seal(&mut empty);
    c.verifier.apply(&empty)?;
    c.seq += 1;
    c.write_seq += 1;
    assert!(c.push(&[second]).is_err());
    Ok(())
}

#[test]
fn authored_write_encoding_example() -> Result<()> {
    let mut e = event(
        ENTITY_WRITES,
        Kind::User,
        5,
        vec![Delete {
            entity_type: EntityType::Space,
            id: 7,
            version: 4,
        }],
    );
    e.header.author_time = 1_700_000_000_000;
    let p = auth::authority::unsigned(9);
    e.header.nonce = Some(std::array::from_fn(|i| 32 + i as u8));
    let digest = p.challenge(
        &std::array::from_fn(|i| i as u8),
        &CoreEvent::from_full(&e),
        None,
    )?;
    assert_eq!(
        digest.map(|b| format!("{b:02x}")).concat(),
        "1f2e8bd5e8394213b4878c6fdbcfac32ad2060da17954af444be26cf27f61465"
    );
    Ok(())
}

#[test]
fn appendix_d_agent_proposal_digest() -> Result<()> {
    let value = PlainValue::from(LogicalPlainValue {
        id: 18,
        space_id: SpaceNumber(2),
        value: "info".into(),
    });
    let mut e = event(ENTITY_WRITES, Kind::Agent, 7, vec![update(value, 4)]);
    e.header.author_time = -1;
    e.header.nonce = Some([1, 2, 3, 4, 5, 6, 7, 8]);
    let digest =
        auth::authority::unsigned(5).challenge(&[0x11; 32], &CoreEvent::from_full(&e), None)?;
    assert_eq!(
        digest.map(|b| format!("{b:02x}")).concat(),
        "6acf70e345ffc79e9afb10538f8743385bd5906c181fa6456d973bbfe8837db1"
    );
    Ok(())
}

fn new_passkey(id: u8) -> WebAuthnKey {
    let rng = ring::rand::SystemRandom::new();
    let alg = &ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING;
    let private = ring::signature::EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
    let pair = ring::signature::EcdsaKeyPair::from_pkcs8(alg, private.as_ref(), &rng).unwrap();
    WebAuthnKey {
        credential_id: NonEmptyBytes(vec![id; 32]),
        public_key: NonEmptyBytes(pair.public_key().as_ref().to_vec()),
    }
}

fn live_links(
    engine: &mut Engine,
    c: &Chain,
    log: &mut SignedLog,
    passkey: &ring::signature::EcdsaKeyPair,
    policy: &AuthorityPolicy,
) -> Result<()> {
    use datamodel::authority::redemption;
    let mut invitation = None;
    let mut guest = None;
    let caller = Caller::UserSession(1);
    for recovery in [false, true] {
        let (create_op, operation, author, parent, target) = if recovery {
            let r = UserRecovery {
                id: 0,
                user_id: 2,
                expires_at: 999,
                status: UserRecoveryStatus::Active,
            };
            (
                CREATE_RECOVERY,
                REDEEM_RECOVERY,
                Kind::UserRecovery,
                create(r),
                2,
            )
        } else {
            let mut i = invites::user_link();
            i.unredacted.max_uses = Some(PositiveU32(5));
            (CREATE_INVITE, ACCEPT_INVITE, Kind::UserInvite, create(i), 0)
        };
        engine.submit(23, caller, submit(c.signed(create_op, vec![parent], 5)))?;
        engine.commit(log)?;
        if recovery {
            // Even an otherwise valid recovery create cannot repurpose a
            // public key that already belongs to an invitation.
            let invite = engine.latest::<UserInviteKey>(1)?.unwrap().value.unwrap();
            let mut duplicate = CopyKey::proposal(&issuer_key(), 23, 1, target, invite.public_key);
            let mut signed = event(REGISTER_LINK_KEY, Kind::User, 1, vec![]);
            signed.header.nonce = Some(duplicate.header.nonce);
            signed.mutations = duplicate.mutations.clone();
            sign(&c.tenant, &mut signed, 1, &pair(5), None).unwrap();
            duplicate.signature = signed.signature;
            assert!(
                engine
                    .register_link_key(23, as_operation(duplicate))
                    .is_err()
            );
        }
        let prepared = copy_link(&c.tenant, &pair(5), &issuer_key(), 23, 1, target).unwrap();
        let evidence = prepared.create.clone();
        // No use or credential change is committed with registration.
        let key_id = engine.register_link_key(23, as_operation(evidence.clone()))?;
        assert!(
            engine
                .register_link_key(23, as_operation(evidence.clone()))
                .is_err()
        );
        let fragment = prepared.fragment(key_id);
        let check = signed_link_check(&fragment, operation).unwrap();
        assert!(engine.check_link_holder(23, "example.org", &check).is_err());
        engine.commit(log)?;
        let frame = CoreStreamFrame::from_block(log.1.last().unwrap());
        assert_eq!(frame.events.len(), 1);
        assert_eq!(frame.events[0].header.operation_id, REGISTER_LINK_KEY);
        assert_eq!(frame.events[0].mutations[0].header.entity_id, key_id);
        assert!(
            engine
                .register_link_key(23, as_operation(evidence.clone()))
                .is_err()
        );
        let mut forged = check.clone();
        forged.proof[0] ^= 1;
        assert!(
            engine
                .check_link_holder(23, "example.org", &forged)
                .is_err()
        );
        let ctx = engine.check_link_holder(23, "example.org", &check)?;
        if let Some(plan) = &ctx.recovery {
            assert_eq!(
                plan.user,
                engine.latest::<User>(target)?.unwrap().value.unwrap()
            );
        }
        assert!(!engine.has_pending_writes());
        assert_eq!(ctx.copy_key.id(), key_id);
        let material = new_passkey(if recovery { 4 } else { 3 });
        let proposed = redemption(
            &ctx.copy_key,
            &ctx,
            23,
            (!recovery).then(|| NonEmptyString("guest".into())),
            if recovery { vec![] } else { vec![1; 32] },
            material,
        )?;
        let mut e = event(operation, author, 1, vec![]);
        e.header.nonce = Some(proposed.header.nonce);
        e.mutations = proposed.mutations;
        redeem(&c.tenant, &ctx.copy_key, &fragment, &mut e).unwrap();
        let request = ProposedWrite {
            signing_context_hint: None,
            signature: e.signature,
            mutations: e.mutations,
            ..proposed
        };
        let mut swapped = request.clone();
        swapped.header.operation_id = ENTITY_WRITES;
        assert!(
            engine
                .redeem_signed_link(23, as_operation(swapped))
                .is_err()
        );
        let mut bad = request.clone();
        bad.header.author_time -= 1;
        assert!(engine.redeem_signed_link(23, as_operation(bad)).is_err());
        let mut padded = request.clone();
        let proof = ShareProof {
            challenge: [0; 32],
            response: [0; 32],
            second_response: None,
        };
        let pair = datamodel::block::Mutation {
            header: datamodel::block::MutationHeader {
                kind: datamodel::block::MutationKind::Create,
                entity_type: EntityType::CustodianPair as u32,
                entity_id: 0,
                version: 1,
                source_id: 0,
            },
            body: datamodel::block::MutationBody {
                payload: Some(
                    CustodianPair {
                        id: 0,
                        key_id: 0,
                        holder: datamodel::custody::Holder::LeaderAndStandbys.into(),
                        leader_point: [0; 32],
                        custodian_point: [0; 32],
                        custodian_proof: proof.clone(),
                        leader_proof: proof,
                    }
                    .encoded(),
                ),
            },
        };
        padded.mutations.extend(vec![pair; 4000]);
        assert!(matches!(
            engine.redeem_signed_link(23, as_operation(padded)),
            Err(Error::Denied)
        ));
        if recovery {
            // Cleanup includes both the existing browser and a
            // read bearer accepted earlier in this very block.
            let (_, revision, key) = guest.unwrap();
            engine.issue_session(23, revision, "guest-second".into(), [99; 32], key)?;
        }
        assert_eq!(
            engine.redeem_signed_link(23, as_operation(request.clone()))?,
            2
        );
        assert!(
            engine
                .redeem_signed_link(23, as_operation(request))
                .is_err()
        );
        engine.commit(log)?;
        if !recovery {
            invitation = Some((fragment, ctx));
        }
        if recovery {
            let writes = &log.1.last().unwrap().writes;
            assert_eq!(writes.len(), 3);
            assert_eq!(writes[0].header.operation_id, PASSKEY_LOGIN);
            assert_eq!(writes[1].header.operation_id, REDEEM_RECOVERY);
            assert!(!writes[1].touches_reported());
            assert_eq!(writes[2].header.operation_id, system::END_SESSIONS);
            let closed = &writes[2].mutations;
            assert_eq!(closed.len(), 2);
            assert!(
                closed
                    .iter()
                    .all(|m| m.header.entity_type == series::USER_SESSION)
            );
            assert_ne!(closed[0].header.entity_id, closed[1].header.entity_id);
            assert!(engine.session_identity(guest.unwrap().0, 23).is_err());
            assert!(
                engine
                    .register_link_key(23, as_operation(evidence.clone()))
                    .is_err()
            );
            assert!(engine.check_link_holder(23, "example.org", &check).is_err());
            assert!(
                engine.latest::<UserKey>(2)?.unwrap().value.unwrap().status
                    == UserKeyStatus::Revoked
            );
        }
        let keys = engine.pending_credentials(caller, 23)?;
        assert_eq!(keys.len(), 1);
        let row = engine.latest::<User>(2)?.unwrap();
        let mut u = row.value.unwrap();
        u.unredacted.status = UserStatus::Active;
        let mut approval = c.signed(
            USER_APPROVAL,
            vec![update(u, row.metadata.authorship.version.0 + 1)],
            5,
        );
        let context = scope_context(engine, 0);
        sign(
            &c.tenant,
            &mut approval,
            1,
            &self::pair(5),
            datamodel::authorisation::signing_context(context, Some(admission(&keys))),
        )
        .unwrap();
        assert!(engine.submit(23, caller, submit(approval.clone())).is_err());
        let nonce = webauthn_proof(
            passkey,
            &c.tenant,
            &mut approval,
            &policy.origin,
            datamodel::authorisation::signing_context(context, Some(admission(&keys))),
        );
        assert!(
            engine
                .credential_write(23, caller, policy, [0; 16], submit(approval.clone()))
                .is_err()
        );
        engine.credential_write(23, caller, policy, nonce, submit(approval))?;
        engine.commit(log)?;
        if !recovery {
            let UserKeyMaterial::WebAuthnKey(k) = &keys[0].material else {
                unreachable!()
            };
            let record = engine.passkey_record(k.credential_id.0.clone())?;
            let session =
                engine.issue_session(23, record.revision, "guest".into(), [47; 32], keys[0].id)?;
            guest = Some((session.caller, record.revision, keys[0].id));
            engine.commit(log)?;
        }
    }
    let (original, registered) = invitation.unwrap();
    repeated_invites(engine, log, &original, registered)?;
    let row = engine.latest::<UserInvite>(1)?.unwrap();
    let mut invite = row.value.unwrap();
    invite.unredacted.status = UserInviteStatus::Revoked;
    let version = row.metadata.authorship.version.0 + 1;
    let revoke = |record| c.signed(REVOKE_LINK, vec![update(record, version)], 5);
    let mut changed = invite.clone();
    changed.redacted.label = None;
    assert!(engine.submit(23, caller, submit(revoke(changed))).is_err());
    let mut unsigned = revoke(invite.clone());
    unsigned.signature = None;
    assert!(engine.submit(23, caller, submit(unsigned)).is_err());
    engine.submit(23, caller, submit(revoke(invite)))?;
    engine.commit(log)?;
    Ok(())
}

// Copy keys have independent IDs but share their parent's usage limit.
fn repeated_invites(
    engine: &mut Engine,
    log: &mut SignedLog,
    original: &auth::credentials::Credential,
    registered: datamodel::protocols::RedemptionContext,
) -> Result<()> {
    let second = copy_link(&registered.tenant, &pair(5), &issuer_key(), 23, 1, 0).unwrap();
    let third = copy_link(&registered.tenant, &pair(5), &issuer_key(), 23, 1, 0).unwrap();
    let preview = |engine: &Engine, fragment: &auth::credentials::Credential| {
        engine.check_link_holder(
            23,
            "example.org",
            &signed_link_check(fragment, ACCEPT_INVITE).unwrap(),
        )
    };
    let third_id = engine.register_link_key(23, as_operation(third.create.clone()))?;
    let second_id = engine.register_link_key(23, as_operation(second.create.clone()))?;
    assert_ne!(second_id, third_id);
    engine.commit(log)?;
    let second = second.fragment(second_id);
    let third = third.fragment(third_id);
    let second_ctx = preview(engine, &second)?;
    let third_ctx = preview(engine, &third)?;
    let frame = CoreStreamFrame::from_block(log.1.last().unwrap());
    assert_eq!(frame.events.len(), 2);
    assert!(
        frame
            .events
            .iter()
            .all(|e| e.header.operation_id == REGISTER_LINK_KEY)
    );
    let accept = |fragment: &auth::credentials::Credential,
                  ctx: &datamodel::protocols::RedemptionContext,
                  id: u8,
                  name: &str|
     -> Result<ProposedWrite> {
        let mut write = datamodel::authority::redemption(
            &ctx.copy_key,
            ctx,
            23,
            Some(NonEmptyString(name.into())),
            vec![id; 32],
            new_passkey(id),
        )?;
        let mut e = event(ACCEPT_INVITE, Kind::UserInvite, 1, vec![]);
        e.header.nonce = Some(write.header.nonce);
        e.mutations = write.mutations.clone();
        redeem(&ctx.tenant, &ctx.copy_key, fragment, &mut e).unwrap();
        write.signature = e.signature;
        Ok(write)
    };
    let reuse = accept(original, &registered, 5, "repeat")?;
    assert_eq!(engine.redeem_signed_link(23, as_operation(reuse))?, 3);
    // Replacing the ID in a valid proof cannot transfer it to another copy.
    let mut wrong = accept(&second, &second_ctx, 6, "wrong")?;
    let bytes = &mut wrong.signature.as_mut().unwrap().0;
    let mut proof = datamodel::authority::WriteProof::decode(bytes)?;
    proof.key_id = third_id;
    *bytes = proof.encoded();
    assert!(engine.redeem_signed_link(23, as_operation(wrong)).is_err());
    assert!(
        engine
            .redeem_signed_link(23, as_operation(accept(&second, &second_ctx, 6, "repeat")?))
            .is_err()
    );
    engine.commit(log)?;
    assert_eq!(preview(engine, &second)?.copy_key.id(), second_id);
    assert_eq!(
        engine.redeem_signed_link(23, as_operation(accept(&second, &second_ctx, 6, "first")?))?,
        4
    );
    assert_eq!(
        engine.redeem_signed_link(
            23,
            as_operation(accept(&second, &second_ctx, 7, "parallel")?)
        )?,
        5
    );
    assert_eq!(
        engine.redeem_signed_link(23, as_operation(accept(&third, &third_ctx, 8, "last")?))?,
        6
    );
    assert!(
        engine
            .redeem_signed_link(23, as_operation(accept(original, &registered, 9, "over")?))
            .is_err()
    );
    engine.commit(log)?;
    let events = CoreStreamFrame::from_block(log.1.last().unwrap()).events;
    assert_eq!(
        events
            .iter()
            .map(|e| e.header.operation_id)
            .collect::<Vec<_>>(),
        [ACCEPT_INVITE, system::CONSUME_USER_INVITE].repeat(3)
    );
    assert!(preview(engine, original).is_err());
    assert!(preview(engine, &second).is_err());
    Ok(())
}

/// A proposal of the root, signed on the control head of the engine.
fn root_signed(engine: &Engine, proposal: ProposedWrite) -> WriteEvent {
    let mut write = WriteEvent {
        header: proposal.header.into(),
        signature: None,
        mutations: proposal.mutations,
    };
    let context = scope_context(engine, 0);
    sign_as_root(
        engine.control().expect("a founded cluster"),
        &mut write,
        context,
    );
    write
}

#[test]
fn both_modes_require_signed_human_writes_and_recover_an_active_administrator() -> Result<()> {
    for trust in [WriteTrust::TrustedLeader, WriteTrust::VerifiedWrites] {
        let founding = founding(trust, root_bundle());
        let (_file, mut engine) = found("admin-key-sign-in", &founding)?;
        let control = genesis_state(&founding);
        let tenant = control.cluster_id;
        let mut log = SignedLog(tenant, vec![]);
        engine.bootstrap_access(23, cluster::first_guard(&founding))?;
        engine.provision_settings(23, config())?;
        engine.provision_defaults(23)?;
        engine.commit(&mut log)?;
        let policy = AuthorityPolicy {
            tenant,
            origin: String::new(),
            rp_id: String::new(),
        };
        let proposal = datamodel::authority::admin_proposal(
            1,
            23,
            ProposedWrite::fresh_nonce(),
            "charlie".into(),
            vec![81; 32],
            credential(0, 1, 4).material,
        );
        let admin = root_signed(&engine, proposal);
        let mut missing = admin.clone();
        missing.signature = None;
        assert!(engine.admit_admin(23, submit(missing)).is_err());
        engine.admit_admin(23, submit(admin))?;
        engine.commit(&mut log)?;
        assert!(engine.key_record("other", &pk(4)).is_err());
        assert!(engine.key_record("charlie", &pk(7)).is_err());
        let original = engine.key_record("charlie", &pk(4))?;
        assert_eq!(original.key.id, 1);
        let caller = engine
            .issue_session(24, original.revision, "native".into(), [81; 32], 1)?
            .caller;
        let login = engine.commit(&mut log)?.unwrap();
        assert_eq!(login.writes[0].header.operation_id, KEY_LOGIN);
        assert!(!login.writes[0].touches_core());
        // A reset carries only the repository name. The leader constructs
        // this update, so it remains unavailable with verified writes.
        let reset = engine.reset_nix_store(24, caller, "test");
        match trust {
            WriteTrust::TrustedLeader => {
                assert_eq!(reset?[0].entity_type, series::NIX_STORE_GENERATION)
            }
            WriteTrust::VerifiedWrites => assert!(matches!(reset, Err(Error::Denied))),
        }
        let mut temp = issuer_key();
        temp.id = 0;
        temp.lifetime = 1;
        let mut enable = event(ENABLE_WRITES, Kind::User, 1, vec![create(temp)]);
        sign(&tenant, &mut enable, 1, &pair(4), None)?;
        engine.credential_write(24, caller, &policy, None, submit(enable))?;
        let mut invite = event(
            CREATE_INVITE,
            Kind::User,
            1,
            vec![create(invites::user_link())],
        );
        let reused = copy_link(&tenant, &pair(5), &issuer_key(), 24, 1, 0).unwrap();
        invite.header.author_time = reused.create.header.author_time;
        invite.header.nonce = Some(reused.create.header.nonce);
        assert!(engine.submit(24, caller, submit(invite.clone())).is_err());
        sign(&tenant, &mut invite, 1, &pair(5), None)?;
        engine.submit(24, caller, submit(invite))?;
        assert!(
            engine
                .register_link_key(24, as_operation(reused.create))
                .is_err()
        );
        let stale = copy_link(&tenant, &pair(5), &issuer_key(), 24 - 300_001, 1, 0).unwrap();
        assert!(
            engine
                .register_link_key(24, as_operation(stale.create))
                .is_err()
        );
        let copy = copy_link(&tenant, &pair(5), &issuer_key(), 24, 1, 0).unwrap();
        let id = engine.register_link_key(24, as_operation(copy.create.clone()))?;
        let check = signed_link_check(&copy.fragment(id), ACCEPT_INVITE).unwrap();
        engine.commit(&mut log)?;
        let old_admin = engine.root_admins()?.pop().unwrap();
        let (_, native) = proofs::native_key(0);
        let UserKeyMaterial::P256SigningKey(public) = &native.material else {
            unreachable!()
        };
        let public = public.public_key;
        let mut register = event(REGISTER_USER_KEY, Kind::User, 1, vec![create(native)]);
        let context = scope_context(&engine, 0);
        sign(&tenant, &mut register, 1, &pair(4), context)?;
        engine.credential_write(24, caller, &policy, None, submit(register))?;
        engine.commit(&mut log)?;
        let native = engine.key_record("charlie", &public)?;
        let key = native.key;
        assert_eq!(key.id, 2);
        engine.issue_session(25, native.revision, "other".into(), [82; 32], key.id)?;
        engine.commit(&mut log)?;
        // The temporary signing key expired at 25. Existing copies still
        // work, but it cannot register another one.
        engine.check_link_holder(25, "", &check)?;
        let late = copy_link(&tenant, &pair(5), &issuer_key(), 25, 1, 0).unwrap();
        assert!(
            engine
                .register_link_key(25, as_operation(late.create))
                .is_err()
        );
        assert!(engine.check_link_holder(1000, "", &check).is_err());
        let admins = engine.root_admins()?;
        assert_eq!(admins[0].credentials.len(), 2);
        let heads = predecessor(&tenant, 0, engine.authorisation_head(0).history);
        let recover = |admin: &datamodel::protocols::RootAdmin| -> Result<WriteEvent> {
            let proposal = datamodel::authority::root_recovery(
                1,
                25,
                ProposedWrite::fresh_nonce(),
                admin,
                credential(0, 1, 8).material,
            )?;
            let mut write = WriteEvent {
                header: proposal.header.into(),
                signature: None,
                mutations: proposal.mutations,
            };
            sign_as_root(&control, &mut write, heads);
            Ok(write)
        };
        assert!(
            engine
                .recover_admin(25, submit(recover(&old_admin)?))
                .is_err()
        );
        let mut forged = recover(&admins[0])?;
        forged.signature = Some(root_proof(&control, &forged, heads, &[signer(1, 4)]));
        assert!(engine.recover_admin(25, submit(forged)).is_err());
        engine.recover_admin(25, submit(recover(&admins[0])?))?;
        assert!(
            engine
                .issue_session(25, native.revision, "late".into(), [83; 32], key.id)
                .is_err()
        );
        let block = engine.commit(&mut log)?.unwrap();
        assert_eq!(block.writes.len(), 2);
        assert_eq!(block.writes[0].mutations.len(), 3);
        assert_eq!(block.writes[1].header.operation_id, system::END_SESSIONS);
        assert_eq!(block.writes[1].mutations.len(), 2);
        assert!(engine.session_identity(caller, 25).is_err());
        assert!(engine.key_record("charlie", &public).is_err());
        assert!(engine.key_record("charlie", &pk(4)).is_err());
        assert_eq!(engine.key_record("charlie", &pk(8))?.key.id, 3);
        // Replacing the issuing permanent key cuts off the copy itself.
        assert!(engine.check_link_holder(25, "", &check).is_err());
        let mut verifier = CoreVerifier::authenticated(policy);
        let (_replay, mut replay) = fresh_engine("signed-admin-key-replay");
        for b in &log.1 {
            verifier.apply(&CoreStreamFrame::from_block(b))?;
            replay.replay(b)?;
        }
        assert_eq!(replay.key_record("charlie", &pk(8))?.key.id, 3);
    }
    Ok(())
}

#[test]
fn trust_changes_require_the_previous_root_and_reset_temporary_keys() -> Result<()> {
    use datamodel::control::SignatureRole::Root;
    let (founding, _) = trusted_genesis();
    let id = genesis_state(&founding).cluster_id;
    let (_file, mut engine) = found("trust-change", &founding)?;
    let mut log = SignedLog(id, vec![]);
    engine.bootstrap_access(23, cluster::first_guard(&founding))?;
    let mut settings = config();
    settings.unredacted.settings.auth.public_origin = Some("https://example.org".into());
    engine.provision_settings(23, settings)?;
    engine.provision_defaults(23)?;
    let first = engine.commit(&mut log)?.unwrap();
    assert!(first.seal.signature.is_empty());
    let policy = AuthorityPolicy {
        tenant: id,
        origin: "https://example.org".into(),
        rp_id: "example.org".into(),
    };
    let mut verifier = CoreVerifier::authenticated(policy.clone());
    let (passkey, credential) = test_passkey();
    verifier.apply(&CoreStreamFrame::from_block(&first))?;
    // Import an older trusted account and session without admission proofs.
    // No live request can use this path.
    let mut grant = permissions::admin_grant(2, 1);
    grant.terms.grant = ClusterGrantTermsGrant::ClusterGrantTemplateId(1);
    let mut old = admin();
    old.unredacted.id = 2;
    old.redacted.web_authn_id = vec![77; 32];
    let mut legacy_session = issuer_session();
    legacy_session.unredacted.id = 2;
    legacy_session.unredacted.user_id = 2;
    legacy_session.unredacted.session_id = NonEmptyString("legacy".into());
    legacy_session.redacted.token_hash = Some(NonEmptyBytes(vec![37; 32]));
    // A session issued by the retired direct delegation operation.
    let agent_id = 1;
    let legacy_agent = AgentSession::from(LogicalAgentSession {
        id: agent_id,
        user_id: 1,
        session_id: NonEmptyString("direct".into()),
        status: AgentSessionStatus::Active,
        token: Some(AgentToken {
            prefix: NonEmptyString("direct".into()),
            hash: Some(NonEmptyBytes(vec![6; 32])),
            lifetime: 1000,
        }),
        requesting_address: String::new(),
        approval_code: None,
        invite: None,
        requested_signing_key: None,
        signing_key_id: None,
    });
    let mut legacy_writes = [
        event(
            CREATE_ROOT_ADMIN,
            Kind::Root,
            1,
            vec![
                create(admin()),
                create(invites::profile(1, "admin")),
                create(grant),
                create(credential),
                create(issuer_session()),
            ],
        ),
        event(ENABLE_WRITES, Kind::User, 1, vec![create(issuer_key())]),
        event(
            CREATE_ROOT_ADMIN,
            Kind::Root,
            1,
            vec![
                create(old),
                create(invites::profile(2, "Legacy")),
                create(permissions::admin_grant(3, 2)),
                create(legacy_session),
            ],
        ),
        event(
            CREATE_AGENT_SESSION,
            Kind::User,
            1,
            vec![create(legacy_agent)],
        ),
    ];
    for w in &mut legacy_writes {
        if w.header.requires_nonce() {
            w.header.nonce = Some(ProposedWrite::fresh_nonce());
        }
    }
    let second = engine.restate(1, 24, &legacy_writes)?;
    verifier.apply(&CoreStreamFrame::from_block(&second))?;
    log.1.push(second);
    engine.start_primary(1, 1, 24)?;
    let caller = Caller::UserSession(1);
    let legacy = engine.session_identity(Caller::UserSession(2), 24)?;
    let mut renamed = engine.latest::<UserProfile>(1)?.unwrap().value.unwrap();
    renamed.redacted.name = Some(NonEmptyString("Renamed".into()));
    let mut edit = event(ENTITY_WRITES, Kind::User, 1, vec![update(renamed, 2)]);
    edit.header.author_time = 24;
    edit.header.nonce = Some(ProposedWrite::fresh_nonce());
    assert!(engine.submit(24, caller, submit(edit.clone())).is_err());
    sign(&id, &mut edit, 1, &pair(5), None)?;
    engine.submit(24, caller, submit(edit))?;
    let unsigned_writes = |at| {
        let account = SpaceServiceAccount {
            space_id: SpaceNumber(1),
            id: 0,
            name: Label(format!("builder-{at}")),
        };
        [
            create(account),
            create(permissions::space_management_grant(1)),
        ]
        .map(|change| {
            let mut write = event(ENTITY_WRITES, Kind::User, 1, vec![change]);
            write.header.author_time = at;
            write.header.nonce = Some(ProposedWrite::fresh_nonce());
            submit(write)
        })
    };
    for write in unsigned_writes(24) {
        assert!(engine.submit(24, Caller::UserSession(1), write).is_err());
    }
    verifier.apply(&CoreStreamFrame::from_block(
        &engine.commit(&mut log)?.unwrap(),
    ))?;
    let renamed = engine.account(caller, 24)?;
    assert_eq!(renamed.name.as_deref(), Some("Renamed"));
    assert_eq!(renamed.passkeys.len(), 1);
    let release = release_request(
        id,
        engine.head().unwrap().block_seq.0,
        engine.control().unwrap().control_head,
    );
    engine.check_release(caller, 24, &release)?;
    let mut unsigned = release.clone();
    unsigned.signature = [0; 64];
    assert!(engine.check_release(caller, 24, &unsigned).is_err());
    let mut agent = release.clone();
    agent.context.requester = datamodel::protocols::Requester::AgentSigningKey;
    agent.context.requester_id = agent_id;
    agent.signature = pair(5).sign(&agent.digest()).as_ref().try_into().unwrap();
    assert!(
        engine
            .check_release(Caller::AgentSession(agent_id), 24, &agent)
            .is_err()
    );
    assert!(
        engine
            .check_release(Caller::AgentSession(agent_id), 24, &release)
            .is_err()
    );
    // The trust mode is part of the control state. Only the signers of
    // the root before the decision change it, in either direction.
    let trust = |engine: &Engine, write_trust| {
        cluster::changes(engine, |d| {
            d.set_verification_policy(cluster::policy(write_trust))
        })
    };
    let decide = |engine: &mut Engine, now, control_seq, changes, signers: &[&Signer]| {
        let write = cluster::sign(engine.control().unwrap(), changes, signers, Root);
        engine.apply_control(now, control_seq, write, cluster::no_input())
    };
    let root = signer(1, ROOT_SEED);
    let upgrade = trust(&engine, WriteTrust::VerifiedWrites);
    assert!(matches!(
        decide(&mut engine, 25, 2, upgrade.clone(), &[]),
        Err(Error::Law(&law::CONTROL_WRITE_SIGNED_SUCCESSOR))
    ));
    assert!(matches!(
        decide(&mut engine, 25, 2, upgrade.clone(), &[&signer(2, 2)]),
        Err(Error::Access(
            &law::CONTROL_WRITE_ROOT_SIGNATURE_NEEDS_SIGNER
        ))
    ));
    assert!(matches!(
        decide(&mut engine, 25, 2, upgrade.clone(), &[&signer(1, 4)]),
        Err(Error::Access(&law::CONTROL_WRITE_VALID_SIGNATURES))
    ));
    assert!(matches!(
        decide(&mut engine, 25, 3, upgrade.clone(), &[&root]),
        Err(Error::Stale)
    ));
    assert!(!engine.has_pending_writes());
    decide(&mut engine, 25, 2, upgrade, &[&root])?;
    let upgraded = engine.commit(&mut log)?.unwrap();
    assert_eq!(upgraded.seal.signature.len(), 64);
    // The decision changes no leader, so the leadership epoch stays. Its
    // write revokes the one live temporary key.
    assert_eq!(upgraded.epoch, 1);
    let effects: Vec<_> = upgraded.writes[0].mutations[1..]
        .iter()
        .map(|m| (m.header.entity_type, m.header.entity_id))
        .collect();
    assert_eq!(effects, [(series::USER_SIGNING_KEY, 1)]);
    let mut kept = CoreStreamFrame::from_block(&upgraded);
    kept.events[0].mutations.pop();
    assert!(matches!(
        verifier.apply(&log.resealed(kept)),
        Err(Error::Law(&law::CONTROL_EFFECTS_COMPLETE))
    ));
    // A successor must directly follow the predecessor it authorises.
    // Neither an omitted block nor a report before control is allowed.
    for skipped in [0, 1] {
        let mut gap = CoreStreamFrame::from_block(&upgraded);
        gap.block_seq += skipped;
        gap.write_seq += 1;
        for event in &mut gap.events {
            event.write_seq += 1;
        }
        assert!(matches!(
            verifier.apply(&log.resealed(gap)),
            Err(Error::Chain("control must follow its exact predecessor"))
        ));
    }
    let mut missing = CoreStreamFrame::from_block(&upgraded);
    missing.signature.clear();
    assert!(verifier.apply(&missing).is_err());
    verifier.apply(&CoreStreamFrame::from_block(&upgraded))?;
    // The read session survives. The upgrade revokes the temporary
    // signing key, so the unexpired release no longer verifies.
    assert_eq!(
        engine
            .session_identity(Caller::UserSession(1), 26)?
            .write_trust,
        WriteTrust::VerifiedWrites
    );
    assert!(matches!(
        engine.check_release(Caller::UserSession(1), 26, &release),
        Err(Error::Denied)
    ));
    assert!(
        engine
            .check_release(Caller::AgentSession(agent_id), 26, &agent)
            .is_err()
    );
    for write in unsigned_writes(26) {
        assert!(matches!(
            engine.submit(26, Caller::UserSession(1), write),
            Err(Error::Denied)
        ));
    }
    assert_eq!(
        engine
            .latest::<UserSigningKey>(1)?
            .unwrap()
            .value
            .unwrap()
            .status,
        UserSigningKeyStatus::Revoked
    );
    assert!(engine.latest::<UserKey>(1)?.unwrap().value.unwrap().status == UserKeyStatus::Active);
    assert!(
        engine
            .write(26, |w| fixture(w, vec![create(space(2, "denied"))]))
            .is_err()
    );
    let mut key = issuer_key();
    key.id = 0;
    key.public_key = pk(6);
    let mut enable = event(ENABLE_WRITES, Kind::User, 1, vec![create(key)]);
    enable.header.author_time = 26;
    let nonce = webauthn(&passkey, &id, &mut enable, &policy.origin);
    engine.credential_write(26, Caller::UserSession(1), &policy, nonce, submit(enable))?;
    verifier.apply(&CoreStreamFrame::from_block(
        &engine.commit(&mut log)?.unwrap(),
    ))?;
    // An imported legacy account may have no signing credential.
    // Its read bearer does not give it signing authority in verified mode.
    assert!(engine.account(legacy.caller, 26)?.passkeys.is_empty());
    assert!(
        engine
            .signing_context(legacy.principal_id, 26, "example.org", [0; 16])?
            .is_none()
    );
    let mut unsigned = op(vec![create(space(0, "unsigned"))]).at(26);
    unsigned.header.author = legacy.principal_id;
    assert!(matches!(
        engine.submit(26, legacy.caller, unsigned),
        Err(Error::Denied)
    ));
    recover_legacy_user(
        &mut engine,
        &mut log,
        &mut verifier,
        id,
        legacy.principal_id,
    )?;
    assert!(engine.session_identity(legacy.caller, 26).is_err());
    let downgrade = trust(&engine, WriteTrust::TrustedLeader);
    assert!(decide(&mut engine, 27, 3, downgrade.clone(), &[]).is_err());
    decide(&mut engine, 27, 3, downgrade, &[&root])?;
    let downgraded = engine.commit(&mut log)?.unwrap();
    assert!(downgraded.seal.signature.is_empty());
    assert_eq!(downgraded.writes[0].mutations.len(), 1);
    verifier.apply(&CoreStreamFrame::from_block(&downgraded))?;
    assert!(
        engine
            .write(28, |w| fixture(w, vec![create(space(2, "unsigned"))]))
            .is_err()
    );
    Ok(())
}

fn recover_legacy_user(
    engine: &mut Engine,
    log: &mut SignedLog,
    verifier: &mut CoreVerifier,
    tenant: [u8; 32],
    target: u64,
) -> Result<()> {
    let issuer = engine.latest::<UserSigningKey>(2)?.unwrap().value.unwrap();
    let recovery = UserRecovery {
        id: 0,
        user_id: target,
        expires_at: 999,
        status: UserRecoveryStatus::Active,
    };
    let mut create_link = event(CREATE_RECOVERY, Kind::User, 1, vec![create(recovery)]);
    create_link.header.author_time = 26;
    sign(&tenant, &mut create_link, issuer.id, &pair(6), None)?;
    engine.submit(26, Caller::UserSession(1), submit(create_link))?;
    verifier.apply(&CoreStreamFrame::from_block(&engine.commit(log)?.unwrap()))?;
    let prepared = copy_link(&tenant, &pair(6), &issuer, 26, 1, target).unwrap();
    let key_id = engine.register_link_key(26, as_operation(prepared.create.clone()))?;
    verifier.apply(&CoreStreamFrame::from_block(&engine.commit(log)?.unwrap()))?;
    let fragment = prepared.fragment(key_id);
    let check = signed_link_check(&fragment, REDEEM_RECOVERY).unwrap();
    let ctx = engine.check_link_holder(26, "example.org", &check)?;
    assert!(ctx.recovery.as_ref().unwrap().credentials.is_empty());
    let mut proposal =
        datamodel::authority::redemption(&ctx.copy_key, &ctx, 26, None, vec![], new_passkey(77))?;
    let mut write = event(REDEEM_RECOVERY, Kind::UserRecovery, 1, vec![]);
    write.header.author_time = 26;
    write.header.nonce = Some(proposal.header.nonce);
    write.mutations = proposal.mutations.clone();
    redeem(&tenant, &ctx.copy_key, &fragment, &mut write).unwrap();
    proposal.signature = write.signature;
    assert_eq!(
        engine.redeem_signed_link(26, as_operation(proposal))?,
        target
    );
    let block = engine.commit(log)?.unwrap();
    let events = &block.writes;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].header.operation_id, REDEEM_RECOVERY);
    assert_eq!(events[1].header.operation_id, system::END_SESSIONS);
    assert_eq!(events[1].mutations.len(), 1);
    assert_eq!(
        events[1].mutations[0].header.entity_type,
        series::USER_SESSION
    );
    let (_replay_file, mut replay) = fresh_engine("legacy-recovery-replay");
    for b in &log.1[..log.1.len() - 1] {
        replay.replay(b)?;
    }
    let mut omit = block.clone();
    omit.writes.pop();
    assert!(matches!(replay.verify_next(&omit), Err(Error::Denied)));
    replay.replay(&block)?;
    assert_eq!(
        engine
            .latest::<User>(target)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .status,
        UserStatus::RecoveringLocked
    );
    verifier.apply(&CoreStreamFrame::from_block(&block))?;

    // The administrative root can also recover an administrator while
    // their link redemption is still awaiting approval.
    let admin = engine
        .root_admins()?
        .into_iter()
        .find(|u| u.user_id == target)
        .unwrap();
    assert_eq!(admin.status, UserStatus::RecoveringLocked);
    let proposal = datamodel::authority::root_recovery(
        engine.control().unwrap().control_seq.into(),
        26,
        ProposedWrite::fresh_nonce(),
        &admin,
        credential(0, target, 81).material,
    )?;
    let signed = root_signed(engine, proposal);
    engine.recover_admin(26, submit(signed))?;
    let block = engine.commit(log)?.unwrap();
    verifier.apply(&CoreStreamFrame::from_block(&block))?;
    replay.replay(&block)?;
    assert_eq!(
        replay.key_record(&admin.name, &pk(81))?.revision.user,
        target
    );
    Ok(())
}

#[test]
fn grant_approvals_follow_the_history_even_when_two_branches_converge() -> Result<()> {
    let genesis = founding(WriteTrust::VerifiedWrites, root_bundle());
    let branch = |name: &str| -> Result<Chain> {
        let mut c = start_from(&genesis, None)?;
        c.push(&[c.signed(ENTITY_WRITES, vec![create(space(1, "prod"))], 5)])?;
        c.push(&[c.signed(ENTITY_WRITES, vec![create(recovery(1, 1))], 4)])?;
        let mut grant = recovery(2, 1);
        grant.name = Some(Identifier(name.into()));
        c.push(&[c.signed(ENTITY_WRITES, vec![create(grant.clone())], 4)])?;
        grant.name = Some(Identifier("common".into()));
        c.push(&[c.signed(ENTITY_WRITES, vec![update(grant, 2)], 4)])?;
        Ok(c)
    };
    let mut a = branch("first")?;
    let mut b = branch("second")?;
    let left = a.verifier.authorisation_head(1);
    let right = b.verifier.authorisation_head(1);
    assert_eq!(left.seq, right.seq);
    assert_eq!(left.state, right.state);
    assert_ne!(left.history, right.history);

    let mut first = recovery(1, 1);
    first.name = Some(Identifier("changed".into()));
    let approval = a.signed(ENTITY_WRITES, vec![update(first.clone(), 2)], 4);
    let other = a.signed(ENTITY_WRITES, vec![update(recovery(2, 1), 3)], 4);
    assert!(matches!(b.push(&[approval.clone()]), Err(Error::Denied)));
    assert_eq!(b.verifier.authorisation_head(1), right);
    b.push(&[b.signed(ENTITY_WRITES, vec![update(first, 2)], 4)])?;
    a.push(&[approval])?;
    assert!(matches!(a.push(&[other]), Err(Error::Denied)));
    a.push(&[a.signed(ENTITY_WRITES, vec![update(recovery(2, 1), 3)], 4)])
}

#[test]
fn an_intervening_grant_invalidates_only_proposals_changing_its_set() -> Result<()> {
    let mut c = start()?;
    c.push(&[c.signed(
        ENTITY_WRITES,
        vec![create(space(1, "one")), create(space(2, "two"))],
        5,
    )])?;
    for i in 1..=2 {
        c.push(&[c.signed(ENTITY_WRITES, vec![create(recovery(i, i))], 4)])?;
    }
    let account = |id, space, name: &str| SpaceServiceAccount {
        id,
        space_id: SpaceNumber(space),
        name: Label(name.into()),
    };
    c.push(&[c.signed(
        ENTITY_WRITES,
        vec![create(account(1, 1, "one")), create(account(2, 2, "two"))],
        4,
    )])?;
    let only_a = c.signed(ENTITY_WRITES, vec![update(account(1, 1, "changed"), 2)], 5);
    let mut grant = permissions::space_management_grant(1);
    grant.id = 2;
    let mut changes = vec![
        create(grant),
        update(account(1, 1, "changed"), 2),
        update(account(2, 2, "changed"), 2),
    ];
    let both = c.signed(ENTITY_WRITES, changes.clone(), 4);
    let mut additional = recovery(3, 2);
    additional.name = Some(Identifier("other".into()));
    let intervening = c.signed(ENTITY_WRITES, vec![create(additional)], 4);
    let before = [0, 1, 2].map(|s| c.verifier.authorisation_head(s));
    assert!(c.push(&[intervening.clone(), both.clone()]).is_err());
    assert_eq!([0, 1, 2].map(|s| c.verifier.authorisation_head(s)), before);
    c.push(&[intervening])?;
    assert_eq!(c.verifier.authorisation_head(2).seq, before[2].seq + 1);
    assert!(c.push(&[both]).is_err());
    assert_eq!(c.verifier.authorisation_head(0), before[0]);
    assert_eq!(c.verifier.authorisation_head(1), before[1]);
    c.push(&[only_a])?;
    assert_eq!(c.verifier.authorisation_head(0), before[0]);
    assert_eq!(c.verifier.authorisation_head(1).seq, before[1].seq + 1);
    changes[1] = update(account(1, 1, "final"), 3);
    c.push(&[c.signed(ENTITY_WRITES, changes, 4)])?;
    assert_eq!(c.verifier.authorisation_head(0).seq, before[0].seq + 1);
    assert_eq!(c.verifier.authorisation_head(1).seq, before[1].seq + 2);
    assert_eq!(c.verifier.authorisation_head(2).seq, before[2].seq + 2);
    Ok(())
}
