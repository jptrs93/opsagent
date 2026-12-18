use super::*;
use datamodel::{operation_id::client, wire::CoreStateLeafValue};
use engine::cluster::Slot;
use openssl::{pkey::PKey, x509::X509};
use runtime::{
    Application,
    enrollment::{self, CertificateRequest, Enrollment, PROTOCOL_VERSION, Status},
    pki::Secondary,
    vault::Master,
};

fn hello() -> datamodel::protocols::NodeHello {
    datamodel::protocols::NodeHello {
        software_version: "test".into(),
        cluster_protocol_version: PROTOCOL_VERSION,
        redacted_through: None,
        full_through: None,
        entities: false,
    }
}

fn node(identifier: &str) -> Node {
    Node::from(LogicalNode {
        signing_public_key: auth::vault::node_public_key(&Credential(vec![1; 32])),
        id: 0,
        status: NodeLifecycleStatus::EnrollmentRequested,
        operator: NodeOperator {
            name: Label(identifier.into()),
            enrolled_time: None,
        },
        reported: NodeReported {
            key_material: None,
            identifier: identifier.into(),
            underlay_address: NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
                octets: [10, 0, 0, 2],
            }),
            wg_public_key: "A".repeat(43) + "=",
            host_addresses: vec![],
            architecture: Some(CpuArchitecture::Arm64),
            capacity: Some(NodeCapacity {
                cpu_count: PositiveU32(1),
                memory_bytes: PositiveU64(1024),
                disk_bytes: PositiveU64(1024),
                devices: vec![],
            }),
            release: Some(RunningRelease {
                version: NonEmptyString("1".into()),
                sha256: [1; 32],
                external_time: None,
            }),
        },
        invite: Some(1),
        release: None,
        profile: None,
        capabilities: NodeCapabilities::of(true),
    })
}

fn primary() -> Node {
    let mut n = node("primary");
    n.unredacted.id = 1;
    n.unredacted.invite = None;
    n.unredacted.status = NodeLifecycleStatus::MemberActive;
    n.unredacted.operator.enrolled_time = Some(0);
    n
}

fn invite() -> NodeInvite {
    NodeInvite::from(LogicalNodeInvite {
        id: 0,
        label: Some(Label("workers".into())),
        link_key: "x".repeat(32),
        uses: 0,
        max_uses: Some(PositiveU32(2)),
        revoked_at: None,
        expires_at: None,
    })
}

fn submit(machine: &Secondary, invite: u64) -> Enrollment {
    let mut n = node(&machine.identifier);
    n.unredacted.invite = Some(invite);
    Enrollment {
        worker_signature: None,
        invite: Credential(format!("n_{invite}.{}", "x".repeat(32)).into_bytes()),
        write: Operation {
            header: EventHeader {
                author_kind: AuthorKind::NodeInvite,
                author: invite,
                session: None,
                operation_id: client::ENROLLMENT_REQUEST,
                author_time: 0,
            },
            changes: vec![Mutation::Create(n.into())],
            signature: None,
        },
        cluster_protocol_version: PROTOCOL_VERSION,
        certificate_request: machine.request.clone(),
    }
}

fn poll(app: &Application, c: ConnectionId, machine: &Secondary) -> Result<Status> {
    let request = CertificateRequest {
        certificate_request: machine.request.clone(),
        cluster_protocol_version: PROTOCOL_VERSION,
        software_version: "1".into(),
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

fn write(app: &Application, c: ConnectionId, mutation: Mutation, operation: u32) -> Result<()> {
    let write = Operation {
        header: user_header(operation),
        changes: vec![mutation],
        signature: None,
    };
    assert!(matches!(
        app_request(app, c, 41, Exchange::Write(write))?,
        Reply::Written { .. }
    ));
    Ok(())
}

fn update(app: &Application, c: ConnectionId, node: &Node, version: u32) -> Result<()> {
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

fn pin(app: &Application, c: ConnectionId) -> Result<[u8; 32]> {
    let Reply::ClusterCaFingerprint(pin) = app_request(app, c, 2, Exchange::ClusterCaFingerprint)?
    else {
        panic!()
    };
    Ok(pin)
}

fn host_with(master: Master) -> TestHost {
    let host = TestHost::default();
    host.vault.unlock(master);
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

#[path = "cluster.rs"]
mod cluster;

fn start_with(
    dir: &Directory,
    host: TestHost,
    initial: bool,
    services: runtime::Services,
) -> Result<(Runtime, thread::JoinHandle<()>)> {
    start_for(dir, host, initial, services, &[A, B])
}

pub(super) fn with_custody(name: &str) -> Result<(Directory, Runtime, thread::JoinHandle<()>)> {
    let dir = directory(name)?;
    let mut host = host_with(Master::generate(PositiveU32(1), CustodySuite::Tdh2a).unwrap());
    host.bootstrap_custody = true;
    host.settings = Some(cluster::settings(":9443", false, false));
    let (rt, worker) = start_for(&dir, host, true, Default::default(), &[A])?;
    Ok((dir, rt, worker))
}

fn start_for(
    dir: &Directory,
    host: TestHost,
    initial: bool,
    services: runtime::Services,
    ids: &[TenantId],
) -> Result<(Runtime, thread::JoinHandle<()>)> {
    let (log, worker) = Log::open(&dir.0, 1 << 20)?.start(1 << 16)?;
    let mut tenants = vec![];
    let page = PageSize::new(16384).unwrap();
    for &id in ids {
        let path = dir.0.join(format!("{}.mat", id[0]));
        if initial {
            let mut committer = Committer::new(log.clone());
            committer.attach(id, Engine::create(&path, page)?, |_, _| unreachable!())?;
            committer.run(
                id,
                |engine| {
                    engine.start_primary(1, 1, 0)?;
                    let mut access = initial_access();
                    for entity in &mut access {
                        if let engine::Entity::UserSession(session) = entity {
                            session.unredacted.expires_at = i64::MAX;
                        }
                    }
                    let engine::Entity::AuthzGrant(grant) = access.last_mut().unwrap() else {
                        panic!()
                    };
                    grant.grant = AuthzGrantGrant::AuthzRules(AuthzRules {
                        rules: access_rules(true),
                    });
                    if host.bootstrap_custody {
                        let (root, _) = host.vault.current().unwrap().wrap(id, 1).unwrap();
                        host.recovery.get_or_init(|| root.root.clone());
                        access.push(root.root.into());
                        for (i, mut s) in root.slots.into_iter().enumerate() {
                            s.unredacted.id = i as u64 + 1;
                            access.push(s.into());
                        }
                    }
                    engine.bootstrap_access(0, access)?;
                    if let Some(config) = &host.settings {
                        engine.provision_settings(0, config.clone())?;
                    }
                    let mut leader = primary();
                    if host.bootstrap_custody {
                        leader.unredacted.signing_public_key =
                            host.vault.current().unwrap().signing_public_key();
                    }
                    enrollment::bootstrap(engine, id, &host, leader)?;
                    Ok(())
                },
                |p| host.sign(id, p),
            )?;
            committer.wait()?.unwrap();
            if let Some(seed) = host.seed {
                committer.run(id, seed, |p| host.sign(id, p))?;
                committer.wait()?.unwrap();
            }
            let e = committer.detach(&id);
            let material = enrollment::load(&e, id, &host)?;
            host.authority.get_or_init(|| runtime::pki::Authority {
                certificate: material.ca.certificate.clone(),
                key: Credential(material.ca.key.0.clone()),
            });
            assert!(material.valid(host.time.load(Ordering::Relaxed)));
            let open = |slot| {
                let (secret_id, sealed) = e.cluster_secret(slot)?;
                host.unseal(id, secret_id, &sealed)
            };
            let cert = X509::from_pem(&open(Slot::WorkloadCaCert)?).unwrap();
            let key = PKey::private_key_from_pem(&open(Slot::WorkloadCaKey)?).unwrap();
            assert!(cert.public_key().unwrap().public_eq(&key));
            assert!(cert.verify(&key).unwrap());
            let cluster_ca = X509::from_pem(&material.ca.certificate).unwrap();
            assert!(!cluster_ca.public_key().unwrap().public_eq(&key));
            for secret_id in 1..=6 {
                let s = e.latest::<Secret>(secret_id)?.unwrap().value.unwrap();
                assert!(s.redacted.value.is_none() && s.redacted.sealed.is_some());
            }
            assert!(!e.has_pending_writes());
            e.close()?;
        }
        // A missing checkpoint recovers entirely from the authenticated log.
        let engine = if path.exists() {
            Engine::open(path, page)?
        } else {
            Engine::create(path, page)?
        };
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
    Ok((runtime, worker))
}

fn directory(name: &str) -> Result<Directory> {
    let dir =
        Directory(std::env::temp_dir().join(format!("runtime-{}-{name}", std::process::id())));
    fs::create_dir(&dir.0)?;
    Ok(dir)
}

#[test]
fn enrollment_survives_replay_and_only_current_members_can_collect_or_renew() -> Result<()> {
    let dir = directory("cluster-pki")?;
    let master = Master::generate(
        PositiveU32(1),
        datamodel::entities::core::CustodySuite::Tdh2a,
    )
    .unwrap();
    let machine_key = master.local_file();
    let slots = master.machine_slots(A, 1).unwrap();
    let mut host = host_with(master);
    host.settings = Some(cluster::settings(":9443", false, false));
    let (mut runtime, worker) = start(&dir, host, true)?;
    let app = runtime.application(0);
    let alice = admin(app, A)?;
    let fingerprint = pin(app, alice)?;
    let other = admin(app, B)?;
    assert_ne!(fingerprint, pin(app, other)?);
    let c = app.connect_from(A, runtime::Peer::Client, Some("192.0.2.8".parse().unwrap()))?;
    assert!(matches!(pin(app, c), Err(Error::Denied)));
    assert!(matches!(
        app_request(app, c, 1, Exchange::RenewCertificate),
        Err(Error::Denied)
    ));
    let bob = app.connect(A)?;
    app_request(app, bob, 2, app_resume_session(A, 2))?;
    assert!(matches!(pin(app, bob), Err(Error::Denied)));
    for secret_id in 1..=6 {
        assert!(matches!(
            app_request(
                app,
                alice,
                3,
                Exchange::PrepareReveal(SecretRef {
                    secret_id,
                    version: PositiveU32(1)
                })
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
    let machine = Secondary::generate().unwrap();
    assert!(matches!(poll(app, c, &machine)?, Status::Unknown));
    let mut pending = enroll(app, c, submit(&machine, 1))?;
    assert_eq!(pending.unredacted.id, 2);
    assert!(matches!(poll(app, c, &machine)?, Status::Pending));
    assert!(enroll(app, c, submit(&machine, 1)).is_err());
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
    let host =
        host_with(Master::from_machine(A, CustodySuite::Tdh2a, 1, &machine_key, &slots).unwrap());
    let clock = host.time.clone();
    let (mut runtime, worker) = start(&dir, host, false)?;
    let app = runtime.application(0);
    let machine = Secondary::from_key(machine.key).unwrap();
    let c = app.connect(A)?;
    assert!(matches!(poll(app, c, &machine)?, Status::Pending));
    let alice = admin(app, A)?;
    assert_eq!(pin(app, alice)?, fingerprint);
    pending.unredacted.status = NodeLifecycleStatus::MemberActive;
    pending.unredacted.operator.enrolled_time = Some(1);
    pending.unredacted.operator.name = Label("worker".into());
    update(app, alice, &pending, 2)?;
    let Status::Accepted {
        node_id,
        node_name,
        certificate,
    } = poll(app, c, &machine)?
    else {
        panic!()
    };
    assert_eq!((node_id, node_name), (2, "worker".to_string()));
    assert!(machine.accepts(fingerprint, &certificate, 0));
    let peer = app.connect_node(A, certificate.certificate_pem.clone())?;
    let wrong = app.connect_node(B, certificate.certificate_pem.clone())?;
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
    let peer = app.connect_node(A, recovered.certificate_pem)?;
    let member = runtime.application(1).connect_member(A, 2)?;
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
    update(app, alice, &pending, 3)?;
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

fn go_members(engine: &mut Engine) -> Result<()> {
    let user = |change| Operation {
        header: user_header(submission::ENTITY_WRITES),
        changes: vec![change],
        signature: None,
    };
    engine.submit(1, SESSION.caller, user(Mutation::Create(invite().into())))?;
    for name in ["coflip-prod", "waiting"] {
        let mut request = submit(&Secondary::generate().unwrap(), 1).write;
        request.changes = vec![Mutation::Create(node(name).into())];
        engine.submit(1, Caller::NodeInvite(1), request)?;
    }
    let mut member = node("coflip-prod");
    member.unredacted.id = 2;
    member.unredacted.status = NodeLifecycleStatus::MemberActive;
    member.unredacted.operator.enrolled_time = Some(1);
    engine.submit(
        1,
        SESSION.caller,
        user(Mutation::Update {
            entity: member.into(),
            version: 2,
        }),
    )?;
    Ok(())
}

fn go_certificate(
    ca: &runtime::pki::Authority,
    name: &str,
    key: &Credential,
    expired: bool,
) -> Vec<u8> {
    use rcgen::{CertificateParams, DnType, Issuer, KeyPair, date_time_ymd};
    let pair = |pem: &Credential| KeyPair::from_pem(std::str::from_utf8(&pem.0).unwrap()).unwrap();
    let mut params = CertificateParams::default();
    params.distinguished_name.push(DnType::CommonName, name);
    (params.not_before, params.not_after) = if expired {
        (date_time_ymd(1969, 11, 1), date_time_ymd(1969, 12, 1))
    } else {
        (date_time_ymd(1970, 1, 1), date_time_ymd(2100, 1, 1))
    };
    params.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
    let ca_pem = std::str::from_utf8(&ca.certificate).unwrap();
    let issuer = Issuer::from_ca_cert_pem(ca_pem, pair(&ca.key)).unwrap();
    params
        .signed_by(&pair(key), &issuer)
        .unwrap()
        .pem()
        .into_bytes()
}

#[test]
fn a_member_of_a_go_cluster_exchanges_its_certificate_once() -> Result<()> {
    let dir = directory("go-certificate")?;
    let mut host = host_with(Master::generate(PositiveU32(1), CustodySuite::Tdh2a).unwrap());
    host.settings = Some(cluster::settings(":9443", false, false));
    host.seed = Some(go_members);
    let authority = host.authority.clone();
    let (mut runtime, worker) = start(&dir, host, true)?;
    let ca = authority.get().unwrap();
    let app = runtime.application(0);
    let alice = admin(app, A)?;
    let fingerprint = pin(app, alice)?;
    let c = app.connect(A)?;
    let machine = Secondary::generate().unwrap();
    let renew = |app: &mut Application, tenant, certificate: Vec<u8>| {
        let peer = app.connect_node(tenant, certificate)?;
        app_request(app, peer, 9, Exchange::RenewCertificate)
    };
    let old = go_certificate(ca, "coflip-prod", &machine.key, false);
    let other = runtime::pki::Authority::generate("opendeploy-cluster", 0).unwrap();
    for refused in [
        go_certificate(ca, "nobody", &machine.key, false),
        go_certificate(ca, "waiting", &machine.key, false),
        go_certificate(ca, "coflip-prod", &machine.key, true),
        go_certificate(&other, "coflip-prod", &machine.key, false),
    ] {
        assert!(matches!(renew(app, A, refused), Err(Error::Denied)));
    }
    assert!(matches!(renew(app, B, old.clone()), Err(Error::Denied)));

    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let taken = Secondary::generate().unwrap();
    let mut held = enroll(app, c, submit(&taken, 2))?;
    assert_eq!(held.unredacted.id, 4);
    held.unredacted.status = NodeLifecycleStatus::MemberActive;
    held.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &held, 2)?;
    assert!(matches!(
        renew(app, A, go_certificate(ca, "coflip-prod", &taken.key, false)),
        Err(Error::Law(&engine::law::NODE_NODE_IDENTIFIER))
    ));
    assert!(matches!(poll(app, c, &machine)?, Status::Unknown));

    let Reply::RenewedCertificate(exchanged) = renew(app, A, old.clone())? else {
        panic!()
    };
    assert!(machine.accepts(fingerprint, &exchanged, 0));
    assert!(matches!(renew(app, A, old), Err(Error::Denied)));
    let Status::Accepted {
        node_id, node_name, ..
    } = poll(app, c, &machine)?
    else {
        panic!()
    };
    assert_eq!((node_id, node_name), (2, "coflip-prod".to_string()));
    let Reply::RenewedCertificate(renewed) = renew(app, A, exchanged.certificate_pem.clone())?
    else {
        panic!()
    };
    assert!(machine.accepts(fingerprint, &renewed, 0));
    runtime.shutdown()?;
    worker.join().unwrap();

    let e = Engine::open(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?;
    let row = e.latest::<Node>(2)?.unwrap();
    let authorship = row.metadata.authorship;
    assert_eq!(
        (authorship.author_kind, authorship.author),
        (AuthorKind::Node, 1)
    );
    let mut adopted = node("coflip-prod");
    adopted.unredacted.id = 2;
    adopted.unredacted.status = NodeLifecycleStatus::MemberActive;
    adopted.unredacted.operator.enrolled_time = Some(1);
    adopted.unredacted.reported.identifier = machine.identifier.clone();
    assert_eq!(row.value, Some(adopted));
    e.close()?;
    Ok(())
}

#[test]
fn only_valid_requests_consume_invites_and_decisions_survive_lost_replies() -> Result<()> {
    let dir = directory("enrollment-refusals")?;
    let host = host_with(
        Master::generate(
            PositiveU32(1),
            datamodel::entities::core::CustodySuite::Tdh2a,
        )
        .unwrap(),
    );
    let clock = host.time.clone();
    let (mut runtime, worker) = start(&dir, host, true)?;
    let app = runtime.application(0);
    let alice = admin(app, A)?;
    let c = app.connect(A)?;
    let mut link = invite();
    link.unredacted.max_uses = Some(PositiveU32(1));
    write(
        app,
        alice,
        Mutation::Create(link.clone().into()),
        submission::ENTITY_WRITES,
    )?;
    let machine = Secondary::generate().unwrap();
    let other = Secondary::generate().unwrap();
    let request = || submit(&machine, 1);
    let mut bad = request();
    bad.cluster_protocol_version += 1;
    assert!(matches!(
        enroll(app, c, bad),
        Err(Error::Request("cluster protocol mismatch"))
    ));
    let mut bad = request();
    bad.invite = Credential(b"n_1.incorrect".to_vec());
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
    bad.certificate_request.clone_from(&other.request);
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
    let c = app.connect(A)?;
    assert!(matches!(poll(app, c, &machine)?, Status::Pending));
    assert!(matches!(
        enroll(app, c, submit(&other, 1)),
        Err(Error::Rule(engine::Rule::NodeEnrollmentInviteClosed))
    ));
    let mut rejected = node(&machine.identifier);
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
    revoked.redacted.link_key.clear();
    revoked.unredacted.revoked_at = Some(10);
    write(
        app,
        alice,
        Mutation::Update {
            entity: revoked.into(),
            version: 2,
        },
        submission::VIEWED_UPDATES,
    )?;
    assert!(matches!(
        enroll(app, c, submit(&other, 3)),
        Err(Error::Rule(engine::Rule::NodeEnrollmentInviteClosed))
    ));
    assert!(matches!(poll(app, c, &other)?, Status::Unknown));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_locked_vault_keeps_the_approval_but_cannot_sign() -> Result<()> {
    let dir = directory("enrollment-locked")?;
    let host = host_with(
        Master::generate(
            PositiveU32(1),
            datamodel::entities::core::CustodySuite::Tdh2a,
        )
        .unwrap(),
    );
    let (mut runtime, worker) = start(&dir, host, true)?;
    let app = runtime.application(0);
    let alice = admin(app, A)?;
    let c = app.connect(A)?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let machine = Secondary::generate().unwrap();
    let mut member = enroll(app, c, submit(&machine, 1))?;
    member.unredacted.status = NodeLifecycleStatus::MemberActive;
    member.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &member, 2)?;
    let Status::Accepted { certificate, .. } = poll(app, c, &machine)? else {
        panic!()
    };
    runtime.shutdown()?;
    worker.join().unwrap();
    let (mut runtime, worker) = start(&dir, TestHost::default(), false)?;
    let app = runtime.application(0);
    let alice = admin(app, A)?;
    let c = app.connect(A)?;
    let peer = app.connect_node(A, certificate.certificate_pem)?;
    assert!(matches!(pin(app, alice), Err(Error::Unavailable)));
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
fn failed_bootstrap_leaves_no_partial_identity() -> Result<()> {
    let dir = directory("cluster-bootstrap")?;
    let mut e = Engine::create(dir.0.join("one"), PageSize::new(16384).unwrap())?;
    e.start_primary(1, 1, 0)?;
    let host = host_with(
        Master::generate(
            PositiveU32(1),
            datamodel::entities::core::CustodySuite::Tdh2a,
        )
        .unwrap(),
    );
    assert!(matches!(
        enrollment::load(&e, A, &host),
        Err(Error::Unavailable)
    ));
    let result = e.bootstrap_cluster(1, primary(), true, |slot, id| {
        if matches!(slot, Slot::WorkloadCaKey) {
            return Err(Error::Unavailable);
        }
        host.seal(A, id, b"secret")
    });
    assert!(matches!(result, Err(Error::Unavailable)));
    assert!(!e.has_pending_writes());
    assert!(e.indexes().entities.versions.is_empty());
    enrollment::bootstrap(&mut e, A, &host, primary())?;
    assert!(e.has_pending_writes());
    assert!(matches!(
        enrollment::load(&e, A, &host),
        Err(Error::Unavailable)
    ));
    e.discard();
    assert!(e.indexes().laws.files.vault.is_empty());
    Ok(())
}

#[test]
fn expired_primary_can_renew_without_changing_the_ca_or_either_key() -> Result<()> {
    let dir = directory("cluster-primary-expiry")?;
    let (log, worker) = Log::open(&dir.0, 1 << 20)?.start(1 << 16)?;
    let mut committer = Committer::new(log);
    let engine = Engine::create(dir.0.join("primary.mat"), PageSize::new(16384).unwrap())?;
    committer.attach(A, engine, |_, _| unreachable!())?;
    let host = host_with(
        Master::generate(
            PositiveU32(1),
            datamodel::entities::core::CustodySuite::Tdh2a,
        )
        .unwrap(),
    );
    committer.run(
        A,
        |e| {
            e.start_primary(1, 1, 0)?;
            enrollment::bootstrap(e, A, &host, primary())
        },
        |p| host.sign(A, p),
    )?;
    committer.wait()?.unwrap();
    let load = |c: &Committer<()>| enrollment::load(c.ready(&A).unwrap(), A, &host);
    let first = load(&committer)?;
    host.time.store(366 * 86_400_000, Ordering::Relaxed);
    assert!(matches!(load(&committer), Err(Error::Unavailable)));
    committer.run(
        A,
        |e| enrollment::renew_primary(e, A, &host),
        |p| host.sign(A, p),
    )?;
    committer.wait()?.unwrap();
    let renewed = load(&committer)?;
    assert_ne!(first.primary_certificate, renewed.primary_certificate);
    assert_eq!(first.ca.certificate, renewed.ca.certificate);
    assert_eq!(first.ca.key.digest(), renewed.ca.key.digest());
    assert_eq!(first.primary_key.digest(), renewed.primary_key.digest());
    committer.detach(&A).close()?;
    drop(committer);
    worker.join().unwrap();
    Ok(())
}
