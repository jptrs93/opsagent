use super::*;
use auth::vault::RootSigner;
use datamodel::{
    Record,
    control::{ControlPermission, EntityVersion, SignatureRole},
    protocols::{
        BatchFormat, ControlSubmission, CoreCursor, CustodialRelease, CustodialWriteParts,
        CustodyKeyContext, CustodySource, CustodySourceHolder, ProposedWrite, ReleaseContext,
        ReleaseContribution, ReleasePurpose, ReplayBatch, Requester, SessionInfo, SessionKind,
        ShareRole, SubscriptionMode, SubscriptionRequest, messages::ClusterSubscribe,
    },
};
use engine::{
    cluster::EnrollmentState,
    control::ControlInput,
    replica::{Replication, Standby},
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use runtime::replication::{Inventory, supply};
use std::sync::mpsc;

/// One decision on a position, built as an operator builds it and signed
/// with one key: of a signer of the root, or of a principal with a grant.
fn decision(
    position: &control::Verified,
    key: &Arc<Ed25519KeyPair>,
    build: impl FnOnce(&mut ::client::root::Proposal<'_>),
) -> ControlSubmission {
    let mut proposal = ::client::root::Proposal::new(position);
    build(&mut proposal);
    let mut submission = proposal.finish().unwrap();
    ::client::root::sign_decision(position, &mut submission, key).unwrap();
    submission
}

/// The same changes with the signature of a principal as a grantee alone,
/// whatever its grant covers.
fn as_grantee(
    position: &control::Verified,
    mut submission: ControlSubmission,
    principal: u32,
    key: &Arc<Ed25519KeyPair>,
) -> ControlSubmission {
    let changes = &submission.write.changes;
    let head = control::prepare(position, changes).unwrap().control_head;
    let signer = RootSigner::new(principal, key.clone());
    submission.write.signatures = vec![signer.sign_head(&head, SignatureRole::Grantee)];
    submission
}

/// The leader applies a decision as the first write of the block it builds.
fn apply(e: &mut Engine, now: i64, submission: ControlSubmission) -> Result<()> {
    let input = ControlInput {
        nodes: submission.nodes,
        leader: None,
    };
    e.apply_control(now, submission.control_seq.0, submission.write, input)
}

fn authority_key() -> Arc<Ed25519KeyPair> {
    Arc::new(auth::vault::authority_signer(&Credential::generate().unwrap()).unwrap())
}

fn sign_as(seed: &MachineKeys, digest: &[u8; 32]) -> NonEmptyBytes {
    NonEmptyBytes(seed.signer().sign(digest).as_ref().to_vec())
}

fn signature(seed: &MachineKeys, digest: &[u8; 32]) -> [u8; 64] {
    seed.signer().sign(digest).as_ref().try_into().unwrap()
}

/// The node of a principal that a decision makes a standby: control-only,
/// with no ID yet.
fn control_only(mut node: Node, seed: &MachineKeys) -> Node {
    let n = &mut node.unredacted;
    n.id = 0;
    n.operator.name = Label("standby".into());
    n.capabilities = NodeCapabilities::of(false);
    n.reported.tls_key_fingerprint = application::pki::Secondary::of(seed).unwrap().fingerprint;
    n.reported.wg_public_key = seed.wireguard_public_key();
    n.signing_key = seed.signing_key();
    node
}

// Use real signed writes on both sides of the transfer. The same credential,
// read bearer and temporary signing key have to work following promotion.
struct Administrator {
    permanent: Ed25519KeyPair,
    temporary: Ed25519KeyPair,
    session: SessionInfo,
    policy: engine::verifier::AuthorityPolicy,
}

impl Administrator {
    fn new(cluster: TenantId) -> Self {
        Self {
            permanent: Ed25519KeyPair::from_seed_unchecked(&[19; 32]).unwrap(),
            temporary: Ed25519KeyPair::from_seed_unchecked(&[20; 32]).unwrap(),
            session: SessionInfo {
                cluster,
                kind: SessionKind::User,
                session_id: 1,
                principal_id: 1,
                expires_at: 100,
                observed_block: 0,
                write_trust: WriteTrust::VerifiedWrites,
            },
            policy: engine::verifier::AuthorityPolicy {
                tenant: cluster,
                origin: String::new(),
                rp_id: String::new(),
            },
        }
    }

    fn caller(&self) -> Caller {
        Caller::UserSession(self.session.session_id)
    }

    fn signed(
        &self,
        key: &Ed25519KeyPair,
        proposal: ProposedWrite,
        parts: Option<&CustodialWriteParts>,
    ) -> Result<Operation> {
        let event = proposal.signing_event(parts)?;
        let mut proof = auth::authority::unsigned(1);
        let digest =
            proof.challenge(&self.session.cluster, &event, proposal.signing_context_hint)?;
        proof.signature = key.sign(&digest).as_ref().to_vec();
        Ok(Operation {
            signing_context_hint: proposal.signing_context_hint,
            header: event.header,
            signature: Some(NonEmptyBytes(proof.encoded())),
            changes: proposal
                .mutations
                .into_iter()
                .map(engine::Change::try_from)
                .collect::<std::result::Result<_, _>>()?,
        })
    }

    fn admit(
        &self,
        engine: &mut Engine,
        position: &control::Verified,
        root: &RootSigner,
    ) -> Result<()> {
        let mut admin = datamodel::authority::admin_proposal(
            position.control_seq.into(),
            0,
            ProposedWrite::fresh_nonce(),
            "alice".into(),
            vec![9; 32],
            UserKeyMaterial::ExternalSigningKey(ExternalSigningKey {
                public_key: self.permanent.public_key().as_ref().try_into().unwrap(),
            }),
        );
        admin.signing_context_hint = cluster_predecessor(engine, &self.session.cluster);
        auth::authority::sign_root_proposal(
            &self.session.cluster,
            position.control_seq,
            &position.control_head,
            &mut admin,
            root,
        )
        .unwrap();
        engine.admit_admin(0, admin.try_into().unwrap())?;
        let revision = engine::account::Revision {
            user: 1,
            version: 1,
            profile_version: 1,
        };
        let identity = engine.issue_session(0, revision, "handover".into(), [42; 32], 1)?;
        assert_eq!(identity.caller, self.caller());
        let key = UserSigningKey {
            id: 0,
            user_key_id: 1,
            user_id: 1,
            public_key: self.temporary.public_key().as_ref().try_into().unwrap(),
            lifetime: 100,
            status: UserSigningKeyStatus::Active,
        };
        self.authorise(engine, 0, ops::ENABLE_WRITES, Mutation::Create(key.into()))
    }

    fn authorise(
        &self,
        engine: &mut Engine,
        now: i64,
        operation: u32,
        change: Mutation,
    ) -> Result<()> {
        let scope = match &change {
            Mutation::Update {
                entity: engine::Entity::Node(_),
                ..
            } => Some(0),
            Mutation::Create(engine::Entity::SpaceGrant(g)) => Some(g.space_id.0),
            _ => None,
        };
        let mut proposal = self.session.write(operation, now, [change]);
        if let Some(scope) = scope {
            proposal.signing_context_hint = datamodel::authorisation::predecessors(
                &self.session.cluster,
                &std::collections::BTreeMap::from([(
                    scope,
                    engine.pending_authorisation_head(scope).history,
                )]),
            );
        }
        let signed = self.signed(&self.permanent, proposal, None)?;
        engine.credential_write(now, self.caller(), &self.policy, None, signed)?;
        Ok(())
    }

    fn create(
        &self,
        engine: &mut Engine,
        now: i64,
        entity: impl Into<engine::Entity>,
    ) -> Result<()> {
        let proposal =
            self.session
                .write(ops::ENTITY_WRITES, now, [Mutation::Create(entity.into())]);
        engine.submit(
            now,
            self.caller(),
            self.signed(&self.temporary, proposal, None)?,
        )?;
        Ok(())
    }

    fn secret(
        &self,
        engine: &mut Engine,
        node_keys: &NodeKeys,
        context: &CustodyKeyContext,
        name: &str,
        now: i64,
    ) -> Result<()> {
        let value = files::create_secret(Some(SpaceNumber(1)), FileName(name.into()), None);
        let proposal = self.session.write(ops::SECRET_VALUE, now, value);
        let parts = custody::encrypt(
            context.clone(),
            proposal.custody_origin().unwrap(),
            name.as_bytes(),
        )
        .unwrap();
        let signed = self.signed(&self.temporary, proposal, Some(&parts))?;
        engine.submit_protected(
            now,
            self.caller(),
            signed,
            KeyScope::Space(SpaceNumber(1)),
            |id| {
                node_keys
                    .protect(id, engine::custody::FIRST_GUARD_VERSION, &parts)
                    .ok_or(Error::Denied)
            },
        )?;
        Ok(())
    }

    fn check(&self, engine: &Engine) -> Result<()> {
        let record = engine.key_record("alice", self.permanent.public_key().as_ref())?;
        assert_eq!(record.key.id, 1);
        assert_eq!(engine.account(self.caller(), 14)?.user_id, 1);
        Ok(())
    }
}

fn run(suite: CustodySuite) -> Result<()> {
    let a = tempfile::tempdir()?;
    let b = tempfile::tempdir()?;
    let (alog, at) = Log::open(a.path(), 1 << 20)?.start(1 << 16)?;
    let (blog, bt) = Log::open(b.path(), 1 << 20)?.start(1 << 16)?;
    let page = PageSize::new(16384).unwrap();
    let path = b.path().join("standby.mat");
    let leader = NodeKeys::new(MachineKeys::generate().unwrap(), suite);
    let controller = authority_key();
    let keys = root_keys();
    let root = keys.signing.clone();
    let standby_seed = MachineKeys::generate().unwrap();
    let standby_machine = || MachineKeys::from_file(&standby_seed.file().0).unwrap();
    let worker_seed = MachineKeys::generate().unwrap();
    let mut founding = founding_of(8, leader.machine_keys(), false);
    founding.bundle = keys.bundle();
    let genesis = founded(&founding);
    let id = genesis.cluster_id;
    let outgoing = control::leader(&genesis.state).id;
    let root_signer = keys.signer(&genesis.state).unwrap();
    let custody_recipient = control::custody_recipient(&genesis.state).clone();
    let guard = founding_guard(&leader, &id, control::guard_recipient(&genesis.state));
    let first_guard = engine::custody::FIRST_GUARD_VERSION;
    let administrator = Administrator::new(id);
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
    primary.unredacted.signing_key = leader.signing_key();
    primary.unredacted.reported.tls_key_fingerprint =
        application::pki::Secondary::of(leader.machine_keys())
            .unwrap()
            .fingerprint;
    writer.run(
        id,
        |e| {
            e.start_primary(1, 1, 0)?;
            let write = ControlWrite {
                changes: founding.changes(),
                signatures: vec![],
            };
            let input = ControlInput {
                nodes: vec![primary.clone()],
                leader: None,
            };
            e.apply_control(0, 1, write, input)?;
            let template = engine::builtin::cluster_admin();
            let mut access = vec![template.into(), engine::builtin::space_admin().into()];
            access.extend(guard);
            e.bootstrap_access(0, access)?;
            let mut cfg = cluster::settings(":9443", false);
            cfg.unredacted.custody_suite = suite;
            e.provision_settings(0, cfg)?;
            let pending = e.bootstrap_cluster(0)?;
            let scope = runtime::leader::mint(e, id, &leader, &genesis, pending, 0)?;
            e.seal_cluster(0, |_, secret| {
                runtime::leader::seal_with(
                    &leader,
                    first_guard,
                    scope.clone(),
                    secret,
                    b"cluster material",
                )
            })?;
            administrator.admit(e, &genesis, &root_signer)?;
            administrator.create(e, 0, invite())?;
            let issuer = UserSigningKey {
                id: 1,
                user_id: 1,
                user_key_id: 1,
                public_key: administrator
                    .temporary
                    .public_key()
                    .as_ref()
                    .try_into()
                    .unwrap(),
                lifetime: 100,
                status: UserSigningKeyStatus::Active,
            };
            let copy =
                auth::authority::copy_node_link(&id, &administrator.temporary, &issuer, 0, 1)
                    .unwrap();
            use datamodel::authority::CopyKey;
            let key_id = e.register_link_key(0, copy.create.clone().try_into().unwrap())?;
            let fragment = copy.fragment(key_id);
            let CopyKey::Node(mut key) = CopyKey::from_create(&copy.create).unwrap() else {
                unreachable!();
            };
            key.id = key_id;
            let mut request = submit(&worker_seed, 1).write;
            request.changes = vec![Mutation::Create(node_of(&id, &worker_seed, 1).into()).into()];
            let mut event = request.proposal();
            auth::authority::redeem(&id, &CopyKey::Node(key), &fragment, &mut event).unwrap();
            request.signature = event.signature;
            e.submit(1, Caller::NodeInvite(1), request)?;
            Ok(())
        },
        sign,
    )?;
    let first = writer.wait()?.unwrap().block;
    assert_eq!(first.writes[0].header.author_kind, AuthorKind::Root);
    assert_eq!(
        first.writes[0].header.operation_id,
        engine::control::APPLY_CONTROL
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
            administrator.authorise(
                e,
                2,
                ops::ENTITY_WRITES,
                Mutation::Update {
                    entity: worker.into(),
                    version: 2,
                },
            )?;
            administrator.create(
                e,
                2,
                Space {
                    id: SpaceNumber(0),
                    name: Label("payments".into()),
                },
            )?;
            administrator.authorise(e, 2, ops::ENTITY_WRITES, appoint_space_admin(1, 1))?;
            administrator.create(e, 2, source())?;
            administrator.create(e, 2, allow_nodes())?;
            let mut deploy = deployment();
            let SchedulingPlacement::DedicatedNodesScheduling(p) =
                &mut deploy.unredacted.scheduling.placement
            else {
                unreachable!()
            };
            p.nodes = vec![2];
            administrator.create(e, 2, deploy)?;
            Ok(())
        },
        sign,
    )?;
    let second = writer.wait()?.unwrap().block;

    // The root gives the worker a principal with an entitlement, and a
    // controller the grant to manage standbys and to promote.
    let position = writer.ready(&id).unwrap().control().unwrap().clone();
    let (mut custodian, mut grantee) = (0, 0);
    let grants = decision(&position, &root, |p| {
        custodian = p.create_principal(worker_seed.principal_key());
        p.set_entitlement(custodian, all_scopes());
        grantee = p.create_principal(::client::root::principal_key(&controller));
        let permissions = vec![
            ControlPermission::Promote,
            ControlPermission::ManageStandbys,
        ];
        p.set_grant(grantee, permissions);
    });
    writer.run(id, |e| apply(e, 3, grants), sign)?;
    let third = writer.wait()?.unwrap().block;
    let e = writer.ready(&id).unwrap();
    let position = e.control().unwrap().clone();
    assert_eq!(e.bound_node(custodian), Some(2));
    let entitlement = control::entitlement(&position.state, custodian)
        .unwrap()
        .value
        .id;
    let pending = e
        .records::<CustodialKey>()?
        .into_iter()
        .find(|k| k.scope() == KeyScope::Space(SpaceNumber(1)))
        .unwrap();
    let (share, mut offer) = custody::mint_offer(
        CustodyKeyContext {
            key: pending,
            suite,
            cluster: id,
        },
        &custody_recipient,
        outgoing,
        EntityVersion(control::leadership_epoch(&position.state)),
        Holder::Entitlement(entitlement),
    )
    .unwrap();
    offer.signature = signature(leader.machine_keys(), &offer.terms.digest());
    let (holder, context, confirmed) = auth::vault::accept_mint(
        &offer,
        &custody_recipient,
        position.control_head,
        u64::from(custodian),
        4,
        &worker_seed.signer(),
    )
    .unwrap();
    let evidence = confirmed.evidence().unwrap();
    let (_, pair) = custody::confirm_mint(
        &offer,
        share.as_ref(),
        &evidence.confirmation(),
        position.control_head,
    )
    .unwrap();
    let recovery = auth::vault::mint_recovery(
        &offer,
        &custody_recipient,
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
                4,
                2,
                Holder::Entitlement(entitlement),
                context.key.clone(),
                Some((recovery, confirmed.write)),
                pair,
            )?;
            Ok(())
        },
        sign,
    )?;
    let fourth = writer.wait()?.unwrap().block;

    // The grant of the controller covers a standby and no entitlement.
    let ungranted = decision(&position, &root, |p| {
        p.set_entitlement(grantee, all_scopes());
    });
    let ungranted = as_grantee(&position, ungranted, grantee, &controller);
    assert!(matches!(
        writer.run(id, |e| apply(e, 5, ungranted), sign),
        Err(Error::Access(_))
    ));
    let destination = control_only(primary, &standby_machine());
    let mut standby = 0;
    let appointment = decision(&position, &controller, |p| {
        standby = p.create_principal(standby_machine().principal_key());
        p.appoint_standby(standby);
        p.admit(destination);
    });
    assert_eq!(appointment.write.signatures[0].role, SignatureRole::Grantee);
    writer.run(id, |e| apply(e, 5, appointment), sign)?;
    let fifth = writer.wait()?.unwrap().block;
    assert_eq!(writer.ready(&id).unwrap().bound_node(standby), Some(3));
    let mut bnode = Standby::open(id, 3, Engine::create(&path, page)?, blog.clone())?;
    let mut bad = first.clone();
    bad.seal.signature.push(1);
    assert!(bnode.begin(Arc::new(bad)).is_err());
    assert_eq!(blog.reader.head(&id), 0);
    bnode.receive(ClusterSubscribe::Replay(ReplayBatch {
        first: 1,
        through: 3,
        format: BatchFormat::Plain,
        data: vec![first, second, third].encoded(),
    }))?;
    drop(bnode);
    let mut bnode = Standby::open(id, 3, Engine::open(&path, page)?, blog.clone())?;
    assert_eq!(bnode.hello("1".into()).full_through.unwrap().block_seq, 3);
    let mut altered = fourth.clone();
    altered.writes[0].signature.as_mut().unwrap().0[0] ^= 1;
    bnode.engine().authenticate(&id, &fourth)?;
    assert!(bnode.engine().authenticate(&id, &altered).is_err());
    bnode.receive(ClusterSubscribe::Replay(ReplayBatch {
        first: 4,
        through: 5,
        format: BatchFormat::Plain,
        data: vec![fourth, fifth].encoded(),
    }))?;
    bnode.receive(ClusterSubscribe::CaughtUp(5))?;
    let replicated = &bnode.engine().control().unwrap().state;
    assert!(control::standby_assignment(replicated, standby).is_some());
    assert!(control::entitlement(replicated, standby).is_none());
    writer.run(
        id,
        |e| administrator.secret(e, &leader, &context, "original", 6),
        sign,
    )?;
    bnode.receive(ClusterSubscribe::Full(Arc::new(
        writer.wait()?.unwrap().block,
    )))?;

    // A lagging standby takes the guard key and each leader share
    // without copying the leader's identity. Promotion opens the seals.
    let store = b.path().join("vault");
    let held = |standby: &Standby| -> Result<bool> {
        let node_keys = NodeKeys::new(standby_machine(), suite);
        node_keys.attach_store(&store)?;
        Ok(node_keys.holds_guard(&standby.engine().guard_key()?))
    };
    assert!(!held(&bnode)?);
    let mut inventory = Inventory::new(standby_machine(), store.clone());
    let mut transferred = 0;
    while let Some(acquisition) = inventory.next(&bnode)? {
        transferred += 1;
        assert!(transferred <= 4);
        let request = acquisition.request.clone();
        let e = writer.ready(&id).unwrap();
        assert!(supply(e, &leader, 2, &request).is_err());
        if transferred == 1 {
            use datamodel::protocols::KeyRequestMaterial as Item;
            assert_eq!(request.material, Item::GuardKeyId(1));
            assert_eq!(request.principal_id, standby);
            assert!(!held(&bnode)?);
            for material in [Item::GuardKeyId(2), Item::CustodianPairId(9)] {
                let mut forbidden = request.clone();
                forbidden.material = material;
                forbidden.signature = signature(&standby_machine(), &forbidden.digest(&id));
                assert!(matches!(
                    supply(e, &leader, 3, &forbidden),
                    Err(Error::Denied)
                ));
            }
            // The leader answers only on the control head in force, and
            // only what the standby signed.
            let mut stale = request.clone();
            stale.control_head = [9; 32];
            stale.signature = signature(&standby_machine(), &stale.digest(&id));
            assert!(matches!(supply(e, &leader, 3, &stale), Err(Error::Stale)));
            let mut swapped = request.clone();
            swapped.recipient = custody::Receiver::new().unwrap().destination;
            assert!(supply(e, &leader, 3, &swapped).is_err());
            // A transfer for another request is not this one's answer.
            let other = inventory.next(&bnode)?.unwrap();
            let crossed = supply(e, &leader, 3, &other.request)?;
            assert!(matches!(
                inventory.accept(&bnode, acquisition, crossed),
                Err(Error::Denied)
            ));
            assert!(!held(&bnode)?);
            let transfer = supply(e, &leader, 3, &other.request)?;
            inventory.accept(&bnode, other, transfer)?;
            assert!(held(&bnode)?);
            continue;
        }
        let transfer = supply(e, &leader, 3, &request)?;
        inventory.accept(&bnode, acquisition, transfer)?;
    }
    // The guard key and the key of the leader scope, and under the
    // threshold suite the leader share of each of the two pairs.
    assert_eq!(
        transferred,
        if suite == CustodySuite::Tdh2a { 4 } else { 2 }
    );
    let report = inventory.report(&bnode, 7)?.unwrap();
    assert_eq!(
        report.header.operation_id,
        datamodel::operation_id::cluster::REPORT_INVENTORY
    );
    writer.run(
        id,
        |e| {
            e.submit(
                7,
                Caller::ControlPrincipal(standby),
                Operation {
                    signing_context_hint: None,
                    header: report.header.into(),
                    signature: report.signature,
                    changes: report
                        .mutations
                        .into_iter()
                        .map(engine::Change::try_from)
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                },
            )?;
            Ok(())
        },
        sign,
    )?;
    bnode.receive(ClusterSubscribe::Full(Arc::new(
        writer.wait()?.unwrap().block,
    )))?;
    let state = |e: &Engine, node| {
        let node = e.latest::<Node>(node)?.unwrap().value.unwrap();
        e.enrollment_state(&node.unredacted.reported.tls_key_fingerprint)
    };
    assert_eq!(state(bnode.engine(), 1)?, EnrollmentState::Rejected);
    assert!(matches!(
        state(bnode.engine(), 3)?,
        EnrollmentState::Member { id: 3, .. }
    ));
    let behind = bnode.engine().block_reference().unwrap();
    let (tx, rx) = mpsc::channel();
    writer.require_replica(
        id,
        Replication {
            principal_id: standby,
            sender: tx,
        },
    )?;
    writer.run(
        id,
        |e| administrator.secret(e, &leader, &context, "before", 12),
        sign,
    )?;
    let replicate = loop {
        assert!(writer.try_accept()?.is_none());
        if let Ok(r) = rx.try_recv() {
            break r;
        }
        thread::park_timeout(Duration::from_millis(5));
    };
    assert!(writer.ready(&id).is_none());
    replicate.persist(&mut bnode, |d| sign_as(&standby_machine(), d));
    let done = writer.wait()?.unwrap();
    let source = writer.ready(&id).unwrap();
    assert_eq!(source.head(), bnode.engine().head());

    // The standby proposes its promotion from the block it has. The
    // controller signs it alone, and the old leader retires on it.
    let position = source.control().unwrap().clone();
    let superseded = position.control_head;
    let proposal = bnode.proposal()?;
    engine::control::verify_proposal(&position, source.epoch(), &proposal)?;
    let promotion = |resume_from| {
        decision(&position, &controller, |p| {
            p.promote(standby, resume_from).unwrap();
        })
    };
    let stale = promotion(behind);
    assert!(writer.retire(id, 4, &stale.write).is_err());
    let signed = promotion(bnode.engine().block_reference().unwrap());
    assert_eq!(signed.control_seq, proposal.control_seq);
    assert_eq!(signed.write.changes, proposal.changes);
    assert_eq!(signed.write.signatures.len(), 1);
    let own = as_grantee(
        &position,
        signed.clone(),
        standby,
        &Arc::new(standby_machine().signer()),
    );
    assert!(matches!(
        writer.retire(id, 4, &own.write),
        Err(Error::Access(_))
    ));
    let mut invalid = signed.write.clone();
    invalid.signatures[0].signature[0] ^= 1;
    assert!(writer.retire(id, 4, &invalid).is_err());
    assert!(matches!(
        writer.retire(id, 3, &signed.write),
        Err(Error::Stale)
    ));
    inventory.check_promotion(&mut bnode, &signed.write, 13)?;
    let source = writer.retire(id, 4, &signed.write)?;
    assert!(writer.attach(id, source, |_, _| Ok(())).is_err());
    drop((writer, alog, leader, inventory));
    at.join().unwrap();
    let inventory = Inventory::new(standby_machine(), b.path().join("vault"));
    let (e, node_keys) = inventory.promote(bnode, signed.write.clone(), 13)?;
    assert_eq!(node_keys.signing_key(), standby_machine().signing_key());
    let mut writer = Committer::new(blog.clone());
    writer.attach(id, e, |_, _| Ok(()))?;
    let sign = |p: &Proposal| {
        Ok(NonEmptyBytes(
            node_keys
                .signer()
                .sign(&p.seal_digest(&id))
                .as_ref()
                .to_vec(),
        ))
    };

    // The first block of the new leader holds the decision alone.
    let promoted = datamodel::block::Block::decode(
        blog.reader.get(id, done.block.block_seq.0 + 1)?.payload(),
    )?;
    assert_eq!(promoted.epoch, 2);
    assert_eq!(promoted.block_seq.0, done.block.block_seq.0 + 1);
    assert_eq!(promoted.writes.len(), 1);
    assert_eq!(
        promoted.writes[0].header.operation_id,
        engine::control::APPLY_CONTROL
    );
    let ready = writer.ready(&id).unwrap();
    assert_eq!(ready.control_sequence(3)?, [signed.write]);
    assert_eq!(ready.control_block(4)?, promoted.block_seq.0);
    let position = ready.control().unwrap().clone();
    assert_eq!(control::leader(&position.state).id, standby);
    assert_eq!(control::leadership_epoch(&position.state), 2);
    assert!(control::standby_assignment(&position.state, outgoing).is_some());
    assert_eq!(
        (ready.leader_route(), ready.bound_node(outgoing)),
        (3, Some(1))
    );
    administrator.check(ready)?;
    assert_eq!(state(ready, 3)?, EnrollmentState::Rejected);
    assert!(matches!(
        state(ready, 1)?,
        EnrollmentState::Member { id: 1, .. }
    ));
    writer.run(
        id,
        |e| {
            e.start_primary(3, 2, 14)?;
            administrator.secret(e, &node_keys, &context, "after", 14)
        },
        sign,
    )?;
    writer.wait()?.unwrap();
    let removal = decision(&position, &controller, |p| {
        p.remove_standby(outgoing).unwrap();
    });
    writer.run(id, |e| apply(e, 15, removal), sign)?;
    writer.wait()?.unwrap();
    let engine = writer.detach(&id);
    drop(writer);
    // The promoted leader holds the guard key it took as a standby, and
    // its node states so.
    let guard = engine.guard_key()?;
    assert_eq!(guard.version, first_guard);
    assert!(node_keys.holds_guard(&guard));
    // A control member left, so the next guard version and the next epoch
    // of the leader scope are reserved.
    let reserved = engine.pending_guard_key()?.unwrap();
    assert_eq!(reserved.version.0, first_guard.0 + 1);
    let scope: Vec<_> = engine
        .records::<CustodialKey>()?
        .into_iter()
        .filter(|k| k.scope() == KeyScope::Leader)
        .collect();
    assert_eq!(scope.iter().filter(|k| k.public_key().is_none()).count(), 1);
    assert_eq!(scope.iter().map(|k| k.epoch.0).max(), Some(2));
    let reported =
        |node| -> Result<Vec<u64>> { Ok(engine.reported_material(node)?.unwrap().guard_keys) };
    assert_eq!(reported(3)?, [guard.id]);
    let control_state = &engine.control().unwrap().state;
    let pair = engine.custody_pair(context.key.id, Holder::Entitlement(entitlement))?;
    let source = CustodySource {
        holder: pair.as_ref().map_or(
            CustodySourceHolder::CustodyEntitlementId(entitlement),
            |p| CustodySourceHolder::CustodianPairId(p.id),
        ),
    };
    assert!(node_keys.share(holder.public()).is_none());
    for value in ["original", "before", "after"] {
        let placement = engine
            .records::<SecretPlacement>()?
            .into_iter()
            .find(|s| s.redacted.key.0 == value)
            .unwrap();
        let row = engine
            .latest::<Secret>(placement.unredacted.secret_id)?
            .unwrap()
            .value
            .unwrap();
        let Some(sealed) = row.redacted.sealed else {
            unreachable!()
        };
        assert_eq!(sealed.sealed_dek_wrap.guard_key_version, first_guard);
        let parts = node_keys
            .unwrap_key(row.unredacted.id, context.clone(), &sealed)
            .unwrap();
        let ctx = ReleaseContext {
            cluster: id,
            requester: Requester::UserSigningKey,
            requester_id: 1,
            reference: SecretRef {
                secret_id: row.unredacted.id,
                version: PositiveU32(1),
            },
            expires_at: 100,
            control_head: engine.control().unwrap().control_head,
            observed_block: engine.head().unwrap().block_seq.0,
            instance_id: None,
            purpose: ReleasePurpose::SessionReveal,
        };
        let recipient = custody::Recipient::new().unwrap();
        let mut request = recipient.request(ctx.clone());
        request.signature = administrator
            .temporary
            .sign(&request.digest())
            .as_ref()
            .try_into()
            .unwrap();
        engine.check_release(administrator.caller(), 15, &request)?;
        // The principal of the worker signs the custodian share, and the
        // principal that leads now signs the leader share.
        let custodian = holder
            .contribute(
                ShareRole::Custodian,
                source,
                custodian,
                &request,
                &parts,
                |d| signature(&worker_seed, d),
            )
            .unwrap();
        let leader = pair.as_ref().map(|p| {
            node_keys
                .share(p.leader_point)
                .unwrap()
                .contribute(ShareRole::Leader, source, standby, &request, &parts, |d| {
                    signature(node_keys.machine_keys(), d)
                })
                .unwrap()
        });
        let signed = |key: &CustodyKeyContext, c: &ReleaseContribution, digest: &[u8; 32]| {
            auth::custodian::signed_contribution(control_state, key, c, digest, pair.as_ref())
        };
        let release = CustodialRelease {
            parts,
            leader,
            custodian,
        };
        assert_eq!(
            recipient.decrypt(ctx, release, signed).unwrap(),
            value.as_bytes()
        );
    }
    let mut replay = Engine::create(b.path().join("verify.mat"), page)?;
    replay.recover_controlled(&blog.reader, id)?;
    assert_eq!(replay.head(), engine.head());
    administrator.check(&replay)?;
    assert_eq!(replay.records::<Deployment>()?.len(), 1);
    // The mint of the leader scope and the mint of the space.
    assert_eq!(replay.records::<CustodianContribution>()?.len(), 2);
    drop(replay);
    // The promoted leader opens a secret of the leader scope with the
    // material that it took as a standby.
    let (secret, sealed) = engine.cluster_secret(Slot::WorkloadCaKey)?;
    let host = host_with(node_keys);
    assert_eq!(
        runtime::leader::open(&engine, id, &host, secret, &sealed)?,
        b"cluster material"
    );

    // The worker follows the new leader. A cursor that names another
    // control head at the block of the promotion is of the old leader's
    // history: the worker is sent the control sequence to start again.
    let head = engine.head().unwrap().block_seq.0;
    let current = engine.control().unwrap().clone();
    engine.close()?;
    let engine = Engine::open(&path, page)?;
    host.time.store(16, Ordering::Relaxed);
    let mut rt = EngineRuntime::new(blog, 4.try_into().unwrap());
    let config = TenantConfig {
        id,
        engine,
        primary: Primary { node: 3, epoch: 2 },
    };
    rt.attach(config, 16, &host)?;
    let member = ConnectionId {
        application: 1,
        id: 7,
    };
    rt.receive(Input {
        charge: None,
        tenant: id,
        connection: member,
        message: Incoming::MemberAuthenticated { node: 2 },
    });
    rt.receive(Input {
        charge: None,
        tenant: id,
        connection: member,
        message: Incoming::NodeConnected {
            node: 2,
            source: None,
        },
    });
    let hello = |block_seq, control_head| {
        Request::MemberSubscribe(SubscriptionRequest {
            delegated: false,
            software_version: "1".into(),
            core_through: Some(CoreCursor {
                block_seq: PositiveU64(block_seq),
                control_head,
            }),
            full_through: None,
            entities: false,
            checkpoint: None,
        })
    };
    rt.receive(request(
        id,
        member,
        1,
        hello(promoted.block_seq.0, superseded),
    ));
    rt.receive(request(id, member, 2, hello(head, current.control_head)));
    let mut answers = rt
        .drain(&host)?
        .into_iter()
        .filter_map(|output| match output {
            Output::Send {
                connection,
                message: Message::Reply { id, result },
            } if connection == member => Some((id, result)),
            _ => None,
        });
    let Some((RequestId(1), Ok(Reply::Rebase(sequence)))) = answers.next() else {
        panic!("expected the control sequence")
    };
    assert_eq!(
        ::client::root::verify(&id, None, &sequence).unwrap(),
        current
    );
    let Some((RequestId(2), Ok(Reply::Welcome(welcome)))) = answers.next() else {
        panic!("expected a welcome")
    };
    assert_eq!(welcome.mode, SubscriptionMode::Entities);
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

/// The standby is in the founding. A principal that holds only the grant
/// to promote signs the proposal of the standby, and nothing else.
#[test]
fn a_grantee_with_promote_signs_a_handover_alone() -> Result<()> {
    let a = tempfile::tempdir()?;
    let b = tempfile::tempdir()?;
    let (alog, at) = Log::open(a.path(), 1 << 20)?.start(1 << 16)?;
    let (blog, bt) = Log::open(b.path(), 1 << 20)?.start(1 << 16)?;
    let page = PageSize::new(16384).unwrap();
    let leader = NodeKeys::new(MachineKeys::generate().unwrap(), CustodySuite::Standard);
    let standby_seed = MachineKeys::generate().unwrap();
    let controller = authority_key();
    let mut founding = founding_of(7, leader.machine_keys(), false);
    founding.standbys = vec![datamodel::control::ParticipantKeys::member(
        standby_seed.principal_key(),
        application::pki::Secondary::of(&standby_seed)
            .unwrap()
            .fingerprint,
    )];
    let genesis = founded(&founding);
    let id = genesis.cluster_id;
    let outgoing = control::leader(&genesis.state).id;
    let standby = control::standbys(&genesis.state).next().unwrap().id;
    let guard = founding_guard(&leader, &id, control::guard_recipient(&genesis.state));
    let mut primary = primary();
    primary.unredacted.signing_key = leader.signing_key();
    primary.unredacted.reported.tls_key_fingerprint =
        application::pki::Secondary::of(leader.machine_keys())
            .unwrap()
            .fingerprint;
    let leader_route = engine::hosting::principal_route(outgoing);
    let standby_route = engine::hosting::principal_route(standby);
    let other = MachineKeys::generate().unwrap();
    let spare = control_only(primary.clone(), &other);
    let sign = |p: &Proposal| Ok(sign_as(leader.machine_keys(), &p.seal_digest(&id)));
    let mut writer = Committer::new(alog.clone());
    writer.attach(
        id,
        Engine::create(a.path().join("leader.mat"), page)?,
        |_, _| unreachable!(),
    )?;
    writer.run(
        id,
        |e| {
            e.start_primary(leader_route, 1, 0)?;
            let write = ControlWrite {
                changes: founding.changes(),
                signatures: vec![],
            };
            let input = ControlInput {
                nodes: vec![],
                leader: None,
            };
            e.apply_control(0, 1, write, input)?;
            e.bootstrap_access(0, guard)
        },
        sign,
    )?;
    let first = writer.wait()?.unwrap().block;
    let e = writer.ready(&id).unwrap();
    assert_eq!(e.leader_route(), leader_route);
    assert!(e.records::<Node>()?.is_empty());
    assert_eq!(e.members()?.len(), 2);

    // The root grants the controller the permission to promote.
    let mut grantee = 0;
    let grant = decision(&genesis, &ROOT.signing, |p| {
        grantee = p.create_principal(::client::root::principal_key(&controller));
        p.set_grant(grantee, vec![ControlPermission::Promote]);
    });
    writer.run(id, |e| apply(e, 1, grant), sign)?;
    let second = writer.wait()?.unwrap().block;
    let mut bnode = Standby::open(
        id,
        standby_route,
        Engine::create(b.path().join("standby.mat"), page)?,
        blog,
    )?;
    bnode.receive(ClusterSubscribe::Full(Arc::new(first)))?;
    bnode.receive(ClusterSubscribe::Full(Arc::new(second)))?;
    let source = writer.ready(&id).unwrap();
    let position = source.control().unwrap().clone();
    assert!(bnode.engine().control() == Some(&position));

    // The grant covers no standby.
    let appointment = decision(&position, &ROOT.signing, |p| {
        let principal = p.create_principal(other.principal_key());
        p.appoint_standby(principal);
        p.admit(spare);
    });
    let appointment = as_grantee(&position, appointment, grantee, &controller);
    assert!(matches!(
        writer.run(id, |e| apply(e, 2, appointment), sign),
        Err(Error::Access(_))
    ));

    // It covers the proposal of the standby, with no signature of the root.
    let source = writer.ready(&id).unwrap();
    let proposal = bnode.proposal()?;
    engine::control::verify_proposal(&position, source.epoch(), &proposal)?;
    let resume_from = bnode.engine().block_reference().unwrap();
    let signed = decision(&position, &controller, |p| {
        p.promote(standby, resume_from).unwrap();
    });
    assert_eq!(signed.write.changes, proposal.changes);
    let [by] = signed.write.signatures.as_slice() else {
        panic!("one signature")
    };
    assert_eq!(
        (by.principal_id, by.role),
        (grantee, SignatureRole::Grantee)
    );
    let status = ::client::root::decision_status(&position, &signed).unwrap();
    assert!(status.authorised);
    let own = as_grantee(
        &position,
        signed.clone(),
        standby,
        &Arc::new(standby_seed.signer()),
    );
    assert!(matches!(
        writer.retire(id, 3, &own.write),
        Err(Error::Access(_))
    ));
    bnode.check_promotion(&signed.write, 2)?;
    let retired = writer.retire(id, 3, &signed.write)?;
    assert_eq!(retired.head(), bnode.engine().head());
    drop((writer, alog, retired));
    at.join().unwrap();
    let promoted = bnode.promote(signed.write.clone(), 2, |digest| {
        sign_as(&standby_seed, digest)
    })?;
    let head = promoted.head().unwrap();
    assert_eq!((head.block_seq.0, head.epoch), (3, 2));
    let after = promoted.control().unwrap();
    assert_eq!(after.control_seq, 3);
    assert_eq!(control::leader(&after.state).id, standby);
    assert_eq!(control::leadership_epoch(&after.state), 2);
    assert!(control::standby_assignment(&after.state, outgoing).is_some());
    assert_eq!(promoted.control_sequence(2)?, [signed.write]);
    assert_eq!(promoted.leader_route(), standby_route);
    assert!(promoted.records::<Node>()?.is_empty());
    drop(promoted);
    bt.join().unwrap();
    Ok(())
}
