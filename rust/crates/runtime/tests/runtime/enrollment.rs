use super::*;
use datamodel::{operation_id::client, wire::CoreStateLeafValue};
use runtime::{
    Application,
    enrollment::{self, CertificateRequest, Enrollment, PROTOCOL_VERSION, Status},
    pki::Secondary,
    vault::Master,
};

fn node(identifier: &str) -> Node {
    Node {
        id: 0,
        status: NodeLifecycleStatus::EnrollmentRequested,
        operator: NodeOperator {
            name: Label(identifier.into()),
            roles: vec![NodeRole::Secondary],
            enrolled_time: None,
        },
        reported: NodeReported {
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
            agent: Some(RunningRelease {
                version: NonEmptyString("1".into()),
                sha256: [1; 32],
            }),
        },
        invite: Some(1),
        software: None,
        profile: None,
    }
}

fn primary() -> Node {
    let mut n = node("primary");
    n.id = 1;
    n.invite = None;
    n.status = NodeLifecycleStatus::MemberNormal;
    n.operator.roles = vec![NodeRole::Primary];
    n.operator.enrolled_time = Some(0);
    n
}

fn invite() -> NodeInvite {
    NodeInvite {
        id: 0,
        label: "workers".into(),
        link_key: "x".repeat(32),
        uses: 0,
        max_uses: Some(PositiveU32(2)),
        revoked_at: None,
        expires_at: None,
    }
}

fn submit(machine: &Secondary, invite: u64) -> Enrollment {
    let mut n = node(&machine.identifier);
    n.invite = Some(invite);
    Enrollment {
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
    assert_eq!(change.path, [1, 2, row.value.id]);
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
                            session.expires_at = i64::MAX;
                        }
                    }
                    let engine::Entity::AuthzGrant(grant) = access.last_mut().unwrap() else {
                        panic!()
                    };
                    let AuthzGrantGrant::AuthzRule(rule) = &mut grant.grant else {
                        panic!()
                    };
                    rule.selector
                        .entity_types
                        .exact_entity_types
                        .as_mut()
                        .unwrap()
                        .extend([
                            AuthzEntityKind::Node,
                            AuthzEntityKind::ServiceAccount,
                            AuthzEntityKind::PlainValue,
                        ]);
                    rule.selector
                        .permissions
                        .exact_verbs
                        .as_mut()
                        .unwrap()
                        .extend([
                            AuthzVerb::Delete,
                            AuthzVerb::ViewLogs,
                            AuthzVerb::UseHostNetwork,
                            AuthzVerb::RunAs,
                        ]);
                    engine.bootstrap_access(0, access)?;
                    if let Some(config) = &host.settings {
                        engine.provision_settings(0, config.clone())?;
                    }
                    enrollment::bootstrap(engine, id, &host, primary())
                },
                |p| host.sign(id, p),
            )?;
            committer.wait()?.unwrap();
            let mut e = committer.detach(&id);
            assert!(enrollment::load(&e, id, &host)?.valid(host.time.load(Ordering::Relaxed)));
            for secret_id in 1..=6 {
                let s = e.latest::<Secret>(secret_id)?.unwrap().value.unwrap();
                assert!(s.value.is_none() && s.sealed.is_some());
            }
            assert!(matches!(
                enrollment::bootstrap(&mut e, id, &host, primary()),
                Err(Error::Invalid(_))
            ));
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
    let master = Master::generate(PositiveU32(1)).unwrap();
    let (root, code) = master.wrap().unwrap();
    let (mut runtime, worker) = start(&dir, host_with(master), true)?;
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
                Exchange::RevealSecret(SecretRef {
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
    assert_eq!(pending.id, 2);
    assert!(matches!(poll(app, c, &machine)?, Status::Pending));
    assert!(enroll(app, c, submit(&machine, 1)).is_err());
    runtime.shutdown()?;
    worker.join().unwrap();

    let e = Engine::open(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?;
    let observed = e
        .latest::<datamodel::entities::reported::NodeObservedStatus>(pending.id)?
        .unwrap();
    assert_eq!(
        observed.metadata.acceptance.block_seq,
        e.latest::<Node>(pending.id)?
            .unwrap()
            .metadata
            .acceptance
            .block_seq
    );
    assert_eq!(observed.value.unwrap().remote_address, "192.0.2.8");
    e.close()?;
    fs::remove_file(dir.0.join("1.mat"))?;
    let host = host_with(Master::recover(&root, &code).unwrap());
    let clock = host.time.clone();
    let (mut runtime, worker) = start(&dir, host, false)?;
    let app = runtime.application(0);
    let machine = Secondary::from_key(machine.key).unwrap();
    let c = app.connect(A)?;
    assert!(matches!(poll(app, c, &machine)?, Status::Pending));
    let alice = admin(app, A)?;
    assert_eq!(pin(app, alice)?, fingerprint);
    pending.status = NodeLifecycleStatus::MemberNormal;
    pending.operator.enrolled_time = Some(1);
    pending.operator.name = Label("worker".into());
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
    assert!(matches!(
        app_request(
            runtime.application(1),
            member,
            1,
            Exchange::FollowProjection
        )?,
        Reply::Projection(_)
    ));
    pending.status = NodeLifecycleStatus::MemberEvicted;
    let app = runtime.application(0);
    update(app, alice, &pending, 3)?;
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
    let host = host_with(Master::generate(PositiveU32(1)).unwrap());
    let clock = host.time.clone();
    let (mut runtime, worker) = start(&dir, host, true)?;
    let app = runtime.application(0);
    let alice = admin(app, A)?;
    let c = app.connect(A)?;
    let mut link = invite();
    link.max_uses = Some(PositiveU32(1));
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
        Err(Error::Invalid("cluster protocol mismatch"))
    ));
    let mut bad = request();
    bad.invite = Credential(b"n_1.incorrect".to_vec());
    assert!(matches!(enroll(app, c, bad), Err(Error::Denied)));
    let mut bad = request();
    bad.write.header.author = 2;
    assert!(matches!(enroll(app, c, bad), Err(Error::Denied)));
    let mut bad = request();
    bad.certificate_request = vec![1, 2, 3];
    assert!(matches!(enroll(app, c, bad), Err(Error::Invalid(_))));
    let mut bad = request();
    bad.certificate_request.clone_from(&other.request);
    assert!(matches!(enroll(app, c, bad), Err(Error::Invalid(_))));
    let mut bad = request();
    bad.write.header.operation_id = submission::ENTITY_WRITES;
    assert!(matches!(enroll(app, c, bad), Err(Error::Invalid(_))));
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
        Err(Error::Invalid("invite closed"))
    ));
    let mut rejected = node(&machine.identifier);
    rejected.id = 2;
    rejected.status = NodeLifecycleStatus::EnrollmentCancelled;
    update(app, alice, &rejected, 2)?;
    assert!(matches!(poll(app, c, &machine)?, Status::Rejected));
    assert!(matches!(
        enroll(app, c, submit(&other, 1)),
        Err(Error::Invalid("invite closed"))
    ));

    link.expires_at = Some(10);
    write(
        app,
        alice,
        Mutation::Create(link.clone().into()),
        submission::ENTITY_WRITES,
    )?;
    clock.store(10, Ordering::Relaxed);
    assert!(matches!(
        enroll(app, c, submit(&other, 2)),
        Err(Error::Invalid("invite closed"))
    ));
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let mut revoked = invite();
    revoked.id = 3;
    revoked.link_key.clear();
    revoked.revoked_at = Some(10);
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
        Err(Error::Invalid("invite closed"))
    ));
    assert!(matches!(poll(app, c, &other)?, Status::Unknown));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_locked_vault_keeps_the_approval_but_cannot_sign() -> Result<()> {
    let dir = directory("enrollment-locked")?;
    let host = host_with(Master::generate(PositiveU32(1)).unwrap());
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
    member.status = NodeLifecycleStatus::MemberNormal;
    member.operator.enrolled_time = Some(1);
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
    let host = host_with(Master::generate(PositiveU32(1)).unwrap());
    assert!(matches!(
        enrollment::load(&e, A, &host),
        Err(Error::Unavailable)
    ));
    let result = e.bootstrap_cluster(1, primary(), |_, id| {
        if id == 6 {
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
    let host = host_with(Master::generate(PositiveU32(1)).unwrap());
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
