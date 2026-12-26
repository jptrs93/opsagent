//! Decisions of the root as the leader takes them from a relay, and the
//! reads and writes of the root as `client::root` makes them.
use super::*;
use ::client::root::{self, Operator, Proposal, Purpose, RootKeys};
use datamodel::{
    control::ControlPermission,
    protocols::{ControlStatusReport, ControlSubmission, Reason, SubscriptionMode},
};
use futures_util::FutureExt;
use runtime::{
    NodeQuery, NodeReply, NodeRequest, ServerRequest, node_subscription::Data, tunnel::Tunnel,
};

/// The client end and the server end of one tunnel of tenant `A` with no
/// session, joined in memory.
struct Wire {
    tunnel: Tunnel,
    driver: ::client::Driver,
}

impl Wire {
    fn open(app: &mut Application) -> Result<(::client::Client, Self)> {
        let tunnel = Tunnel::new(app.connect(*A)?);
        let (client, driver) = ::client::Client::connect();
        Ok((client, Self { tunnel, driver }))
    }

    /// Carries the frames of one call of the client to the runtime and
    /// back until the call ends.
    fn run<T>(&mut self, app: &Application, call: impl Future<Output = T>) -> T {
        let mut call = std::pin::pin!(call);
        loop {
            if let Some(result) = call.as_mut().now_or_never() {
                return result;
            }
            let sent = self.driver.outgoing.next_bytes().now_or_never();
            let frame = ::client::Frame::decode(&sent.unwrap().unwrap()).unwrap();
            let answer = match self.tunnel.receive(app, frame).unwrap() {
                Some(refusal) => refusal.encode(),
                None => {
                    let Output::Send {
                        connection,
                        message,
                    } = next_output(app)
                    else {
                        panic!("the runtime closed the tunnel")
                    };
                    assert_eq!(connection, self.tunnel.connection);
                    self.tunnel.output(message).unwrap().encode()
                }
            };
            let answer = ::client::Frame::decode(&answer).unwrap();
            self.driver.receive(answer).unwrap();
        }
    }
}

fn signer(client: &::client::Client, keys: RootKeys) -> Operator {
    Operator {
        client: client.clone(),
        cluster: *A,
        checkpoint: None,
        keys,
    }
}

/// The IDs of a list that states no order.
fn sorted(ids: &[u64]) -> Vec<u64> {
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids
}

fn result(app: &Application, connection: ConnectionId, exchange: u64) -> Result<Reply> {
    let mut outputs = VecDeque::from([next_output(app)]);
    typed_reply(&mut outputs, connection, ExchangeId(exchange))
}

/// One change that needs no other: a new principal with a grant.
fn grant(proposal: &mut Proposal<'_>, seed: u8) {
    let key = root::signing_key(&[seed; 32]).unwrap();
    let grantee = proposal.create_principal(root::principal_key(&key));
    proposal.set_grant(grantee, vec![ControlPermission::ManageDistributors]);
}

fn proposed(position: &control::Verified, seed: u8) -> ControlSubmission {
    let mut proposal = Proposal::new(position);
    grant(&mut proposal, seed);
    proposal.finish().unwrap()
}

/// The root of tenant `A` becomes the signer of the fixtures and two
/// others, with a threshold of two. Returns the position after it.
fn widen(app: &mut Application, others: [&RootKeys; 2]) -> Result<control::Verified> {
    let before = position(app, *A)?;
    let mut proposal = Proposal::new(&before);
    for keys in others {
        let signer = proposal.create_principal(keys.signing_key());
        proposal.root.signers.push(signer);
    }
    proposal.root.threshold = 2;
    let mut submission = proposal.finish().unwrap();
    for key in [&ROOT.signing, &others[0].signing, &others[1].signing] {
        root::sign_decision(&before, &mut submission, key).unwrap();
    }
    relay(app, *A, submission)?;
    position(app, *A)
}

/// Node 2 of tenant `A`: a worker that an admin accepted. Returns the
/// connection that enrolled it and its record.
fn worker(app: &mut Application, alice: ConnectionId, seed: &Seed) -> Result<(ConnectionId, Node)> {
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let guest = app.connect(*A)?;
    let mut node = enroll(app, guest, submit(seed, 1))?;
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    node.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &node, 2)?;
    Ok((guest, node))
}

/// Opens the stream of a member connection. Returns its mode.
fn greet(app: &Application, member: ConnectionId) -> Result<SubscriptionMode> {
    let Reply::Welcome(welcome) = app_request(app, member, 1, Exchange::MemberHello(hello()))?
    else {
        panic!("expected a welcome")
    };
    Ok(welcome.mode)
}

/// The next projection frame of a member stream.
fn frame(app: &Application, member: ConnectionId) -> Result<projection::NodeFrame> {
    loop {
        let Reply::NodeData(data) = result(app, member, 1)? else {
            panic!("expected a frame of the member stream")
        };
        if let Data::Projection(frame, _) = data.data {
            return Ok(frame);
        }
    }
}

#[test]
fn a_decision_submitted_by_a_relay_is_applied() -> Result<()> {
    let (_dir, mut rt, thread, _) = with_custody("decisions-relay")?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    worker(app, alice, &Seed::generate().unwrap())?;
    let (two, three) = (root_keys(), root_keys());
    let before = widen(app, [&two, &three])?;

    let node = rt.application(1);
    let member = node.connect_member(*A, 2)?;
    assert_eq!(greet(node, member)?, SubscriptionMode::Projection);
    assert!(matches!(result(node, member, 1)?, Reply::Resets(_)));
    let snapshot = frame(node, member)?;
    assert!(snapshot.snapshot);
    let mut followed = snapshot.control.unwrap();
    assert_eq!(root::verify(&A, None, &followed).unwrap(), before);

    // Two of the three signers sign the file. The relay holds no key.
    let mut submission = proposed(&before, 31);
    for keys in [&two, &three] {
        root::sign_decision(&before, &mut submission, &keys.signing).unwrap();
    }
    let file = root::decision_file(&submission);
    let root::SignerFile::Decision(read) = root::read_file(&file).unwrap() else {
        panic!("expected a decision file")
    };
    let app = rt.application(0);
    let (client, mut wire) = Wire::open(app)?;
    wire.run(app, root::submit_decision(&client, read)).unwrap();

    let node = rt.application(1);
    let delta = loop {
        let frame = frame(node, member)?;
        assert!(!frame.snapshot);
        if let Some(delta) = frame.control {
            break delta;
        }
    };
    assert_eq!(delta.checkpoint, None);
    assert_eq!(delta.first.0, before.control_seq + 1);
    assert_eq!(delta.writes, [submission.write]);
    followed.writes.extend(delta.writes);
    let after = root::verify(&A, None, &followed).unwrap();

    let app = rt.application(0);
    let Reply::ControlStatus(report) = app_request(app, alice, 2, Exchange::ControlStatus)? else {
        panic!("expected the control status")
    };
    assert_eq!(report.control_seq.0, before.control_seq + 1);
    root::check_status(&after, &report).unwrap();
    assert_eq!(position(app, *A)?, after);
    rt.shutdown()?;
    thread.join().unwrap();
    Ok(())
}

#[test]
fn a_decision_with_too_few_signatures_is_refused_by_its_access_law() -> Result<()> {
    let (_dir, mut rt, thread, _) = with_custody("decisions-few")?;
    let app = rt.application(0);
    let (two, three) = (root_keys(), root_keys());
    let before = widen(app, [&two, &three])?;
    let mut submission = proposed(&before, 31);
    root::sign_decision(&before, &mut submission, &three.signing).unwrap();
    let status = root::decision_status(&before, &submission).unwrap();
    assert_eq!((status.authorised, status.outstanding.root), (false, 1));

    let law = &engine::law::CONTROL_WRITE_ROOT;
    let refused = relay(app, *A, submission.clone());
    assert!(matches!(refused, Err(Error::Access(by)) if by.name == law.name));
    let (client, mut wire) = Wire::open(app)?;
    let refused = wire.run(app, client.submit_control(submission.clone()));
    let Err(::client::Error::Refused(failure)) = refused else {
        panic!("expected a refusal, got {refused:?}")
    };
    assert_eq!(
        (failure.reason, failure.detail.as_str()),
        (Reason::Denied, law.name)
    );
    assert_eq!(position(app, *A)?, before);

    // The same file passes with the signature of a second signer.
    root::sign_decision(&before, &mut submission, &two.signing).unwrap();
    wire.run(app, root::submit_decision(&client, submission))
        .unwrap();
    assert_eq!(position(app, *A)?.control_seq, before.control_seq + 1);
    rt.shutdown()?;
    thread.join().unwrap();
    Ok(())
}

#[test]
fn a_decision_on_an_old_head_is_refused_as_stale() -> Result<()> {
    let (_dir, mut rt, thread, _) = with_custody("decisions-stale")?;
    let app = rt.application(0);
    let before = position(app, *A)?;
    let signed = |position: &control::Verified, seed: u8| {
        let mut submission = proposed(position, seed);
        root::sign_decision(position, &mut submission, &ROOT.signing).unwrap();
        submission
    };
    let (first, second) = (signed(&before, 31), signed(&before, 32));
    relay(app, *A, first)?;
    assert!(matches!(relay(app, *A, second.clone()), Err(Error::Stale)));
    let (client, mut wire) = Wire::open(app)?;
    let refused = wire.run(app, client.submit_control(second.clone()));
    assert!(
        matches!(&refused, Err(::client::Error::Refused(f)) if f.reason == Reason::Stale),
        "{refused:?}"
    );
    let refused = wire
        .run(app, root::submit_decision(&client, second))
        .unwrap_err();
    assert!(root::is_stale(&refused), "{refused}");

    // The proposer prepares the same change on the head that the first
    // decision made.
    let moved = position(app, *A)?;
    assert_eq!(moved.control_seq, before.control_seq + 1);
    wire.run(app, root::submit_decision(&client, signed(&moved, 32)))
        .unwrap();
    assert_eq!(position(app, *A)?.control_seq, before.control_seq + 2);
    rt.shutdown()?;
    thread.join().unwrap();
    Ok(())
}

#[test]
fn control_status_takes_a_session_with_cluster_view() -> Result<()> {
    let (_dir, mut rt, thread, _) = with_custody("decisions-status")?;
    let app = rt.application(0);
    let guest = app.connect(*A)?;
    assert!(matches!(
        app_request(app, guest, 1, Exchange::ControlStatus),
        Err(Error::Denied)
    ));
    let bob = app.connect(*A)?;
    app_request(app, bob, 1, app_resume_session(*A, 2))?;
    assert!(matches!(
        app_request(app, bob, 2, Exchange::ControlStatus),
        Err(Error::Denied)
    ));
    let alice = admin(app, *A)?;
    let status = |app: &Application| -> Result<Box<ControlStatusReport>> {
        let read = app_request(app, alice, 2, Exchange::ControlStatus)?;
        let Reply::ControlStatus(report) = read else {
            panic!("expected the control status")
        };
        Ok(report)
    };
    root::check_status(&position(app, *A)?, &*status(app)?).unwrap();

    // The inventory of the root states the same coverage and work. The
    // custodian of the leader may write between two reads, so the
    // inventory is compared where the status stayed as it was.
    let (client, mut wire) = Wire::open(app)?;
    let operator = signer(&client, fixture_root());
    let (report, inventory) = loop {
        let report = status(app)?;
        let inventory = wire.run(app, operator.inventory()).unwrap();
        if status(app)? == report {
            break (report, inventory);
        }
    };
    assert_eq!(inventory.coverage, report.coverage);
    assert_eq!(inventory.work, report.work);
    assert!(!report.coverage.guard_keys.is_empty());
    assert!(report.coverage.guard_keys.iter().all(|key| key.current));
    assert!(report.coverage.keys.iter().all(|key| key.current));
    rt.shutdown()?;
    thread.join().unwrap();
    Ok(())
}

#[test]
fn two_signers_rotate_the_cluster_ca_over_two_exchanges() -> Result<()> {
    let (_dir, mut rt, thread, _) = with_custody("decisions-ca")?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    let seed = Seed::generate().unwrap();
    let machine = Secondary::of(&seed).unwrap();
    let (guest, _) = worker(app, alice, &seed)?;
    let (two, three) = (root_keys(), root_keys());
    let before = widen(app, [&two, &three])?;
    let old = before.state.cluster_identity.value.cluster_ca_fingerprint;
    let issued = |app: &Application| -> Result<runtime::pki::Certificate> {
        let Status::Accepted { certificate, .. } = poll(app, guest, &machine)? else {
            panic!("expected the certificate of an accepted node")
        };
        Ok(certificate)
    };
    assert!(machine.accepts(old, &issued(app)?, 0));

    // The first signer takes the offer, signs the decision and passes the
    // file on. Its own signature does not commit the candidate.
    let (client, mut wire) = Wire::open(app)?;
    let first = signer(&client, fixture_root());
    let inventory = wire.run(app, first.inventory()).unwrap();
    assert_eq!(inventory.position, before);
    let mut rotation = wire.run(app, first.begin_cluster_ca(&inventory)).unwrap();
    let offered = rotation.fingerprint;
    assert_ne!(offered, old);
    root::sign_decision(&before, &mut rotation.submission, &first.keys.signing).unwrap();
    let file = root::decision_file(&rotation.submission);
    let refused = wire.run(app, rotation.commit()).unwrap_err();
    let Some(::client::Error::Refused(failure)) = refused.downcast_ref::<::client::Error>() else {
        panic!("expected a refusal, got {refused}")
    };
    assert_eq!(
        (failure.reason, failure.detail.as_str()),
        (Reason::Denied, engine::law::CONTROL_WRITE_ROOT.name)
    );
    assert_eq!(position(app, *A)?, before);
    assert!(machine.accepts(old, &issued(app)?, 0));

    // The second signer adds its signature on a tunnel of its own. The
    // leader offers the same candidate there and takes the file.
    let root::SignerFile::Decision(mut submission) = root::read_file(&file).unwrap() else {
        panic!("expected a decision file")
    };
    let (client, mut wire) = Wire::open(app)?;
    let second = signer(&client, two);
    let inventory = wire.run(app, second.inventory()).unwrap();
    root::sign_decision(&inventory.position, &mut submission, &second.keys.signing).unwrap();
    let decided = wire.run(app, second.submit_cluster_ca(&inventory, submission));
    assert_eq!(decided.unwrap(), offered);

    let after = position(app, *A)?;
    assert_eq!(after.control_seq, before.control_seq + 1);
    let identity = &after.state.cluster_identity.value;
    assert_eq!(identity.cluster_ca_fingerprint, offered);
    let certificate = issued(app)?;
    assert!(machine.accepts(offered, &certificate, 0));
    assert!(!machine.accepts(old, &certificate, 0));

    // The candidate ended with the decision: the next offer is another CA.
    let inventory = wire.run(app, second.inventory()).unwrap();
    let next = wire.run(app, second.begin_cluster_ca(&inventory)).unwrap();
    assert_ne!(next.fingerprint, offered);
    rt.shutdown()?;
    thread.join().unwrap();
    Ok(())
}

#[test]
fn a_cluster_ca_rotation_admits_the_node_of_a_standby() -> Result<()> {
    let (dir, mut rt, thread, _) = with_custody("decisions-ca-standby")?;
    let app = rt.application(0);
    let (client, mut wire) = Wire::open(app)?;
    let operator = signer(&client, fixture_root());
    let inventory = wire.run(app, operator.inventory()).unwrap();
    let rotation = wire.run(app, operator.begin_cluster_ca(&inventory));
    let offered = rotation.unwrap().fingerprint;

    let seed = Seed::generate().unwrap();
    let mut spare = primary();
    let n = &mut spare.unredacted;
    n.id = 0;
    n.operator.name = Label("standby".into());
    n.capabilities = NodeCapabilities::of(false);
    n.reported.tls_key_fingerprint = Secondary::of(&seed).unwrap().fingerprint;
    n.reported.wg_public_key = seed.wireguard_public_key();
    n.signing_key = seed.signing_key();
    let before = &inventory.position;
    let mut change = control::Decision::new(&before.state);
    change.set_ca_fingerprint(offered);
    let standby = change.create_principal(seed.principal_key());
    change.create_standby(standby);
    let mut submission = auth::vault::propose(before, change.finish())?;
    submission.nodes = vec![spare];
    root::sign_decision(before, &mut submission, &operator.keys.signing).unwrap();
    let decided = wire.run(app, operator.submit_cluster_ca(&inventory, submission));
    assert_eq!(decided.unwrap(), offered);

    rt.shutdown()?;
    thread.join().unwrap();
    let e = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
    assert_eq!(e.bound_node(standby), Some(2));
    e.close()?;
    Ok(())
}

#[test]
fn the_root_rewraps_and_retires_its_recovery_copies_where_the_leader_is_locked() -> Result<()> {
    let dir = directory("decisions-recovery")?;
    let host = host_with(NodeKeys::new(LEADER.clone(), CustodySuite::Standard));
    let (rt, thread) = start_for(&dir, host, true, Default::default(), &[*A])?;
    rt.shutdown()?;
    thread.join().unwrap();
    // A leader with a locked vault makes no copy of its own.
    let host = TestHost::default();
    let (mut rt, thread) = start_for(&dir, host, false, Default::default(), &[*A])?;
    let app = rt.application(0);
    let (client, mut wire) = Wire::open(app)?;
    let mut operator = signer(&client, fixture_root());
    let founded = wire.run(app, operator.inventory()).unwrap();
    let first = founded.coverage.custody.clone();
    let keys: Vec<u64> = founded.keys.iter().map(|key| key.id).collect();
    assert!(!keys.is_empty());
    for key in &founded.coverage.keys {
        assert!(key.current);
        assert_eq!(key.copies, [first.clone()]);
    }
    let checks = wire.run(app, operator.check_recovery(&founded)).unwrap();
    let opened = checks.iter().find(|check| check.recipient == first);
    assert_eq!(sorted(&opened.unwrap().keys), keys);

    let mut secret = None;
    let rotate = operator.decide(&[], |proposal, _| {
        secret = Some(proposal.rotate_recipient(Purpose::Custody)?);
        Ok(())
    });
    wire.run(app, rotate).unwrap();
    let rotated = wire.run(app, operator.inventory()).unwrap();
    let current = rotated.coverage.custody.clone();
    assert_eq!(current.recipient_id, first.recipient_id);
    assert_eq!(current.version.0, first.version.0 + 1);
    for key in &rotated.coverage.keys {
        assert!(!key.current);
        assert_eq!(key.copies, [first.clone()]);
    }

    // The operator opens the copies with the key of its phrase and seals
    // them to the new recipient.
    let rewrap = wire.run(app, operator.rewrap(&rotated)).unwrap();
    assert_eq!(sorted(&rewrap.keys), keys);
    assert!(rewrap.keys_left.is_empty());
    let [mut write] = rewrap.writes.try_into().unwrap();
    root::sign_write(&rotated.position, &mut write, &operator.keys.signing).unwrap();

    // Another decision moves the head before the write arrives.
    decide(app, *A, |proposal| grant(proposal, 31))?;
    let refused = wire
        .run(app, root::submit_write(&client, write.clone()))
        .unwrap_err();
    assert!(root::is_stale(&refused), "{refused}");
    let moved = wire.run(app, operator.inventory()).unwrap();
    assert_eq!(moved.coverage, rotated.coverage);
    let mut write = moved.rebuilt(&write);
    root::sign_write(&moved.position, &mut write, &operator.keys.signing).unwrap();
    wire.run(app, root::submit_write(&client, write)).unwrap();

    let rewrapped = wire.run(app, operator.inventory()).unwrap();
    for key in &rewrapped.coverage.keys {
        assert!(key.current);
        assert_eq!(key.copies, [first.clone(), current.clone()]);
    }
    // The new copies open with the private half that the rotation gave.
    operator.hold(Purpose::Custody, secret.unwrap());
    let checks = wire.run(app, operator.check_recovery(&rewrapped)).unwrap();
    let of = |reference: &WrappingKeyRef| {
        let stated = checks.iter().find(|check| check.recipient == *reference);
        stated.unwrap()
    };
    assert!(of(&current).current && of(&current).keys_unopened.is_empty());
    assert_eq!(sorted(&of(&current).keys), keys);
    assert!(of(&first).keys.is_empty());

    let retire = operator.retire_recovery_copies(first.clone());
    assert_eq!(wire.run(app, retire).unwrap(), keys.len());
    let retired = wire.run(app, operator.inventory()).unwrap();
    for key in &retired.coverage.keys {
        assert!(key.current);
        assert_eq!(key.copies, [current.clone()]);
    }
    rt.shutdown()?;
    thread.join().unwrap();
    Ok(())
}

#[test]
fn a_revoked_principal_is_refused() -> Result<()> {
    use datamodel::protocols::{
        KeyWork, KeyWorkKind, KeyWorkMaterial, ShareRole, messages::AcquireCustody as M,
    };
    let suite = CustodySuite::Standard;
    let dir = directory("decisions-revoked")?;
    let mut host = host_with(NodeKeys::new(LEADER.clone(), suite));
    // The leader holds no entitlement, so a release takes the share of a
    // worker.
    host.managed.store(true, Ordering::Relaxed);
    let mut settings = cluster::settings(":9443", false);
    settings.unredacted.custody_suite = suite;
    host.settings = Some(settings);
    let (mut rt, thread) = start_for(&dir, host, true, Default::default(), &[*A])?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    let seed = Seed::generate().unwrap();
    let (_, mut node) = worker(app, alice, &seed)?;
    app_request(app, alice, 4, Exchange::Write(create_space("payments")))?;
    let principal = entitle(app, *A, seed.principal_key(), all_scopes())?;
    let entitled = position(app, *A)?;
    let entitlement = control::entitlement(&entitled.state, principal).unwrap();
    let entitlement = entitlement.value.id;

    // The pending keys that the entitlement covers are work of its
    // principal: the key of ingress, then the key of the space.
    let Reply::ControlStatus(report) = app_request(app, alice, 5, Exchange::ControlStatus)? else {
        panic!("expected the control status")
    };
    let acquire = |work: &KeyWork| match work {
        KeyWork {
            kind: KeyWorkKind::Acquire,
            principal_id: Some(of),
            material: KeyWorkMaterial::CustodialKeyId(key),
        } if *of == principal => Some(*key),
        _ => None,
    };
    let pending: Vec<u64> = report.work.iter().filter_map(acquire).collect();
    let [ingress, space] = pending[..] else {
        panic!("expected two keys to acquire, got {:?}", report.work)
    };

    let member = app.connect_member(*A, 2)?;
    let ask = |app: &Application, exchange, head, key| {
        let (_, join) = join_request(&seed, head, principal, entitlement, key, suite);
        let request = Exchange::Node(NodeRequest::Acquire(join));
        app_request(app, member, exchange, request)
    };
    let Reply::MintOffer(offer) = ask(app, 10, entitled.control_head, space)? else {
        panic!("expected a mint offer")
    };
    let recipient = control::custody_recipient(&entitled.state);
    let (share, _, proof) = auth::vault::accept_mint(
        &offer,
        recipient,
        entitled.control_head,
        2,
        0,
        &seed.signer(),
    )
    .unwrap();
    let confirm = Continuation::Acquire(Box::new(M::ConfirmMint(proof)));
    app.send(member, ExchangeId(10), confirm)?;
    let Reply::ConfirmedCustody(source) = result(app, member, 10)? else {
        panic!("expected a custody receipt")
    };
    node.unredacted.principal_id = Some(principal);
    node.redacted.reported.key_material = Some(KeyMaterialStatus {
        guard_keys: vec![],
        private_keys: vec![space],
        leader_shares: vec![],
        custodian_shares: vec![],
    });
    let report = Operation {
        header: EventHeader {
            author_kind: AuthorKind::Node,
            author: 2,
            session: None,
            operation_id: submission::NODE_REPORT,
            author_time: 0,
            nonce: Some(ProposedWrite::fresh_nonce()),
        },
        changes: vec![
            Mutation::Update {
                entity: node.into(),
                version: 4,
            }
            .into(),
        ],
        signature: None,
    };
    app_request(app, member, 11, Exchange::Node(NodeRequest::Write(report)))?;

    // A reveal asks the worker for its contribution. The root deletes the
    // entitlement before the worker answers.
    app_request(app, alice, 6, protected(app, alice, "token", b"value")?)?;
    let reader = issuer_reader(app)?;
    let reference = SecretRef {
        secret_id: 7,
        version: PositiveU32(1),
    };
    let request = issuer_release(&custody::Recipient::new().unwrap(), reference);
    app.open(
        reader,
        ExchangeId(7),
        Exchange::RevealSecret(Box::new(request)),
    )?;
    let asked = app.node_requests.recv_timeout(Duration::from_secs(5));
    let ServerRequest::Open {
        connection,
        id,
        query: NodeQuery::Contribute(call),
    } = asked.unwrap()
    else {
        panic!("expected a contribution request")
    };
    assert_eq!((connection, call.source), (member, source));
    let revoked = decide(app, *A, |proposal| {
        proposal.set_entitlement(principal, vec![])
    })?;
    let sign = |digest: &[u8; 32]| seed.signer().sign(digest).as_ref().try_into().unwrap();
    let contribution = share
        .contribute(
            ShareRole::Custodian,
            call.source,
            principal,
            &call.request,
            &call.parts,
            sign,
        )
        .unwrap();
    app.respond(member, id, NodeReply::Contribution(contribution))?;
    assert!(matches!(result(app, reader, 7), Err(Error::Denied)));

    // A request for a key that the principal signed before the decision is
    // stale. Signed on the current head it names no entitlement.
    assert!(matches!(
        ask(app, 12, entitled.control_head, ingress),
        Err(Error::Stale)
    ));
    assert!(matches!(
        ask(app, 12, revoked.control_head, ingress),
        Err(Error::Denied)
    ));

    // The stream of an entitled node is redacted. The leader ends it with
    // the entitlement, and the node opens a projection stream.
    app.disconnect(member)?;
    decide(app, *A, |proposal| {
        proposal.set_entitlement(principal, all_scopes())
    })?;
    let node = rt.application(1);
    let member = node.connect_member(*A, 2)?;
    assert_eq!(greet(node, member)?, SubscriptionMode::Redacted);
    decide(rt.application(0), *A, |proposal| {
        proposal.set_entitlement(principal, vec![])
    })?;
    let node = rt.application(1);
    loop {
        if let Output::Close { connection } = next_output(node) {
            assert_eq!(connection, member);
            break;
        }
    }
    let member = node.connect_member(*A, 2)?;
    assert_eq!(greet(node, member)?, SubscriptionMode::Projection);
    rt.shutdown()?;
    thread.join().unwrap();
    Ok(())
}
