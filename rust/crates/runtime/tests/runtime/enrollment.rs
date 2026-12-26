use super::*;
use datamodel::{Record, authority::CopyKey, protocols::ProposedWrite};
use datamodel::{operation_id::client, wire::CoreStateLeafValue};
use engine::cluster::Slot;
use openssl::{pkey::PKey, x509::X509};
use ring::signature::{Ed25519KeyPair, KeyPair};
use runtime::{
    Application,
    enrollment::{self, CertificateRequest, Enrollment, PROTOCOL_VERSION, Status},
    pki::Secondary,
    vault::{NodeKeys, Seed},
};

fn hello() -> datamodel::protocols::NodeHello {
    datamodel::protocols::NodeHello {
        software_version: "test".into(),
        cluster_protocol_version: PROTOCOL_VERSION,
        redacted_through: None,
        full_through: None,
        entities: false,
        checkpoint: None,
    }
}

fn node(seed: &Seed, invite: u64) -> Node {
    node_of(&A, seed, invite)
}

fn node_of(cluster: &TenantId, seed: &Seed, invite: u64) -> Node {
    let key = Secondary::of(seed).unwrap();
    Node::from(LogicalNode {
        signing_key: seed.signing_key(),
        enrollment_signature: Some(seed.sign_enrollment(cluster, invite, &key.fingerprint)),
        id: 0,
        status: NodeLifecycleStatus::EnrollmentRequested,
        operator: NodeOperator {
            name: Label(seed.signing_key().fingerprint()),
            enrolled_time: None,
        },
        reported: NodeReported {
            key_material: None,
            tls_key_fingerprint: key.fingerprint,
            underlay_address: NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
                octets: [10, 0, 0, 2],
            }),
            wg_public_key: seed.wireguard_public_key(),
            host_addresses: vec![],
            architecture: Some(CpuArchitecture::Arm64),
            capacity: Some(NodeCapacity {
                cpu_count: PositiveU32(1),
                memory_bytes: PositiveU64(1024),
                disk_bytes: PositiveU64(1024),
                devices: vec![],
            }),
            release: Some(RunningRelease {
                version: SoftwareVersion("1".into()),
                sha256: [1; 32],
                external_time: None,
            }),
        },
        invite: Some(invite),
        release: None,
        profile: None,
        capabilities: NodeCapabilities::of(true),
        principal_id: None,
    })
}

pub(super) fn primary() -> Node {
    let mut n = node(&LEADER, 1);
    n.unredacted.id = 1;
    n.unredacted.invite = None;
    n.unredacted.enrollment_signature = None;
    n.unredacted.operator.name = Label("primary".into());
    n.unredacted.status = NodeLifecycleStatus::MemberActive;
    n.unredacted.operator.enrolled_time = Some(0);
    n
}

/// Found a fixture tenant on an engine with no access records. The vault of
/// the host holds `LEADER`.
fn found_host(e: &mut Engine, id: TenantId, host: &TestHost, now: i64) -> Result<()> {
    let vault = host.vault.current().unwrap();
    let founding = founding_of(tag(&id), &LEADER, false);
    let leader = primary();
    let tls = leader.unredacted.reported.tls_key_fingerprint;
    found(e, &founding, leader, &vault, vec![], now)?;
    let mut config = cluster::settings(":9443", false);
    config.unredacted.custody_suite = vault.suite;
    e.provision_settings(now, config)?;
    let genesis = founded(&founding);
    enrollment::bootstrap(e, id, host, &genesis, &tls, fixture_ca(tag(&id)))
}

fn invite() -> NodeInvite {
    NodeInvite::from(LogicalNodeInvite {
        id: 0,
        label: Some(Label("workers".into())),
        uses: 0,
        max_uses: Some(PositiveU32(2)),
        status: NodeInviteStatus::Active,
        expires_at: None,
    })
}

pub(super) fn pair(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}

fn public(seed: u8) -> [u8; 32] {
    pair(seed).public_key().as_ref().try_into().unwrap()
}

pub(super) fn issuer_reader(app: &mut Application) -> Result<ConnectionId> {
    let reader = app.connect(*A)?;
    app_request(app, reader, 1, app_resume_session(*A, 3))?;
    Ok(reader)
}

pub(super) fn issuer_release(
    recipient: &custody::Recipient,
    reference: SecretRef,
) -> datamodel::protocols::ReleaseRequest {
    let mut request = recipient.request(reveal_context(reference, issuer().id));
    request.signature = pair(7).sign(&request.digest()).as_ref().try_into().unwrap();
    request
}

pub(super) fn issuer() -> UserSigningKey {
    UserSigningKey {
        id: 1,
        user_id: 11,
        user_key_id: 1,
        status: UserSigningKeyStatus::Active,
        public_key: public(7),
        lifetime: datamodel::authority::MAX_USER_KEY_LIFETIME,
    }
}

/// The access bootstrap of the engine takes no user key, so the keyed
/// issuer comes by the steps of a first administrator. Releases and signed
/// link copies use it.
fn admit_issuer(engine: &mut Engine, position: &control::Verified, now: i64) -> Result<()> {
    let key = issuer();
    let cluster = position.cluster_id;
    let mut admin = datamodel::authority::admin_proposal(
        position.control_seq.into(),
        now,
        ProposedWrite::fresh_nonce(),
        "issuer".into(),
        vec![11; 16],
        UserKeyMaterial::ExternalSigningKey(ExternalSigningKey {
            public_key: public(6),
        }),
    );
    let root = auth::vault::RootSigner::new(1, ROOT.signing.clone());
    let head = &position.control_head;
    auth::authority::sign_root_proposal(&cluster, position.control_seq, head, &mut admin, &root)
        .unwrap();
    engine.admit_admin(now, admin.try_into().unwrap())?;
    let revision = engine::account::Revision {
        user: key.user_id,
        version: 1,
    };
    let session = engine.issue_session(now, revision, "issuer".into(), [9; 32], key.user_key_id)?;
    assert_eq!(session.caller, Caller::UserSession(90));
    let mut enable = Operation {
        header: EventHeader {
            author: key.user_id,
            author_time: now,
            ..user_header(datamodel::operation_id::client::ENABLE_WRITES)
        },
        changes: vec![
            Mutation::Create(
                UserSigningKey {
                    id: 0,
                    ..key.clone()
                }
                .into(),
            )
            .into(),
        ],
        signature: None,
    };
    let mut event = enable.proposal();
    auth::authority::sign(&cluster, &mut event, key.user_key_id, &pair(6), None).unwrap();
    enable.signature = event.signature;
    let policy = engine::verifier::AuthorityPolicy {
        tenant: cluster,
        origin: String::new(),
        rp_id: String::new(),
    };
    let written = engine.credential_write(now, session.caller, &policy, None, enable)?;
    assert_eq!(written[0].entity_id, key.id);
    Ok(())
}

fn registration(tenant: TenantId, id: u64, at: i64) -> ProposedWrite {
    let create = CopyKey::node_proposal(&issuer(), at, id, public(10 + id as u8));
    sign_registration(tenant, create)
}

pub(super) fn sign_registration(tenant: TenantId, mut create: ProposedWrite) -> ProposedWrite {
    let mut proof = auth::authority::unsigned(1);
    let digest = proof
        .challenge(&tenant, &create.signing_event(None).unwrap(), None)
        .unwrap();
    proof.signature = pair(7).sign(&digest).as_ref().to_vec();
    create.signature = Some(NonEmptyBytes(proof.encoded()));
    create
}

fn sign_request(tenant: TenantId, write: &mut Operation) {
    let id = write.header.author;
    let mut event = write.proposal();
    auth::authority::sign(&tenant, &mut event, id, &pair(10 + id as u8), None).unwrap();
    write.signature = event.signature;
}

fn submit(seed: &Seed, invite: u64) -> Enrollment {
    submit_at(seed, invite, 0)
}

fn submit_at(seed: &Seed, invite: u64, author_time: i64) -> Enrollment {
    let mut write = Operation {
        header: EventHeader {
            author_kind: AuthorKind::NodeInvite,
            author: invite,
            session: None,
            operation_id: client::ENROLLMENT_REQUEST,
            author_time,
            nonce: Some(ProposedWrite::fresh_nonce()),
        },
        changes: vec![Mutation::Create(node(seed, invite).into()).into()],
        signature: None,
    };
    sign_request(*A, &mut write);
    Enrollment {
        write,
        cluster_protocol_version: PROTOCOL_VERSION,
        certificate_request: Secondary::of(seed).unwrap().request,
    }
}

fn poll(app: &Application, c: ConnectionId, machine: &Secondary) -> Result<Status> {
    poll_from(app, c, machine, None)
}

fn poll_from(
    app: &Application,
    c: ConnectionId,
    machine: &Secondary,
    checkpoint: Option<datamodel::wire::CheckpointPin>,
) -> Result<Status> {
    let request = CertificateRequest {
        certificate_request: machine.request.clone(),
        cluster_protocol_version: PROTOCOL_VERSION,
        software_version: "1".into(),
        checkpoint,
    };
    let Reply::EnrollmentStatus(status) =
        app_request(app, c, 33, Exchange::EnrollmentStatus(request))?
    else {
        panic!()
    };
    Ok(status)
}

fn enroll(app: &Application, c: ConnectionId, data: Enrollment) -> Result<Node> {
    let Reply::Written {
        frame: Some(frame), ..
    } = app_request(app, c, 34, Exchange::EnrollmentRequest(Box::new(data)))?
    else {
        panic!()
    };
    let [change] = frame.core.as_ref().unwrap().changes.as_slice() else {
        panic!()
    };
    let CoreStateLeafValue::NodeWrapper(row) = &change.leaf.as_ref().unwrap().value else {
        panic!()
    };
    assert_eq!(row.metadata.authorship.author_kind, AuthorKind::NodeInvite);
    assert_eq!(change.path, [1, 2, row.value.unredacted.id]);
    Ok(row.value.clone())
}

fn write(app: &mut Application, c: ConnectionId, mutation: Mutation, operation: u32) -> Result<()> {
    let write = Operation {
        header: user_header(operation),
        changes: vec![mutation.into()],
        signature: None,
    };
    let Reply::Written {
        frame: Some(frame), ..
    } = app_request(app, c, 41, Exchange::Write(write))?
    else {
        panic!()
    };
    if let Some(CoreStateLeafValue::NodeInviteWrapper(row)) = frame
        .core
        .as_ref()
        .and_then(|v| v.changes.first())
        .and_then(|c| c.leaf.as_ref())
        .map(|l| &l.value)
        && row.metadata.authorship.version.0 == 1
    {
        let id = row.value.unredacted.id;
        let signer = issuer_reader(app)?;
        let create = registration(*A, id, 0);
        assert!(matches!(
            app_request(
                app,
                c,
                42,
                Exchange::RegisterLinkKey(create.clone().try_into().unwrap())
            ),
            Err(Error::Denied)
        ));
        assert!(
            matches!(app_request(app, signer, 42, Exchange::RegisterLinkKey(create.try_into().unwrap()))?, Reply::LinkKey(copy) if copy == id)
        );
    }
    Ok(())
}

fn update(app: &mut Application, c: ConnectionId, node: &Node, version: u32) -> Result<()> {
    write(
        app,
        c,
        Mutation::Update {
            entity: node.clone().into(),
            version,
        },
        submission::ENTITY_WRITES,
    )
}

fn admin(app: &mut Application, tenant: TenantId) -> Result<ConnectionId> {
    let c = app.connect(tenant)?;
    app_request(app, c, 1, app_resume_session(tenant, 1))?;
    Ok(c)
}

/// The keys of a node after a restart: its seed and its local store.
fn restarted(seed: Arc<Seed>, suite: CustodySuite, store: &std::path::Path) -> NodeKeys {
    let node_keys = NodeKeys::new(seed, suite);
    node_keys.attach_store(store).unwrap();
    node_keys
}

fn host_with(node_keys: NodeKeys) -> TestHost {
    let host = TestHost::default();
    host.vault.unlock(node_keys);
    host
}

fn start(
    dir: &Directory,
    host: TestHost,
    initial: bool,
) -> Result<(Runtime, thread::JoinHandle<()>)> {
    start_with(dir, host, initial, runtime::Services::default())
}

#[path = "members.rs"]
mod members;

#[path = "member_limits.rs"]
mod member_limits;

#[path = "cluster.rs"]
pub(super) mod cluster;

#[path = "decisions.rs"]
mod decision_tests;

#[path = "keys.rs"]
mod key_tests;

fn start_with(
    dir: &Directory,
    host: TestHost,
    initial: bool,
    services: runtime::Services,
) -> Result<(Runtime, thread::JoinHandle<()>)> {
    start_for(dir, host, initial, services, &[*A, *B])
}

type CustodyFixture = (Directory, Runtime, thread::JoinHandle<()>, Arc<Seed>);

pub(super) fn with_custody(name: &str) -> Result<CustodyFixture> {
    with_custody_suite(name, CustodySuite::Tdh2a)
}

pub(super) fn with_custody_suite(name: &str, suite: CustodySuite) -> Result<CustodyFixture> {
    let dir = directory(name)?;
    let mut host = host_with(NodeKeys::new(LEADER.clone(), suite));
    let mut settings = cluster::settings(":9443", false);
    settings.unredacted.custody_suite = suite;
    host.settings = Some(settings);
    let (rt, worker) = start_for(&dir, host, true, Default::default(), &[*A])?;
    Ok((dir, rt, worker, LEADER.clone()))
}

/// The signed request of a principal for the share of its entitlement, on
/// a control head of tenant `A`.
fn join_request(
    seed: &Seed,
    control_head: [u8; 32],
    principal: u32,
    entitlement: u32,
    key: u64,
    suite: CustodySuite,
) -> (custody::Receiver, datamodel::protocols::AcquireRequest) {
    let receiver = custody::Receiver::new().unwrap();
    let mut join = receiver
        .join(control_head, principal, entitlement, key, suite)
        .unwrap();
    let signature = seed.signer().sign(&join.request.digest(&A));
    join.request.signature = signature.as_ref().try_into().unwrap();
    (receiver, join)
}

/// The leader of a host that is not managed is a custodian: block 2 of its
/// tenants is the decision of the root that entitles it, so a test starts
/// at control_seq 2 and block 3. On a managed host it starts at 1 and 2.
fn start_for(
    dir: &Directory,
    host: TestHost,
    initial: bool,
    services: runtime::Services,
    ids: &[TenantId],
) -> Result<(Runtime, thread::JoinHandle<()>)> {
    let (runtime, worker, _) = start_on(dir, host, initial, services, ids)?;
    Ok((runtime, worker))
}

fn start_on(
    dir: &Directory,
    host: TestHost,
    initial: bool,
    services: runtime::Services,
    ids: &[TenantId],
) -> Result<(Runtime, thread::JoinHandle<()>, blocklog::Reader)> {
    let (log, worker) = Log::open(&dir.0, 1 << 20)?.start(1 << 16)?;
    let reader = log.reader.clone();
    let mut tenants = vec![];
    let page = PageSize::new(16384).unwrap();
    let guard = initial.then(|| {
        let node_keys = host.vault.current().unwrap();
        assert_eq!(
            node_keys.seed().principal_key(),
            LEADER.principal_key(),
            "LEADER leads every fixture tenant: unlock the vault with NodeKeys::new(LEADER.clone(), suite)"
        );
        node_keys
            .generate_guard(engine::custody::FIRST_GUARD_VERSION)
            .unwrap()
    });
    for &id in ids {
        let path = dir.0.join(state_file(&id));
        if initial {
            let founding = founding_of(tag(&id), &LEADER, false);
            let genesis = founded(&founding);
            let mut committer = Committer::new(log.clone());
            committer.attach(id, Engine::create(&path, page)?, |_, _| unreachable!())?;
            committer.run(
                id,
                |engine| {
                    // TLS fixtures use wall time. The bootstrap sessions
                    // start at acceptance on that same clock.
                    let now = host.time.load(Ordering::Relaxed);
                    let mut access = initial_access();
                    for entity in &mut access {
                        if let engine::Entity::UserSession(session) = entity {
                            session.unredacted.lifetime =
                                datamodel::authority::MAX_USER_SESSION_LIFETIME;
                        }
                    }
                    let engine::Entity::AuthzGrant(grant) = access.last_mut().unwrap() else {
                        panic!()
                    };
                    grant.grant = AuthzGrantGrant::AuthzRules(AuthzRules {
                        rules: access_rules(true),
                    });
                    access.extend(guard_records(
                        &host.vault.current().unwrap(),
                        &id,
                        control::guard_recipient(&genesis.state),
                        guard.unwrap(),
                    ));
                    let leader = primary();
                    let tls = leader.unredacted.reported.tls_key_fingerprint;
                    found_with(engine, &founding, leader, access, now)?;
                    // The mint reads the custody suite of the cluster.
                    let mut config = host
                        .settings
                        .clone()
                        .unwrap_or_else(|| cluster::settings(":9443", false));
                    config.unredacted.custody_suite = host.vault.current().unwrap().suite;
                    engine.provision_settings(now, config)?;
                    let ca = fixture_ca(tag(&id));
                    enrollment::bootstrap(engine, id, &host, &genesis, &tls, ca)?;
                    admit_issuer(engine, &genesis, now)
                },
                |p| host.sign(id, p),
            )?;
            committer.wait()?.unwrap();
            if !host.managed(id) {
                let leader = control::leader(&genesis.state).id;
                committer.run(
                    id,
                    |engine| {
                        let now = host.time.load(Ordering::Relaxed);
                        decide_on(engine, now, |d| {
                            d.create_entitlement(leader, all_scopes());
                        })
                    },
                    |p| host.sign(id, p),
                )?;
                committer.wait()?.unwrap();
            }
            let e = committer.detach(&id);
            let material = enrollment::load(&e, id, &host)?;
            assert!(material.valid(host.time.load(Ordering::Relaxed)));
            let open = |slot| {
                let (secret_id, sealed) = e.cluster_secret(slot)?;
                runtime::leader::open(&e, id, &host, secret_id, &sealed)
            };
            let cert = X509::from_pem(&open(Slot::WorkloadCaCert)?).unwrap();
            let key = PKey::private_key_from_pem(&open(Slot::WorkloadCaKey)?).unwrap();
            assert!(cert.public_key().unwrap().public_eq(&key));
            assert!(cert.verify(&key).unwrap());
            let cluster_ca = X509::from_pem(&material.ca.certificate).unwrap();
            assert!(!cluster_ca.public_key().unwrap().public_eq(&key));
            for secret_id in 1..=6 {
                let s = e.latest::<Secret>(secret_id)?.unwrap().value.unwrap();
                assert!(s.redacted.sealed.is_some());
            }
            assert!(!e.has_pending_writes());
            e.close()?;
        }
        // A missing checkpoint recovers entirely from the authenticated log.
        let mut engine = if path.exists() {
            Engine::open(path, page)?
        } else {
            Engine::create(path, page)?
        };
        engine.fixture_unsigned = true;
        tenants.push(TenantConfig {
            id,
            engine,
            primary: Primary { node: 1, epoch: 1 },
        });
    }
    let mut host = Some(host);
    let runtime = Runtime::start_with_services(
        log,
        2.try_into().unwrap(),
        vec![tenants],
        8.try_into().unwrap(),
        Arc::new(services),
        || host.take().unwrap(),
    )?;
    Ok((runtime, worker, reader))
}

fn block_reference(
    log: &blocklog::Reader,
    tenant: TenantId,
    block_seq: u64,
) -> datamodel::control::BlockReference {
    let record = log.get(tenant, block_seq).unwrap();
    let block = datamodel::block::Block::decode(record.payload()).unwrap();
    engine::control::reference(block.block_seq.0, &block.seal)
}

pub(super) fn inventory(
    app: &mut Application,
    tenant: TenantId,
) -> Result<Box<datamodel::protocols::RecoveryInventory>> {
    let c = app.connect(tenant)?;
    let inventory = inventory_on(app, c)?;
    app.disconnect(c)?;
    Ok(inventory)
}

pub(super) fn inventory_on(
    app: &Application,
    c: ConnectionId,
) -> Result<Box<datamodel::protocols::RecoveryInventory>> {
    let id = ExchangeId(90);
    let Reply::KeyChallenge(challenge) = app_request(app, c, id.0, Exchange::RootRecovery)? else {
        panic!("expected the challenge of the root inventory")
    };
    let digest = datamodel::authority::root_recovery_digest(&challenge);
    let signer = auth::vault::RootSigner::new(1, ROOT.signing.clone());
    let proof = Continuation::RecoveryProof(signer.answer(&digest, None));
    app.send(c, id, proof)?;
    let answer = typed_reply(&mut VecDeque::from([next_output(app)]), c, id)?;
    let Reply::RecoveryInventory(inventory) = answer else {
        panic!("expected the root inventory")
    };
    Ok(inventory)
}

fn position(app: &mut Application, tenant: TenantId) -> Result<control::Verified> {
    let inventory = inventory(app, tenant)?;
    Ok(::client::root::verify(&tenant, None, &inventory.control).unwrap())
}

fn decide(
    app: &mut Application,
    tenant: TenantId,
    build: impl FnOnce(&mut ::client::root::Proposal<'_>),
) -> Result<control::Verified> {
    let position = position(app, tenant)?;
    let mut proposal = ::client::root::Proposal::new(&position);
    build(&mut proposal);
    let mut submission = proposal.finish().unwrap();
    ::client::root::sign_decision(&position, &mut submission, &ROOT.signing).unwrap();
    let accepted = auth::vault::check_submission(&position, &submission)?.accepted;
    relay(app, tenant, submission)?;
    Ok(accepted.expect("the root of the fixtures has one signer"))
}

fn relay(
    app: &mut Application,
    tenant: TenantId,
    submission: datamodel::protocols::ControlSubmission,
) -> Result<()> {
    let c = app.connect(tenant)?;
    let sent = app_request(app, c, 1, Exchange::SubmitControl(Box::new(submission)));
    app.disconnect(c)?;
    sent.map(drop)
}

fn entitle(
    app: &mut Application,
    tenant: TenantId,
    key: datamodel::control::SigningKey,
    selectors: Vec<CustodyEntitlementSelectors>,
) -> Result<u32> {
    let mut principal = 0;
    decide(app, tenant, |proposal| {
        principal = proposal.create_principal(key);
        proposal.set_entitlement(principal, selectors);
    })?;
    Ok(principal)
}

fn all_scopes() -> Vec<CustodyEntitlementSelectors> {
    let ingress = ExactScope {
        scope: KeyScope::Ingress.into(),
    };
    vec![
        CustodyEntitlementSelectors::AllSpaces(AllSpaces {}),
        CustodyEntitlementSelectors::ExactScope(ingress),
    ]
}

fn operator(
    rt: &mut Runtime,
    tenant: TenantId,
    keys: auth::vault::RootKeys,
) -> (::client::root::Operator, tokio::task::JoinHandle<()>) {
    let gateway = rt.gateway();
    rt.io_handle().clone().block_on(async {
        let public = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/tunnel", public.local_addr().unwrap());
        let site = Arc::new(edge::web::Site {
            public_origin: None,
            web: None,
            releases: None,
            published: "",
        });
        let web = tokio::spawn(async move {
            let _ = edge::web::serve(public, None, gateway, tenant, site).await;
        });
        let (client, driver) = ::client::websocket::connect(&url).await.unwrap();
        tokio::spawn(driver);
        let operator = ::client::root::Operator {
            client,
            cluster: tenant,
            checkpoint: None,
            keys,
        };
        (operator, web)
    })
}

/// A root operator makes more signed calls than the default limits let
/// one address try.
fn operator_services() -> runtime::Services {
    let limits = runtime::limits::Limits {
        credential_attempts_per_address: runtime::limits::Rate {
            burst: 100.0,
            per_second: 1.0,
        },
        ..Default::default()
    };
    runtime::Services {
        limits,
        ..Default::default()
    }
}

fn accepted(
    app: &mut Application,
    alice: ConnectionId,
    seed: &Seed,
    invite_id: u64,
) -> Result<Node> {
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let c = app.connect(*A)?;
    let mut node = enroll(app, c, submit(seed, invite_id))?;
    app.disconnect(c)?;
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    node.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &node, 2)?;
    Ok(node)
}

fn member_reply(app: &Application, c: ConnectionId, id: u64) -> Result<Reply> {
    loop {
        let output = next_output(app);
        let Output::Send {
            connection,
            message: Message::Reply { id: of, result },
        } = output
        else {
            panic!("expected a reply, got {output:?}")
        };
        assert_eq!(connection, c);
        if of == ExchangeId(id) {
            return result;
        }
        assert!(matches!(result, Ok(Reply::NodeData(_))));
    }
}

fn member_request(app: &Application, c: ConnectionId, id: u64, open: Exchange) -> Result<Reply> {
    app.open(c, ExchangeId(id), open)?;
    member_reply(app, c, id)
}

fn member_stream(app: &Application, c: ConnectionId) -> Result<runtime::node_subscription::Data> {
    let welcome = member_request(app, c, 1, Exchange::MemberHello(hello()))?;
    assert!(matches!(welcome, Reply::Welcome(_)));
    loop {
        match member_reply(app, c, 1)? {
            Reply::Resets(_) => {}
            Reply::NodeData(delivery) => return Ok(delivery.data),
            other => panic!("unexpected {other:?}"),
        }
    }
}

fn pending_key(id: u64, scope: KeyScope) -> CustodialKey {
    CustodialKey {
        id,
        scope: scope.into(),
        epoch: PositiveU64(1),
        state: CustodialKeyState::Pending(Pending {}),
    }
}

struct Held {
    custody: datamodel::protocols::CustodyKeyContext,
    share: custody::Share,
    source: datamodel::protocols::CustodySource,
}

/// The custodian of a second node of tenant `A`, as a test plays it on the
/// member connection of the node.
struct Custodian {
    seed: Seed,
    record: Node,
    version: u32,
    principal: u32,
    suite: CustodySuite,
    connection: ConnectionId,
    exchange: u64,
    held: Vec<Held>,
}

impl Custodian {
    fn node_write(&self, operation_id: u32, change: Mutation, now: i64) -> ProposedWrite {
        ProposedWrite {
            header: datamodel::protocols::ProposalHeader {
                author_kind: AuthorKind::Node,
                author: self.record.unredacted.id,
                session: None,
                operation_id,
                author_time: now,
                nonce: ProposedWrite::fresh_nonce(),
            },
            mutations: vec![change.into()],
            signature: None,
        }
    }

    fn acquire(
        &mut self,
        app: &Application,
        position: &control::Verified,
        key: &CustodialKey,
        now: i64,
    ) -> Result<()> {
        use datamodel::protocols::messages::AcquireCustody as Confirm;
        let entitlement = control::entitlement(&position.state, self.principal).unwrap();
        let seat = auth::custodian::Seat {
            cluster: *A,
            principal: self.principal,
            node: self.record.unredacted.id,
            suite: self.suite,
            entitlement: entitlement.value.id,
            key,
        };
        let signer = self.seed.signer();
        loop {
            self.exchange += 1;
            let receiver = custody::Receiver::new().unwrap();
            let request = seat
                .request(&receiver, position.control_head, &signer)
                .unwrap();
            let open = Exchange::Node(runtime::NodeRequest::Acquire(request.clone()));
            let (share, custody, proof) =
                match member_request(app, self.connection, self.exchange, open)? {
                    Reply::MintOffer(offer) => {
                        let (share, custody, proof) =
                            seat.mint(&offer, position, now, &signer).unwrap();
                        (share, custody, Confirm::ConfirmMint(proof))
                    }
                    Reply::JoinOffer(offer) => {
                        let (share, proof) = seat
                            .join(&receiver, &request, &offer, &position.state)
                            .unwrap();
                        (share, offer.custody.clone(), Confirm::ConfirmJoin(proof))
                    }
                    Reply::RetryCustody(_) => {
                        thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                    other => panic!("unexpected {other:?}"),
                };
            app.send(
                self.connection,
                ExchangeId(self.exchange),
                Continuation::Acquire(Box::new(proof)),
            )?;
            let Reply::ConfirmedCustody(source) =
                member_reply(app, self.connection, self.exchange)?
            else {
                panic!("missing receipt")
            };
            self.held.push(Held {
                custody,
                share,
                source,
            });
            return Ok(());
        }
    }

    fn report(&mut self, app: &Application, now: i64) -> Result<()> {
        use datamodel::protocols::CustodySourceHolder as By;
        let mut status = KeyMaterialStatus {
            guard_keys: vec![],
            private_keys: vec![],
            leader_shares: vec![],
            custodian_shares: vec![],
        };
        for held in &self.held {
            match held.source.holder {
                By::CustodyEntitlementId(_) => status.private_keys.push(held.custody.key.id),
                By::CustodianPairId(pair) => status.custodian_shares.push(pair),
                By::LeaderAndStandbys(_) => {
                    panic!("a custodian holds no share of the leader scope")
                }
            }
        }
        self.record.redacted.reported.key_material = Some(status);
        self.version += 1;
        let change = Mutation::Update {
            entity: self.record.clone().into(),
            version: self.version,
        };
        let mut write = self.node_write(submission::NODE_REPORT, change.clone(), now);
        auth::authority::NodeSigner::new(*A, &self.seed)
            .sign(&mut write, None)
            .unwrap();
        let report = Operation {
            header: write.header.into(),
            changes: vec![change.into()],
            signature: write.signature,
        };
        self.exchange += 1;
        let open = Exchange::Node(runtime::NodeRequest::Write(report));
        member_request(app, self.connection, self.exchange, open).map(drop)
    }

    fn transfer(
        &self,
        request: &datamodel::protocols::TransferRequest,
        position: &control::Verified,
    ) -> datamodel::protocols::CustodyTransfer {
        let held = self.held.iter().find(|h| h.custody == request.custody);
        let held = held.expect("the node holds the key of the request");
        let admission = auth::custodian::Admission {
            control_head: position.control_head,
            state: &position.state,
            key: &held.custody,
        };
        let signer = self.seed.signer();
        auth::custodian::transfer(&held.share, request, &admission, self.principal, &signer)
            .expect("the leader asks for what the principal may have")
    }

    /// Under the standard suite only.
    fn rewrap(
        &self,
        request: &datamodel::protocols::RewrapRequest,
        state: &datamodel::control::ControlState,
        now: i64,
    ) -> ProposedWrite {
        let recipient = control::custody_recipient(state);
        let held = self.held.iter().find(|h| h.custody == request.custody);
        let held = held.expect("the node holds the key of the request");
        let copy = custody::recovery_copy(recipient, &held.custody, &held.share, None).unwrap();
        let operation = datamodel::operation_id::cluster::REWRAP_CUSTODY;
        let mut write = self.node_write(operation, Mutation::Create(copy.into()), now);
        auth::authority::NodeSigner::new(*A, &self.seed)
            .sign(&mut write, None)
            .unwrap();
        write
    }
}

fn directory(name: &str) -> Result<Directory> {
    let dir =
        Directory(std::env::temp_dir().join(format!("runtime-{}-{name}", std::process::id())));
    fs::create_dir(&dir.0)?;
    Ok(dir)
}

#[test]
fn enrollment_survives_replay_and_only_current_members_can_collect_or_renew() -> Result<()> {
    enrollment_lifecycle(false)
}

#[test]
fn an_expired_certificate_requires_a_fresh_collection() -> Result<()> {
    enrollment_lifecycle(true)
}

fn enrollment_lifecycle(expire: bool) -> Result<()> {
    let dir = directory(if expire {
        "cluster-expiry"
    } else {
        "cluster-pki"
    })?;
    let node_keys = NodeKeys::new(LEADER.clone(), CustodySuite::Tdh2a);
    let leader = node_keys.seed().clone();
    // The guard key and the leader scope open the cluster CA after the
    // restart.
    let shares = dir.0.join("shares");
    node_keys.attach_store(&shares)?;
    let mut host = host_with(node_keys);
    host.settings = Some(cluster::settings(":9443", false));
    let (mut runtime, worker) = start(&dir, host, true)?;
    let app = runtime.application(0);
    let alice = admin(app, *A)?;
    let c = app.connect_from(
        *A,
        runtime::Peer::Client,
        Some("192.0.2.8".parse().unwrap()),
    )?;
    assert!(matches!(
        app_request(app, c, 1, Exchange::RenewCertificate),
        Err(Error::Denied)
    ));
    let bob = app.connect(*A)?;
    app_request(app, bob, 2, app_resume_session(*A, 2))?;
    for secret_id in 1..=6 {
        assert!(matches!(
            reveal(
                app,
                alice,
                SecretRef {
                    secret_id,
                    version: PositiveU32(1)
                }
            ),
            Err(Error::Denied)
        ));
    }
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let seed = Seed::generate().unwrap();
    let machine = Secondary::of(&seed).unwrap();
    assert!(matches!(poll(app, c, &machine)?, Status::Unknown));
    let mut pending = enroll(app, c, submit(&seed, 1))?;
    assert_eq!(pending.unredacted.id, 2);
    assert!(matches!(poll(app, c, &machine)?, Status::Pending));
    assert!(enroll(app, c, submit(&seed, 1)).is_err());
    runtime.shutdown()?;
    worker.join().unwrap();

    let e = Engine::open(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?;
    let observed = e
        .latest::<datamodel::entities::reported::NodeObservedStatus>(pending.unredacted.id)?
        .unwrap();
    assert_eq!(
        observed.metadata.acceptance.block_seq,
        e.latest::<Node>(pending.unredacted.id)?
            .unwrap()
            .metadata
            .acceptance
            .block_seq
    );
    assert_eq!(observed.value.unwrap().redacted.remote_address, "192.0.2.8");
    e.close()?;
    fs::remove_file(dir.0.join("1.mat"))?;
    let node_keys = restarted(leader, CustodySuite::Tdh2a, &shares);
    let host = host_with(node_keys);
    let clock = host.time.clone();
    let (mut runtime, worker) = start(&dir, host, false)?;
    let app = runtime.application(0);
    let machine = Secondary::of(&seed).unwrap();
    let c = app.connect(*A)?;
    assert!(matches!(poll(app, c, &machine)?, Status::Pending));
    let alice = admin(app, *A)?;
    pending.unredacted.status = NodeLifecycleStatus::MemberActive;
    pending.unredacted.operator.enrolled_time = Some(1);
    pending.unredacted.operator.name = Label("worker".into());
    update(app, alice, &pending, 2)?;
    let Status::Accepted {
        node_id,
        node_name,
        certificate,
        ..
    } = poll(app, c, &machine)?
    else {
        panic!()
    };
    assert_eq!((node_id, node_name), (2, "worker".to_string()));
    let fingerprint = runtime::pki::fingerprint(&certificate.ca_pem).unwrap();
    assert!(machine.accepts(fingerprint, &certificate, 0));
    let peer = app.connect_node(*A, certificate.certificate_pem.clone())?;
    let wrong = app.connect_node(*B, certificate.certificate_pem.clone())?;
    assert!(matches!(
        app_request(app, wrong, 9, Exchange::RenewCertificate),
        Err(Error::Denied)
    ));
    assert!(matches!(
        app_request(app, peer, 9, Exchange::Head),
        Err(Error::Denied)
    ));
    let Reply::RenewedCertificate(renewed) = app_request(app, peer, 9, Exchange::RenewCertificate)?
    else {
        panic!()
    };
    assert_ne!(renewed.certificate_pem, certificate.certificate_pem);
    assert!(machine.accepts(fingerprint, &renewed, 0));
    if expire {
        app_request(app, alice, 11, Exchange::Logout)?;
        clock.store(certificate.not_after, Ordering::Relaxed);
        assert!(matches!(
            app_request(app, peer, 9, Exchange::RenewCertificate),
            Err(Error::Denied)
        ));
        let Status::Accepted {
            certificate: recovered,
            ..
        } = poll(app, c, &machine)?
        else {
            panic!()
        };
        assert!(machine.accepts(fingerprint, &recovered, certificate.not_after));
        let peer = app.connect_node(*A, recovered.certificate_pem)?;
        assert!(matches!(
            app_request(app, peer, 10, Exchange::RenewCertificate)?,
            Reply::RenewedCertificate(_)
        ));
        runtime.shutdown()?;
        worker.join().unwrap();
        return Ok(());
    }
    let member = runtime.application(1).connect_member(*A, 2)?;
    let app = runtime.application(1);
    assert!(matches!(
        app_request(app, member, 1, Exchange::MemberHello(hello()))?,
        Reply::Welcome(_)
    ));
    let next = || {
        typed_reply(
            &mut VecDeque::from([next_output(app)]),
            member,
            ExchangeId(1),
        )
    };
    assert!(matches!(next()?, Reply::Resets(_)));
    loop {
        use runtime::node_subscription::Data;
        let Reply::NodeData(d) = next()? else {
            panic!()
        };
        match d.data {
            Data::Replay(_) => continue,
            Data::Projection(frame, None) if frame.snapshot => break,
            _ => panic!("expected redacted replay or a projection snapshot"),
        }
    }
    pending.unredacted.status = NodeLifecycleStatus::MemberEvicted;
    let app = runtime.application(0);
    let mut header = user_header(submission::ENTITY_WRITES);
    header.author_time = clock.load(Ordering::Relaxed);
    app_request(
        app,
        alice,
        41,
        Exchange::Write(Operation {
            header,
            changes: vec![
                Mutation::Update {
                    entity: pending.into(),
                    version: 3,
                }
                .into(),
            ],
            signature: None,
        }),
    )?;
    assert!(matches!(
        typed_reply(
            &mut VecDeque::from([next_output(runtime.application(1))]),
            member,
            ExchangeId(1)
        )?,
        Reply::Evicted
    ));
    assert!(
        matches!(next_output(runtime.application(1)), Output::Close {connection} if connection == member)
    );
    let app = runtime.application(0);
    assert!(matches!(
        app_request(app, peer, 9, Exchange::RenewCertificate),
        Err(Error::Denied)
    ));
    assert!(matches!(poll(app, c, &machine)?, Status::Rejected));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn only_valid_requests_consume_invites_and_decisions_survive_lost_replies() -> Result<()> {
    let dir = directory("enrollment-refusals")?;
    let host = host_with(NodeKeys::new(LEADER.clone(), CustodySuite::Tdh2a));
    let clock = host.time.clone();
    let (mut runtime, worker) = start(&dir, host, true)?;
    let app = runtime.application(0);
    let alice = admin(app, *A)?;
    let c = app.connect(*A)?;
    let mut link = invite();
    link.unredacted.max_uses = Some(PositiveU32(1));
    write(
        app,
        alice,
        Mutation::Create(link.clone().into()),
        submission::ENTITY_WRITES,
    )?;
    let seed = Seed::generate().unwrap();
    let machine = Secondary::of(&seed).unwrap();
    let other = Seed::generate().unwrap();
    let request = || submit(&seed, 1);
    let mut bad = request();
    bad.cluster_protocol_version += 1;
    assert!(matches!(
        enroll(app, c, bad),
        Err(Error::Request("cluster protocol mismatch"))
    ));
    let mut forged = node(&seed, 1);
    forged.unredacted.enrollment_signature.as_mut().unwrap()[0] ^= 1;
    let mut bad = request();
    bad.write.changes = vec![Mutation::Create(forged.into()).into()];
    sign_request(*A, &mut bad.write);
    assert!(matches!(
        enroll(app, c, bad),
        Err(Error::Law(&engine::law::NODE_ENROLLMENT_PROOF))
    ));
    let mut bad = request();
    bad.write.signature = None;
    assert!(matches!(enroll(app, c, bad), Err(Error::Denied)));
    let mut bad = request();
    bad.write.header.author = 2;
    assert!(matches!(enroll(app, c, bad), Err(Error::Denied)));
    let mut bad = request();
    bad.certificate_request = vec![1, 2, 3];
    assert!(matches!(
        enroll(app, c, bad),
        Err(Error::Request("invalid cluster certificate request"))
    ));
    let mut bad = request();
    bad.certificate_request = submit(&other, 1).certificate_request;
    assert!(matches!(
        enroll(app, c, bad),
        Err(Error::Rule(engine::Rule::NodeEnrollmentForm))
    ));
    let mut bad = request();
    bad.write.header.operation_id = submission::ENTITY_WRITES;
    assert!(matches!(
        enroll(app, c, bad),
        Err(Error::Rule(engine::Rule::NodeEnrollmentForm))
    ));
    assert!(matches!(poll(app, c, &machine)?, Status::Unknown));
    // Discard the result and reconnect. No enrollment session or stored CSR
    // is needed to find the committed request.
    app.open(
        c,
        ExchangeId(77),
        Exchange::EnrollmentRequest(Box::new(request())),
    )?;
    drop(next_output(app));
    app.disconnect(c)?;
    let c = app.connect(*A)?;
    assert!(matches!(poll(app, c, &machine)?, Status::Pending));
    assert!(matches!(
        enroll(app, c, submit(&other, 1)),
        Err(Error::Rule(engine::Rule::NodeEnrollmentInviteClosed))
    ));
    let mut rejected = node(&seed, 1);
    rejected.unredacted.id = 2;
    rejected.unredacted.status = NodeLifecycleStatus::EnrollmentCancelled;
    update(app, alice, &rejected, 2)?;
    assert!(matches!(poll(app, c, &machine)?, Status::Rejected));
    assert!(matches!(
        enroll(app, c, submit(&other, 1)),
        Err(Error::Rule(engine::Rule::NodeEnrollmentInviteClosed))
    ));

    link.unredacted.expires_at = Some(10);
    write(
        app,
        alice,
        Mutation::Create(link.clone().into()),
        submission::ENTITY_WRITES,
    )?;
    clock.store(10, Ordering::Relaxed);
    assert!(matches!(
        enroll(app, c, submit(&other, 2)),
        Err(Error::Rule(engine::Rule::NodeEnrollmentInviteClosed))
    ));
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let mut revoked = invite();
    revoked.unredacted.id = 3;
    revoked.unredacted.status = NodeInviteStatus::Revoked;
    write(
        app,
        alice,
        Mutation::Update {
            entity: revoked.into(),
            version: 2,
        },
        datamodel::operation_id::client::REVOKE_LINK,
    )?;
    assert!(matches!(
        enroll(app, c, submit(&other, 3)),
        Err(Error::Rule(engine::Rule::NodeEnrollmentInviteClosed))
    ));
    assert!(matches!(
        poll(app, c, &Secondary::of(&other).unwrap())?,
        Status::Unknown
    ));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_locked_vault_keeps_the_approval_but_cannot_sign() -> Result<()> {
    let dir = directory("enrollment-locked")?;
    let host = host_with(NodeKeys::new(LEADER.clone(), CustodySuite::Tdh2a));
    let (mut runtime, worker) = start(&dir, host, true)?;
    let app = runtime.application(0);
    let alice = admin(app, *A)?;
    let c = app.connect(*A)?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let seed = Seed::generate().unwrap();
    let machine = Secondary::of(&seed).unwrap();
    let mut member = enroll(app, c, submit(&seed, 1))?;
    member.unredacted.status = NodeLifecycleStatus::MemberActive;
    member.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &member, 2)?;
    let Status::Accepted { certificate, .. } = poll(app, c, &machine)? else {
        panic!()
    };
    // The status states whether this primary holds the current guard key.
    let status = |app: &mut Application| -> Result<_> {
        let alice = admin(app, *A)?;
        let Reply::State(state) = app_request(app, alice, 2, Exchange::StateSnapshot)? else {
            panic!()
        };
        app.disconnect(alice)?;
        Ok(state.secrets_status.clone().unwrap())
    };
    let first = Some(engine::custody::FIRST_GUARD_VERSION);
    let unlocked = status(app)?;
    assert!(unlocked.unlocked);
    assert_eq!(unlocked.guard_version, first);
    runtime.shutdown()?;
    worker.join().unwrap();
    let (mut runtime, worker) = start(&dir, TestHost::default(), false)?;
    let app = runtime.application(0);
    let locked = status(app)?;
    assert!(!locked.unlocked);
    assert_eq!(locked.guard_version, first);
    let c = app.connect(*A)?;
    let peer = app.connect_node(*A, certificate.certificate_pem)?;
    assert!(matches!(poll(app, c, &machine), Err(Error::Unavailable)));
    assert!(matches!(
        app_request(app, peer, 1, Exchange::RenewCertificate),
        Err(Error::Unavailable)
    ));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_node_enrols_from_a_pinned_checkpoint_and_a_wrong_pin_gets_the_whole_sequence() -> Result<()> {
    use datamodel::{control::EntityVersion, wire::CheckpointPin};
    let dir = directory("enrollment-pin")?;
    let host = host_with(NodeKeys::new(LEADER.clone(), CustodySuite::Tdh2a));
    let (mut runtime, worker, log) = start_on(&dir, host, true, Default::default(), &[*A])?;
    let app = runtime.application(0);
    let alice = admin(app, *A)?;
    let c = app.connect(*A)?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let seed = Seed::generate().unwrap();
    let machine = Secondary::of(&seed).unwrap();
    let mut member = enroll(app, c, submit(&seed, 1))?;
    member.unredacted.status = NodeLifecycleStatus::MemberActive;
    member.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &member, 2)?;

    // Block 2 holds the decision of the fixture that entitled the leader.
    let pinned = position(app, *A)?;
    assert_eq!(pinned.control_seq, 2);
    let checkpoint = control::checkpoint(&pinned, block_reference(&log, *A, 2));
    let pin = ::client::root::checkpoint_pin(&checkpoint);
    let principal = entitle(app, *A, seed.principal_key(), all_scopes())?;
    let head = position(app, *A)?;
    assert_eq!(head.control_seq, 3);
    assert!(control::entitlement(&head.state, principal).is_some());

    let collect = |app: &mut Application, pin: Option<CheckpointPin>| -> Result<_> {
        let Status::Accepted { control, .. } = poll_from(app, c, &machine, pin)? else {
            panic!("the node is a member")
        };
        Ok(control)
    };
    let resumed = collect(app, Some(pin.clone()))?;
    assert_eq!(resumed.checkpoint.as_ref(), Some(&checkpoint));
    assert_eq!(resumed.first, EntityVersion(3));
    assert_eq!(resumed.writes.len(), 1);
    assert_eq!(
        ::client::root::verify(&A, Some(&pin), &resumed).unwrap(),
        head
    );

    let whole = collect(app, None)?;
    assert_eq!(whole.checkpoint, None);
    assert_eq!(whole.first, EntityVersion(1));
    assert_eq!(whole.writes.len(), 3);
    assert_eq!(::client::root::verify(&A, None, &whole).unwrap(), head);

    let refused = |pin: Option<&CheckpointPin>, sequence: &datamodel::wire::ControlSequence| {
        ::client::root::verify(&A, pin, sequence).is_err()
    };
    let mut forged = whole.clone();
    forged.writes[2].signatures[0].signature[0] ^= 1;
    assert!(refused(None, &forged));
    let mut forged = resumed.clone();
    forged.writes[0].signatures[0].signature[0] ^= 1;
    assert!(refused(Some(&pin), &forged));
    let mut restated = resumed.clone();
    restated.checkpoint = Some(control::checkpoint(&pinned, block_reference(&log, *A, 1)));
    assert!(refused(Some(&pin), &restated));
    for lost in 0..2 {
        let mut truncated = whole.clone();
        truncated.writes.remove(lost);
        assert!(refused(None, &truncated));
    }
    assert!(::client::root::verify(&B, None, &whole).is_err());
    // A sequence that lost its last decision is not refused: it is the
    // position before that decision.
    let mut earlier = whole.clone();
    earlier.writes.pop();
    assert_eq!(::client::root::verify(&A, None, &earlier).unwrap(), pinned);

    let mut wrong = pin.clone();
    wrong.digest[0] ^= 1;
    let ahead = CheckpointPin {
        control_seq: EntityVersion(4),
        digest: pin.digest,
    };
    for other in [wrong, ahead] {
        let answer = collect(app, Some(other.clone()))?;
        assert_eq!(answer, whole);
        assert!(::client::root::verify(&A, Some(&other), &answer).is_err());
    }
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn failed_bootstrap_leaves_no_partial_identity() -> Result<()> {
    let dir = directory("cluster-bootstrap")?;
    let mut e = Engine::create(dir.0.join("one"), PageSize::new(16384).unwrap())?;
    let host = host_with(NodeKeys::new(LEADER.clone(), CustodySuite::Tdh2a));
    assert!(matches!(
        enrollment::load(&e, *A, &host),
        Err(Error::Unavailable)
    ));
    let vault = host.vault.current().unwrap();
    let founding = founding_of(1, &LEADER, false);
    found(&mut e, &founding, primary(), &vault, vec![], 1)?;
    let mut config = cluster::settings(":9443", false);
    config.unredacted.custody_suite = vault.suite;
    e.provision_settings(1, config)?;
    let pending = e.bootstrap_cluster(1)?;
    let genesis = founded(&founding);
    let key = runtime::leader::mint(&mut e, *A, &vault, &genesis, pending, 1)?;
    let guard = engine::custody::FIRST_GUARD_VERSION;
    let result = e.seal_cluster(1, |slot, id| {
        if matches!(slot, Slot::WorkloadCaKey) {
            return Err(Error::Unavailable);
        }
        runtime::leader::seal_with(&vault, guard, key.clone(), id, b"secret")
    });
    assert!(matches!(result, Err(Error::Unavailable)));
    // The refused attempt left no secret, so the next one seals all six.
    e.seal_cluster(1, |_, id| {
        runtime::leader::seal_with(&vault, guard, key.clone(), id, b"secret")
    })?;
    assert!(e.has_pending_writes());
    assert!(matches!(
        enrollment::load(&e, *A, &host),
        Err(Error::Unavailable)
    ));
    e.discard();
    assert!(e.indexes().entities.versions.is_empty());
    assert!(e.indexes().laws.files.vault.is_empty());
    Ok(())
}

#[test]
fn expired_primary_can_renew_without_changing_the_ca_or_either_key() -> Result<()> {
    let dir = directory("cluster-primary-expiry")?;
    let (log, worker) = Log::open(&dir.0, 1 << 20)?.start(1 << 16)?;
    let mut committer = Committer::new(log);
    let engine = Engine::create(dir.0.join("primary.mat"), PageSize::new(16384).unwrap())?;
    committer.attach(*A, engine, |_, _| unreachable!())?;
    let host = host_with(NodeKeys::new(LEADER.clone(), CustodySuite::Tdh2a));
    committer.run(*A, |e| found_host(e, *A, &host, 0), |p| host.sign(*A, p))?;
    committer.wait()?.unwrap();
    let load = |c: &Committer<()>| enrollment::load(c.ready(&*A).unwrap(), *A, &host);
    let first = load(&committer)?;
    host.time.store(366 * 86_400_000, Ordering::Relaxed);
    assert!(matches!(load(&committer), Err(Error::Unavailable)));
    committer.run(
        *A,
        |e| enrollment::renew_primary(e, *A, &host),
        |p| host.sign(*A, p),
    )?;
    committer.wait()?.unwrap();
    let renewed = load(&committer)?;
    assert_ne!(first.primary_certificate, renewed.primary_certificate);
    assert_eq!(first.ca.certificate, renewed.ca.certificate);
    assert_eq!(first.ca.key.digest(), renewed.ca.key.digest());
    assert_eq!(first.primary_key.digest(), renewed.primary_key.digest());
    committer.detach(&*A).close()?;
    drop(committer);
    worker.join().unwrap();
    Ok(())
}
