use super::*;
use auth::vault::replication::ReplicaMachine;
use datamodel::{
    Record,
    protocols::{
        BatchFormat, CustodialRelease, CustodyKeyContext, ReleaseContext, ReleasePurpose,
        ReplayBatch, Requester, ShareRole, messages::Connect,
    },
};
use engine::{
    control,
    replica::{Replication, Standby},
};
use runtime::replication::{Inventory, supply};
use std::sync::mpsc;

fn decision(statement: ControlStatement, signer: &ReplicaMachine, root: bool) -> ControlRecord {
    let signature = signer.sign(&statement.digest());
    let signer = if root {
        ControlSignatureSigner::ControlRootSigner(ControlRootSigner {})
    } else {
        ControlSignatureSigner::ControlAuthoritySigner(ControlAuthoritySigner {
            authority_id: PositiveU64(1),
        })
    };
    ControlRecord {
        id: 0,
        statement,
        signatures: vec![ControlSignature { signer, signature }],
    }
}
fn machine() -> ReplicaMachine {
    ReplicaMachine::from_machine(Credential::generate().unwrap())
}
fn operation(m: Mutation) -> Operation {
    Operation {
        header: user_header(submission::ENTITY_WRITES),
        changes: vec![m],
        signature: None,
    }
}
fn secret(
    engine: &mut Engine,
    master: &Master,
    context: &CustodyKeyContext,
    name: &str,
) -> Result<u64> {
    let mut op = operation(Mutation::Create(
        Secret::from(LogicalSecret {
            id: 0,
            key: FileName(name.into()),
            space_id: Some(SpaceNumber(1)),
            directory_id: None,
            sealed: None,
            value: None,
        })
        .into(),
    ));
    op.header.operation_id = submission::SECRET_VALUE;
    let parts = custody::encrypt(
        context.clone(),
        op.custody_origin().unwrap(),
        name.as_bytes(),
    )
    .unwrap();
    Ok(
        engine.submit_protected(12, SESSION.caller, op, SpaceNumber(1), |id| {
            master.protect(id, &parts).ok_or(Error::Denied)
        })?[0]
            .entity_id,
    )
}

fn run(suite: CustodySuite) -> Result<()> {
    let a = tempfile::tempdir()?;
    let b = tempfile::tempdir()?;
    let (alog, at) = Log::open(a.path(), 1 << 20)?.start(1 << 16)?;
    let (blog, bt) = Log::open(b.path(), 1 << 20)?.start(1 << 16)?;
    let page = PageSize::new(16384).unwrap();
    let path = b.path().join("standby.mat");
    let leader = Master::generate(PositiveU32(1), suite).unwrap();
    let controller = machine();
    let founder = machine();
    let standby_key = Credential::generate().unwrap();
    let standby_machine = || ReplicaMachine::from_machine(Credential(standby_key.0.clone()));
    let genesis = ControlStatement {
        sequence: PositiveU64(1),
        parent: ControlStatementParent::ControlGenesis(ControlGenesis {
            nonce: [8; 32],
            root_commitment: [0; 32],
        }),
        leader: ControlMember {
            node_id: 1,
            signing_public_key: leader.signing_public_key(),
        },
        standbys: vec![],
        policy: ControlPolicy {
            write_trust: WriteTrust::TrustedPrimary,
            root_signing_public_key: founder.public_key(),
            authorities: vec![ControlAuthority {
                id: PositiveU64(1),
                signing_public_key: controller.public_key(),
                promote: true,
                manage_standbys: true,
            }],
            promotion_quorum: None,
        },
    };
    let id = genesis.digest();
    let (root, _) = leader.wrap(id, 1).unwrap();
    let mut writer = Committer::new(alog.clone());
    writer.attach(
        id,
        Engine::create(a.path().join("primary.mat"), page)?,
        |_, _| unreachable!(),
    )?;
    let sign = |p: &Proposal| {
        Ok(NonEmptyBytes(
            leader.signer().sign(&p.seal_digest(&id)).as_ref().to_vec(),
        ))
    };
    let mut primary = primary();
    primary.unredacted.signing_public_key = leader.signing_public_key();
    writer.run(
        id,
        |e| {
            e.start_primary(1, 1, 0)?;
            e.apply_control(
                0,
                &id,
                decision(genesis.clone(), &founder, true),
                vec![primary.clone()],
            )?;
            let mut access = initial_access();
            let engine::Entity::AuthzGrant(g) = access.last_mut().unwrap() else {
                unreachable!()
            };
            g.grant = AuthzGrantGrant::AuthzRules(AuthzRules {
                rules: access_rules(true),
            });
            access.push(root.root.clone().into());
            for (i, mut s) in root.slots.into_iter().enumerate() {
                s.unredacted.id = i as u64 + 1;
                access.push(s.into());
            }
            e.bootstrap_access(0, access)?;
            let mut cfg = cluster::settings(":9443", false, false);
            cfg.unredacted.custody_suite = suite;
            e.provision_settings(0, cfg)?;
            e.bootstrap_cluster(0, primary.clone(), false, |_, id| {
                leader
                    .seal(id, b"cluster material")
                    .ok_or(Error::Unavailable)
            })?;
            e.install_machine_slots(0, leader.machine_slots(id, 1).unwrap())?;
            e.submit(
                1,
                SESSION.caller,
                operation(Mutation::Create(invite().into())),
            )?;
            let enroll = submit(&Secondary::generate().unwrap(), 1);
            e.submit(1, Caller::NodeInvite(1), enroll.write)?;
            Ok(())
        },
        sign,
    )?;
    let first = writer.wait()?.unwrap().block;
    assert_eq!(
        first.core.as_ref().unwrap().events[0].header.author_kind,
        AuthorKind::RootKey
    );
    let mut worker = writer
        .ready(&id)
        .unwrap()
        .latest::<Node>(2)?
        .unwrap()
        .value
        .unwrap();
    worker.unredacted.status = NodeLifecycleStatus::MemberActive;
    worker.unredacted.operator.name = Label("worker".into());
    worker.unredacted.operator.enrolled_time = Some(2);
    writer.run(
        id,
        |e| {
            e.submit(
                2,
                SESSION.caller,
                operation(Mutation::Update {
                    entity: worker.into(),
                    version: 2,
                }),
            )?;
            e.submit(2, SESSION.caller, create_space("payments"))?;
            e.submit(
                2,
                SESSION.caller,
                operation(Mutation::Create(allow_nodes().into())),
            )?;
            let mut deploy = deployment();
            let SchedulingPlacement::DedicatedNodesScheduling(p) =
                &mut deploy.unredacted.scheduling.placement;
            p.nodes = vec![2];
            e.submit(
                2,
                SESSION.caller,
                operation(Mutation::Create(deploy.into())),
            )?;
            Ok(())
        },
        sign,
    )?;
    let second = writer.wait()?.unwrap().block;
    let e = writer.ready(&id).unwrap();
    let assignment = e.assignment(2)?.unwrap().id;
    let pending = e
        .records::<CustodialKey>()?
        .into_iter()
        .find(|k| k.space_id == Some(SpaceNumber(1)))
        .unwrap();
    let (share, mut offer) = custody::mint_offer(
        CustodyKeyContext {
            key: pending,
            suite,
            cluster: id,
        },
        &root.root,
        1,
        1,
        assignment,
    )
    .unwrap();
    offer.signature = Some(NonEmptyBytes(
        leader
            .signer()
            .sign(&offer.terms.digest())
            .as_ref()
            .to_vec(),
    ));
    let (holder, context, confirmed) = auth::vault::accept_mint(
        &offer,
        &root.root,
        2,
        3,
        &auth::vault::node_signer(&Credential(vec![1; 32])),
    )
    .unwrap();
    let evidence = confirmed.evidence().unwrap();
    let (_, pair) =
        custody::confirm_mint(&offer, share.as_ref(), assignment, &evidence.confirmation())
            .unwrap();
    let recovery = auth::vault::mint_recovery(
        &offer,
        &root.root,
        &context,
        confirmed.recovery,
        pair.as_ref(),
        share.as_ref(),
    )
    .unwrap();
    if let Some(p) = share {
        leader.keep(p)?;
    }
    writer.run(
        id,
        |e| {
            e.acquire_custody(
                3,
                2,
                assignment,
                context.key.clone(),
                Some((recovery, confirmed.write)),
                pair,
            )?;
            Ok(())
        },
        sign,
    )?;
    let third = writer.wait()?.unwrap().block;
    let mut destination = primary;
    destination.unredacted.id = 3;
    destination.unredacted.operator.name = Label("standby".into());
    destination.unredacted.capabilities = NodeCapabilities::of(false);
    destination.unredacted.reported.identifier = "replica".into();
    destination.unredacted.signing_public_key = standby_machine().public_key();
    let mut add = genesis.clone();
    add.sequence.0 = 2;
    add.parent = ControlStatementParent::ControlSuccessor(ControlSuccessor {
        previous_hash: id,
        resume_from: writer.ready(&id).unwrap().block_reference().unwrap(),
    });
    add.standbys.push(ControlMember {
        node_id: 3,
        signing_public_key: destination.unredacted.signing_public_key.clone(),
    });
    let mut unauthorized = add.clone();
    unauthorized.policy.authorities.clear();
    assert!(
        control::verify_record(
            &id,
            Some(&genesis),
            &decision(unauthorized, &controller, false)
        )
        .is_err()
    );
    writer.run(
        id,
        |e| e.apply_control(4, &id, decision(add, &controller, false), vec![destination]),
        sign,
    )?;
    let fourth = writer.wait()?.unwrap().block;
    let mut bnode = Standby::open(id, 3, Engine::create(&path, page)?, blog.clone())?;
    let mut bad = first.clone();
    bad.seal.signature.push(1);
    assert!(bnode.begin(Arc::new(bad)).is_err());
    assert_eq!(blog.reader.head(&id), 0);
    bnode.receive(Connect::Replay(ReplayBatch {
        first: 1,
        through: 2,
        format: BatchFormat::Plain,
        data: vec![first, second].encoded(),
    }))?;
    drop(bnode);
    let mut bnode = Standby::open(id, 3, Engine::open(&path, page)?, blog.clone())?;
    assert_eq!(bnode.hello("1".into()).full_through.unwrap().block_seq.0, 2);
    let mut altered = third.clone();
    altered.core.as_mut().unwrap().events[0]
        .signature
        .as_mut()
        .unwrap()
        .0[0] ^= 1;
    assert!(bnode.engine().authenticate(&id, &altered).is_err());
    bnode.receive(Connect::Replay(ReplayBatch {
        first: 3,
        through: 4,
        format: BatchFormat::Plain,
        data: vec![third, fourth].encoded(),
    }))?;
    bnode.receive(Connect::CaughtUp(4))?;
    assert!(bnode.engine().assignment(3)?.is_none());
    let mut inventory = Inventory::new(standby_machine(), b.path().join("vault"));
    let mut transferred = 0;
    while let Some(acquisition) = inventory.next(&bnode)? {
        transferred += 1;
        assert!(transferred <= 3);
        let request = acquisition.request.clone();
        let e = writer.ready(&id).unwrap();
        assert!(supply(e, &id, &leader, 2, &request).is_err());
        let transfer = supply(e, &id, &leader, 3, &request)?;
        if let Some(w) = inventory.accept(&bnode, acquisition, transfer, 5)? {
            writer.run(
                id,
                |e| e.install_replica_slot(5, &id, 3, &request, w).map(|_| ()),
                sign,
            )?;
            bnode.receive(Connect::Full(Arc::new(writer.wait()?.unwrap().block)))?;
        }
    }
    assert_eq!(
        transferred,
        if suite == CustodySuite::Tdh2a { 3 } else { 2 }
    );
    let report = inventory.report(&bnode, 6)?.unwrap();
    writer.run(
        id,
        |e| {
            e.submit(
                6,
                Caller::Node(3),
                Operation {
                    header: EventHeader {
                        author_kind: AuthorKind::Node,
                        author: 3,
                        session: None,
                        author_time: 6,
                        operation_id: submission::NODE_REPORT,
                    },
                    signature: report.signature,
                    changes: report
                        .mutations
                        .into_iter()
                        .map(Mutation::try_from)
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                },
            )?;
            Ok(())
        },
        sign,
    )?;
    bnode.receive(Connect::Full(Arc::new(writer.wait()?.unwrap().block)))?;
    let stale = bnode.proposal()?;
    let (tx, rx) = mpsc::channel();
    writer.require_replica(
        id,
        Replication {
            node: 3,
            sender: tx,
        },
    )?;
    writer.run(
        id,
        |e| secret(e, &leader, &context, "before").map(|_| ()),
        sign,
    )?;
    let request = loop {
        assert!(writer.try_accept()?.is_none());
        if let Ok(r) = rx.try_recv() {
            break r;
        }
        thread::park_timeout(Duration::from_millis(5));
    };
    assert!(writer.ready(&id).is_none());
    request.persist(&mut bnode, |d| standby_machine().sign(d));
    let done = writer.wait()?.unwrap();
    assert_eq!(writer.ready(&id).unwrap().head(), bnode.engine().head());
    assert!(
        writer
            .retire(id, &decision(stale.statement, &controller, false))
            .is_err()
    );
    let proposal = bnode.proposal()?;
    control::verify_proposal(
        &id,
        &bnode.engine().control()?.unwrap().statement,
        &proposal,
    )?;
    let signed = decision(proposal.statement, &controller, false);
    let mut invalid = signed.clone();
    invalid.signatures[0].signature.0[0] ^= 1;
    assert!(writer.retire(id, &invalid).is_err());
    let source = writer.retire(id, &signed)?;
    assert!(writer.attach(id, source, |_, _| Ok(())).is_err());
    drop((writer, alog, leader, inventory));
    at.join().unwrap();
    let inventory = Inventory::new(standby_machine(), b.path().join("vault"));
    let (e, master) = inventory.promote(bnode, signed, 13)?;
    let mut writer = Committer::new(blog.clone());
    writer.attach(id, e, |_, _| Ok(()))?;
    let sign = |p: &Proposal| {
        Ok(NonEmptyBytes(
            master.signer().sign(&p.seal_digest(&id)).as_ref().to_vec(),
        ))
    };
    let promoted = datamodel::block::Block::decode(
        blog.reader.get(id, done.block.block_seq.0 + 1)?.payload(),
    )?;
    assert_eq!(promoted.epoch, 3);
    assert_eq!(promoted.block_seq.0, done.block.block_seq.0 + 1);
    assert_eq!(
        promoted.core.unwrap().events[0].header.operation_id,
        control::APPLY_CONTROL
    );
    writer.run(
        id,
        |e| {
            e.start_primary(3, 3, 14)?;
            secret(e, &master, &context, "after")?;
            Ok(())
        },
        sign,
    )?;
    writer.wait()?.unwrap();
    let e = writer.ready(&id).unwrap();
    let mut remove = e.control()?.unwrap().statement;
    remove.parent = ControlStatementParent::ControlSuccessor(ControlSuccessor {
        previous_hash: remove.digest(),
        resume_from: e.block_reference().unwrap(),
    });
    remove.sequence.0 += 1;
    remove.standbys.clear();
    writer.run(
        id,
        |e| e.apply_control(15, &id, decision(remove, &controller, false), vec![]),
        sign,
    )?;
    writer.wait()?.unwrap();
    let engine = writer.detach(&id);
    let slots = engine.records::<SecretKeyslot>()?;
    assert!(
        !slots
            .iter()
            .any(|s| matches!(&s.unredacted.recipient,datamodel::partitions::unredacted::SecretKeyslotRecipient::Machine(m) if m.node_id==1))
    );
    assert_eq!(
        slots
            .iter()
            .filter(|s| matches!(&s.unredacted.recipient,datamodel::partitions::unredacted::SecretKeyslotRecipient::Machine(m) if m.node_id==3))
            .count(),
        2
    );
    let pair = engine.custody_pair(context.key.id, assignment)?;
    let source = pair.as_ref().map_or(
        datamodel::protocols::CustodySource::CustodyAssignmentId(assignment),
        |p| datamodel::protocols::CustodySource::CustodianPairId(p.id),
    );
    assert!(master.share(holder.public()).is_none());
    for value in ["before", "after"] {
        let row = engine
            .records::<Secret>()?
            .into_iter()
            .find(|s| s.unredacted.key.0 == value)
            .unwrap();
        let Some(SecretSealed::CustodialSealed(sealed)) = row.redacted.sealed else {
            unreachable!()
        };
        let parts = master
            .unwrap_key(row.unredacted.id, context.clone(), &sealed)
            .unwrap();
        let ctx = ReleaseContext {
            cluster: id,
            requester: Requester::UserSession,
            requester_id: 88,
            reference: SecretRef {
                secret_id: row.unredacted.id,
                version: PositiveU32(1),
            },
            content_hash: custody::content_hash(
                sealed.key_id,
                &sealed.encrypted_value.0,
                sealed.wrap_hash,
            ),
            expires_at: 100,
            observed_core_head: engine.head().unwrap().seal.core.hash,
            purpose: ReleasePurpose::SessionReveal,
            custodial: true,
            issued_at: 15,
        };
        let recipient = custody::Recipient::new().unwrap();
        let request = recipient.request(ctx.clone());
        let custodian = holder
            .contribute(ShareRole::Custodian, source, &request, &parts)
            .unwrap();
        let primary = pair.as_ref().map(|p| {
            master
                .share(p.primary_point)
                .unwrap()
                .contribute(ShareRole::Primary, source, &request, &parts)
                .unwrap()
        });
        assert_eq!(
            recipient
                .decrypt(
                    ctx,
                    CustodialRelease {
                        parts,
                        custodian,
                        primary
                    }
                )
                .unwrap(),
            value.as_bytes()
        );
    }
    let mut replay = Engine::create(b.path().join("verify.mat"), page)?;
    replay.recover_controlled(&blog.reader, id)?;
    assert_eq!(replay.head(), engine.head());
    assert_eq!(replay.records::<Deployment>()?.len(), 1);
    assert_eq!(replay.records::<CustodianContribution>()?.len(), 1);
    drop((writer, blog));
    bt.join().unwrap();
    Ok(())
}

#[test]
fn planned_standard_handover() -> Result<()> {
    run(CustodySuite::Standard)
}
#[test]
fn planned_threshold_handover() -> Result<()> {
    run(CustodySuite::Tdh2a)
}

struct SignedHost(auth::vault::Vault);
impl runtime::Host for SignedHost {
    fn managed(&self, _: TenantId) -> bool {
        true
    }
    fn vault(&self, _: TenantId) -> Option<&auth::vault::Vault> {
        Some(&self.0)
    }
    fn sign(&self, id: TenantId, p: &Proposal) -> io::Result<NonEmptyBytes> {
        Ok(NonEmptyBytes(
            self.0
                .current()
                .unwrap()
                .signer()
                .sign(&p.seal_digest(&id))
                .as_ref()
                .to_vec(),
        ))
    }
    fn verify(&self, id: &TenantId, b: &datamodel::block::Block) -> Result<()> {
        control::verify(
            &self.0.current().unwrap().signing_public_key(),
            &control::seal_digest(id, &control::reference(b.epoch, b.block_seq, &b.seal)),
            &NonEmptyBytes(b.seal.signature.clone()),
        )
    }
}

#[test]
fn control_only_standby_bootstraps_over_http2() -> Result<()> {
    use ::client::{ClusterClient, http2};
    use runtime::replication::Follower;
    let a = tempfile::tempdir()?;
    let b = tempfile::tempdir()?;
    let (alog, at) = Log::open(a.path(), 1 << 20)?.start(1 << 16)?;
    let (blog, bt) = Log::open(b.path(), 1 << 20)?.start(1 << 16)?;
    let page = PageSize::new(16384).unwrap();
    let suite = CustodySuite::Standard;
    let leader = Master::generate(PositiveU32(1), suite).unwrap();
    let founder = machine();
    let destination = machine();
    let machine = Secondary::generate().unwrap();
    let statement = ControlStatement {
        sequence: PositiveU64(1),
        parent: ControlStatementParent::ControlGenesis(ControlGenesis {
            nonce: [9; 32],
            root_commitment: [0; 32],
        }),
        leader: ControlMember {
            node_id: 7,
            signing_public_key: leader.signing_public_key(),
        },
        standbys: vec![ControlMember {
            node_id: 8,
            signing_public_key: destination.public_key(),
        }],
        policy: ControlPolicy {
            write_trust: datamodel::entities::core::WriteTrust::VerifiedWrites,
            root_signing_public_key: founder.public_key(),
            authorities: vec![],
            promotion_quorum: None,
        },
    };
    let id = statement.digest();
    let mut primary = primary();
    primary.unredacted.id = 7;
    primary.unredacted.capabilities = NodeCapabilities::of(false);
    primary.unredacted.signing_public_key = leader.signing_public_key();
    let mut replica = primary.clone();
    replica.unredacted.id = 8;
    replica.unredacted.operator.name = Label("standby".into());
    replica.unredacted.signing_public_key = destination.public_key();
    replica.unredacted.reported.identifier = machine.identifier.clone();
    let host = SignedHost(Default::default());
    host.0.unlock(leader);
    let now = host.now();
    let mut writer = Committer::new(alog.clone());
    writer.attach(
        id,
        Engine::create(a.path().join("leader.mat"), page)?,
        |_, _| unreachable!(),
    )?;
    writer.run(
        id,
        |e| {
            e.start_primary(7, 1, now)?;
            e.apply_control(
                now,
                &id,
                decision(statement, &founder, true),
                vec![primary.clone(), replica],
            )?;
            let mut cfg = cluster::settings(":9443", false, false);
            cfg.unredacted.custody_suite = suite;
            e.provision_settings(now, cfg)?;
            enrollment::bootstrap(e, id, &host, primary)?;
            e.install_machine_slots(now, host.0.current().unwrap().machine_slots(id, 7).unwrap())?;
            Ok(())
        },
        |p| host.sign(id, p),
    )?;
    let genesis = writer.wait()?.unwrap().block;
    writer.detach(&id).close()?;
    drop(writer);
    let engine = Engine::open(a.path().join("leader.mat"), page)?;
    let directory = Arc::new(edge::cluster::Directory::default());
    directory.refresh(id, &engine, None, &host)?;
    let cert = enrollment::load(&engine, id, &host)?
        .ca
        .issue(
            &runtime::pki::NodeKey::from_request(&machine.request).unwrap(),
            now,
        )
        .unwrap();
    let config = TenantConfig {
        id,
        engine,
        primary: Primary { node: 7, epoch: 1 },
    };
    let mut host = Some(host);
    let runtime = Runtime::start(
        alog,
        1.try_into().unwrap(),
        vec![vec![config]],
        4.try_into().unwrap(),
        || host.take().unwrap(),
    )?;
    let names = Arc::new(edge::names::Names::default());
    names.set_default(Some(id));
    let gateway = runtime.gateway();
    let standby = Standby::open(id, 8, Engine::create(b.path().join("b.mat"), page)?, blog)?;
    let inventory = Inventory::new(destination, b.path().join("keys"));
    runtime.io_handle().block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let serve = tokio::spawn(edge::cluster::serve(listener, names, directory, gateway));
        let tls = http2::identity(&cert.ca_pem, &cert.certificate_pem, &machine.key.0).unwrap();
        let mut sender = cluster::dial(addr, "primary", tls).await.unwrap();
        let (client, driver) = ClusterClient::pair();
        let tunnel = tokio::spawn(
            http2::tunnel(&mut sender, "/tunnel", driver, |_| {})
                .await
                .unwrap(),
        );
        tokio::time::timeout(Duration::from_secs(10), async {
            let mut standby = standby;
            standby.receive(Connect::Full(Arc::new(genesis))).unwrap();
            let mut bad = standby.hello("1".into());
            // An opt-in cannot downgrade a standby or skip its full cursor.
            bad.entities = true;
            bad.full_through.as_mut().unwrap().reported_head_hash[0] ^= 1;
            let mut invalid = client.connect(bad).unwrap();
            let Connect::Rebase(chain) = invalid.next().await.unwrap() else {
                panic!("expected signed rebase evidence")
            };
            assert_eq!(chain.len(), 1);
            control::verify_record(&id, None, &chain[0]).unwrap();
            let f = Follower::connect(&client, standby, inventory, "1".into())
                .await
                .unwrap();
            // A fresh signature must postdate the materialised checkpoint.
            // Use the time of the request, not the genesis block time.
            let authored = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;
            let f = f.reconcile(&client, authored).await.unwrap();
            let e = f.standby.engine();
            assert_eq!(
                e.latest::<Node>(8)
                    .unwrap()
                    .unwrap()
                    .value
                    .unwrap()
                    .redacted
                    .reported
                    .key_material
                    .unwrap()
                    .machine_slots
                    .len(),
                2
            );
            assert!(e.assignment(8).unwrap().is_none());
            // The live host processes a signed policy change and fences
            // the old writer only after the follower has observed it.
            let mut change = e.control().unwrap().unwrap().statement;
            let controller = self::machine();
            change.parent = ControlStatementParent::ControlSuccessor(ControlSuccessor {
                previous_hash: change.digest(),
                resume_from: e.block_reference().unwrap(),
            });
            change.sequence.0 += 1;
            change.policy.authorities.push(ControlAuthority {
                id: PositiveU64(1),
                signing_public_key: controller.public_key(),
                manage_standbys: false,
                promote: true,
            });
            runtime
                .apply_control(id, decision(change, &founder, true), vec![])
                .await
                .unwrap();
            let f = f.advance().await.unwrap();
            let proposal = f.standby.proposal().unwrap();
            let signed = decision(proposal.statement, &controller, false);
            let old = runtime.retire(id, signed.clone()).await.unwrap();
            assert_eq!(old.head(), f.standby.engine().head());
            old.close().unwrap();
            let (new, master) = f.inventory.promote(f.standby, signed, now + 1).unwrap();
            let leader = new.control().unwrap().unwrap().statement.leader;
            assert_eq!(leader.node_id, 8);
            assert_eq!(leader.signing_public_key, master.signing_public_key());
        })
        .await
        .unwrap();
        tunnel.abort();
        serve.abort();
    });
    runtime.shutdown()?;
    at.join().unwrap();
    bt.join().unwrap();
    Ok(())
}
