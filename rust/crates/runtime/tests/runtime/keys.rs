//! The key reconciler after a change of a wrapping recipient: the holders
//! make the copies for the new version, and the root makes the copies of a
//! holder that is gone.
use super::super::edge_tests::{recv, send};
use super::*;
use ::client::root::Purpose;
use ::client::{Frame, Message as External, msg};
use datamodel::protocols::{
    ControlStatusReport, KeyCoverage, KeyWork, KeyWorkKind, KeyWorkMaterial, RewrapRequest,
};
use runtime::{
    NodeQuery, NodeReply, Peer, ServerRequest,
    wire::{Command, Connection, Gateway},
};
use std::collections::BTreeSet;

const WAIT: Duration = Duration::from_secs(10);
/// The requests that a member may have to answer.
const PLACES: usize = 8;

struct Holders {
    dir: Directory,
    clock: Arc<AtomicI64>,
    rt: Runtime,
    thread: thread::JoinHandle<()>,
    log: blocklog::Reader,
    alice: ConnectionId,
    position: control::Verified,
    custodian: Custodian,
    space: CustodialKey,
}

fn holders(name: &str) -> Result<Holders> {
    let dir = directory(name)?;
    let host = host_with(NodeKeys::new(LEADER.clone(), CustodySuite::Standard));
    host.managed.store(true, Ordering::Relaxed);
    let clock = host.time.clone();
    let (mut rt, thread, log) = start_on(&dir, host, true, operator_services(), &[*A])?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    app_request(app, alice, 2, Exchange::Write(create_space("apps")))?;
    let seed = MachineKeys::from_file(&[7; 128]).unwrap();
    let record = accepted(app, alice, &seed, 1)?;
    let founded = position(app, *A)?;
    let leader = control::leader(&founded.state).id;
    let ingress = ExactScope {
        scope: KeyScope::Ingress.into(),
    };
    let mut principal = 0;
    let position = decide(app, *A, |proposal| {
        proposal.set_entitlement(
            leader,
            vec![CustodyEntitlementSelectors::ExactScope(ingress)],
        );
        principal = proposal.create_principal(seed.principal_key());
        let spaces = CustodyEntitlementSelectors::AllSpaces(AllSpaces {});
        proposal.set_entitlement(principal, vec![spaces]);
    })?;
    let connection = rt.application(1).connect_member(*A, record.unredacted.id)?;
    let custodian = Custodian {
        seed,
        record,
        principal,
        suite: CustodySuite::Standard,
        connection,
        exchange: 10,
        held: vec![],
    };
    Ok(Holders {
        dir,
        clock,
        rt,
        thread,
        log,
        alice,
        position,
        custodian,
        space: pending_key(3, KeyScope::Space(SpaceNumber(1))),
    })
}

impl Holders {
    fn status(&mut self) -> Result<Box<ControlStatusReport>> {
        let app = self.rt.application(0);
        let Reply::ControlStatus(report) =
            app_request(app, self.alice, 60, Exchange::ControlStatus)?
        else {
            panic!("expected the control status")
        };
        Ok(report)
    }

    fn settled(
        &mut self,
        reached: impl Fn(&ControlStatusReport) -> bool,
    ) -> Result<Box<ControlStatusReport>> {
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            let report = self.status()?;
            if reached(&report) {
                return Ok(report);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the reconciler did not settle: {report:?}"
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn acquire(&mut self) -> Result<()> {
        let app = self.rt.application(1);
        self.custodian.acquire(app, &self.position, &self.space, 0)
    }

    /// The custodian mints and reports the keys of this number of spaces.
    fn fill(&mut self, spaces: u64) -> Result<()> {
        for i in 1..spaces {
            let space = Exchange::Write(create_space(&format!("apps-{i}")));
            app_request(self.rt.application(0), self.alice, 2, space)?;
        }
        let node = self.rt.application(1);
        for i in 0..spaces {
            let key = pending_key(3 + i, KeyScope::Space(SpaceNumber(1 + i)));
            self.custodian.acquire(node, &self.position, &key, 0)?;
        }
        self.custodian.report(node, 0)?;
        let keys = spaces as usize + 2;
        self.settled(|report| report.work.is_empty() && report.coverage.keys.len() == keys)?;
        Ok(())
    }

    /// The leader may hold every key.
    fn widen(&mut self) -> Result<control::Verified> {
        decide(self.rt.application(0), *A, |proposal| {
            proposal.set_entitlement(members::leader_principal(), all_scopes());
        })
    }

    fn rotate(&mut self) -> Result<(control::Verified, [u8; 32])> {
        let mut secret = None;
        let rotated = decide(self.rt.application(0), *A, |proposal| {
            secret = Some(*proposal.rotate_recipient(Purpose::Custody).unwrap());
        })?;
        assert_eq!(rotated.control_seq, self.position.control_seq + 1);
        Ok((rotated, secret.unwrap()))
    }

    fn asked(&mut self) -> (ExchangeId, Box<RewrapRequest>) {
        let requests = &self.rt.application(1).node_requests;
        let ServerRequest::Open {
            connection,
            id,
            query: NodeQuery::Rewrap(request),
        } = requests.recv_timeout(WAIT).unwrap()
        else {
            panic!("expected a request for a copy")
        };
        assert_eq!(connection, self.custodian.connection);
        (id, request)
    }

    fn shutdown(self) -> Result<(Directory, blocklog::Reader)> {
        self.rt.shutdown()?;
        self.thread.join().unwrap();
        Ok((self.dir, self.log))
    }
}

/// A tunnel of a member that has read its snapshot.
async fn tunnel(gateway: &Gateway, node: u64) -> Connection {
    let mut peer = gateway.connect(*A, Peer::Member(node)).await.unwrap();
    assert!(matches!(recv(&mut peer).await, Command::SetLimit(_)));
    super::super::edge_tests::greet(&mut peer).await;
    send(&peer, 1, msg::ClusterSubscribe::Hello(hello())).await;
    loop {
        let Command::Send(body) = recv(&mut peer).await else {
            continue;
        };
        let frame = Frame::decode(&body).unwrap();
        if let External::ClusterSubscribe(
            msg::ClusterSubscribe::Snapshot(_) | msg::ClusterSubscribe::EntitySnapshot(_),
        ) = frame.message
        {
            return peer;
        }
    }
}

/// The requests that wait for a member after a pause of its socket.
async fn burst(peer: &mut Connection) -> Vec<(u64, External)> {
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut asked = vec![];
    while let Ok(command) = peer.output.try_recv() {
        let Command::Send(body) = command else {
            panic!("the leader closed the connection")
        };
        let Frame { id, message } = Frame::decode(&body).unwrap();
        if let External::RewrapCustody(msg::RewrapCustody::Request(_))
        | External::TransferCustody(msg::TransferCustody::Request(_)) = message
        {
            asked.push((id.0, message));
        }
    }
    assert!(open(peer), "the leader closed the connection");
    asked
}

/// The leader drops the other half when it ends the connection.
fn open(peer: &mut Connection) -> bool {
    use tokio::sync::oneshot::error::TryRecvError;
    matches!(peer.terminated.try_recv(), Err(TryRecvError::Empty))
}

fn not_yet() -> ::client::payload::Failure {
    ::client::payload::Failure {
        reason: datamodel::protocols::Reason::Stale,
        detail: "not verified yet".into(),
    }
}

fn custody(state: &datamodel::control::ControlState) -> WrappingKeyRef {
    WrappingKeyRef::from(control::custody_recipient(state))
}

fn covered(report: &ControlStatusReport, key: u64) -> &KeyCoverage {
    let covered = report.coverage.keys.iter().find(|k| k.key_id == key);
    covered.expect("the key is established")
}

fn rewraps(report: &ControlStatusReport) -> Vec<&KeyWork> {
    let rewrap = |item: &&KeyWork| item.kind == KeyWorkKind::RewrapCustody;
    report.work.iter().filter(rewrap).collect()
}

/// The keys that the leader has yet to get.
fn lacks(report: &ControlStatusReport) -> usize {
    let leader = Some(members::leader_principal());
    let lacks = |item: &&KeyWork| item.kind == KeyWorkKind::Acquire && item.principal_id == leader;
    report.work.iter().filter(lacks).count()
}

fn written(log: &blocklog::Reader, operation_id: u32) -> usize {
    let mut count = 0;
    for seq in 1..=log.head(&A) {
        let record = log.get(*A, seq).unwrap();
        let block = datamodel::block::Block::decode(record.payload()).unwrap();
        let of = |write: &&datamodel::block::WriteEvent| write.header.operation_id == operation_id;
        count += block.writes.iter().filter(of).count();
    }
    count
}

#[test]
fn a_rotated_recipient_leads_to_rewraps_by_every_holder() -> Result<()> {
    let mut cluster = holders("keys-rotate-custody")?;
    cluster.acquire()?;
    cluster.custodian.report(cluster.rt.application(1), 0)?;
    let space = cluster.space.id;
    let old = custody(&cluster.position.state);
    let before =
        cluster.settled(|report| report.work.is_empty() && report.coverage.keys.len() == 3)?;
    ::client::root::check_status(&cluster.position, &before).unwrap();
    for key in &before.coverage.keys {
        assert_eq!(key.copies, [old.clone()]);
        assert!(key.current);
    }

    let (rotated, _) = cluster.rotate()?;
    let new = custody(&rotated.state);
    assert_eq!(
        (new.recipient_id, new.version.0),
        (old.recipient_id, old.version.0 + 1)
    );
    let (id, request) = cluster.asked();
    assert_eq!(request.recipient, new);
    assert_eq!(request.custody.key.id, space);
    assert_eq!(request.pair, None);
    let write = cluster.custodian.rewrap(&request, &rotated.state, 0);
    let connection = cluster.custodian.connection;
    let app = cluster.rt.application(1);
    app.respond(connection, id, NodeReply::Rewrap(Box::new(write)))?;
    let answer = app.node_requests.recv_timeout(WAIT).unwrap();
    let ServerRequest::Answer {
        connection: to,
        id: of,
        result,
    } = answer
    else {
        panic!("expected the receipt of the copy, got {answer:?}")
    };
    assert_eq!((to, of), (connection, id));
    assert_eq!(result.unwrap().entity_ids.len(), 1);

    let after = cluster.settled(|report| report.coverage.keys.iter().all(|key| key.current))?;
    ::client::root::check_status(&rotated, &after).unwrap();
    assert_eq!(after.coverage.custody, new);
    assert_eq!(after.coverage.keys.len(), 3);
    for key in &after.coverage.keys {
        assert_eq!(key.copies, [old.clone(), new.clone()]);
    }
    assert!(after.work.is_empty());
    let (_dir, log) = cluster.shutdown()?;
    assert_eq!(
        written(&log, datamodel::operation_id::cluster::REWRAP_CUSTODY),
        3
    );
    Ok(())
}

#[test]
fn a_rotated_guard_recipient_leads_to_a_guard_rewrap_by_the_leader() -> Result<()> {
    let dir = directory("keys-rotate-guard")?;
    let host = host_with(NodeKeys::new(LEADER.clone(), CustodySuite::Tdh2a));
    let (mut rt, thread, log) = start_on(&dir, host, true, Default::default(), &[*A])?;
    let app = rt.application(0);
    let before = inventory(app, *A)?;
    let old = before.coverage.guard.clone();
    let [guard] = &before.coverage.guard_keys[..] else {
        panic!("the founding established one guard version")
    };
    assert_eq!(guard.copies, [old.clone()]);
    let rotated = decide(app, *A, |proposal| {
        proposal.rotate_recipient(Purpose::Guard).unwrap();
    })?;
    let new = WrappingKeyRef::from(control::guard_recipient(&rotated.state));
    assert_eq!(
        (new.recipient_id, new.version.0),
        (old.recipient_id, old.version.0 + 1)
    );
    let deadline = std::time::Instant::now() + WAIT;
    let after = loop {
        let after = inventory(app, *A)?;
        if after.coverage.guard_keys.iter().all(|key| key.current) {
            break after;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the leader made no copy of its guard key: {:?}",
            after.work
        );
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(after.coverage.guard, new);
    let [guard] = &after.coverage.guard_keys[..] else {
        panic!("the rotation of a recipient makes no guard version")
    };
    assert_eq!(guard.copies, [old, new]);
    let guard_work = |item: &KeyWork| matches!(item.material, KeyWorkMaterial::GuardKeyId(_));
    assert!(!after.work.iter().any(guard_work));
    assert_eq!(after.coverage.custody, before.coverage.custody);
    rt.shutdown()?;
    thread.join().unwrap();
    assert_eq!(
        written(&log, datamodel::operation_id::system::REWRAP_GUARD_KEY),
        1
    );
    Ok(())
}

#[test]
fn the_root_rewraps_the_copies_of_a_holder_that_is_gone() -> Result<()> {
    let mut cluster = holders("keys-root-rewrap")?;
    let space = cluster.space.id;
    let old = custody(&cluster.position.state);
    // The key needs an operator only where no holder reports it. A holder
    // that reported it and went offline keeps the item for itself, so the
    // node reports before it establishes the key and not again.
    cluster.custodian.report(cluster.rt.application(1), 0)?;
    cluster.acquire()?;
    let connection = cluster.custodian.connection;
    cluster.rt.application(1).disconnect(connection)?;
    let lost = [KeyWork {
        kind: KeyWorkKind::NeedsOperator,
        principal_id: None,
        material: KeyWorkMaterial::CustodialKeyId(space),
    }];
    cluster.settled(|report| report.work == lost && report.coverage.keys.len() == 3)?;

    let (rotated, secret) = cluster.rotate()?;
    let new = custody(&rotated.state);
    let waiting = cluster.settled(|report| {
        let own = report
            .coverage
            .keys
            .iter()
            .filter(|key| key.key_id != space);
        own.clone().count() == 2 && own.clone().all(|key| key.current)
    })?;
    assert_eq!(waiting.work, lost);
    assert_eq!(covered(&waiting, space).copies, [old.clone()]);
    assert!(!covered(&waiting, space).current);

    let (earlier, web) = operator(&mut cluster.rt, *A, fixture_root());
    let mut current = ::client::root::Operator {
        client: earlier.client.clone(),
        cluster: *A,
        checkpoint: None,
        keys: fixture_root(),
    };
    current.hold(Purpose::Custody, secret.into());
    let io = cluster.rt.io_handle().clone();
    let made = io.block_on(earlier.rewrap_recovery()).unwrap();
    assert_eq!(made.keys, [space]);
    assert!(made.keys_left.is_empty() && made.guard_keys.is_empty());
    let rewrapped = cluster.status()?;
    assert_eq!(rewrapped.coverage.keys.len(), 3);
    for key in &rewrapped.coverage.keys {
        assert_eq!(key.copies, [old.clone(), new.clone()]);
        assert!(key.current);
    }
    let again = io.block_on(earlier.rewrap_recovery()).unwrap();
    assert!(again.writes.is_empty() && again.keys.is_empty());

    assert_eq!(
        io.block_on(current.retire_recovery_copies(old.clone()))
            .unwrap(),
        3
    );
    let retired = cluster.status()?;
    for key in &retired.coverage.keys {
        assert_eq!(key.copies, [new.clone()]);
        assert!(key.current);
    }
    let inventory = io.block_on(current.inventory()).unwrap();
    let checks = io.block_on(current.check_recovery(&inventory)).unwrap();
    let check = checks.iter().find(|check| check.recipient == new).unwrap();
    assert!(check.current);
    assert_eq!(check.keys, [1, 2, space]);
    assert!(check.keys_unopened.is_empty());
    let inventory = io.block_on(earlier.inventory()).unwrap();
    let checks = io.block_on(earlier.check_recovery(&inventory)).unwrap();
    let check = checks.iter().find(|check| check.recipient == new).unwrap();
    assert!(check.keys.is_empty());
    assert_eq!(check.keys_unopened, [1, 2, space]);
    web.abort();
    let (_dir, log) = cluster.shutdown()?;
    assert_eq!(
        written(&log, datamodel::operation_id::client::REWRAP_RECOVERY),
        1
    );
    assert_eq!(
        written(
            &log,
            datamodel::operation_id::client::RETIRE_RECOVERY_COPIES
        ),
        1
    );
    Ok(())
}

#[test]
fn a_holder_declines_a_rewrap_for_a_recipient_it_did_not_verify() -> Result<()> {
    let mut cluster = holders("keys-decline")?;
    cluster.acquire()?;
    cluster.custodian.report(cluster.rt.application(1), 0)?;
    let space = cluster.space.id;
    let old = custody(&cluster.position.state);
    cluster.settled(|report| report.work.is_empty() && report.coverage.keys.len() == 3)?;

    let (rotated, _) = cluster.rotate()?;
    let new = custody(&rotated.state);
    // The check of the recipient is the worker's (`worker::custodian`).
    // The test plays its answer for a node that has not verified the
    // decision.
    let (id, request) = cluster.asked();
    assert_eq!(request.recipient, new);
    assert_ne!(request.recipient, custody(&cluster.position.state));
    let connection = cluster.custodian.connection;
    let app = cluster.rt.application(1);
    app.respond(connection, id, NodeReply::Failed)?;

    let after = cluster.settled(|report| {
        let own = report
            .coverage
            .keys
            .iter()
            .filter(|key| key.key_id != space);
        own.clone().count() == 2 && own.clone().all(|key| key.current)
    })?;
    let [item] = &rewraps(&after)[..] else {
        panic!("the copy of the key of the space is still to make")
    };
    assert_eq!(item.principal_id, Some(cluster.custodian.principal));
    assert_eq!(item.material, KeyWorkMaterial::CustodialKeyId(space));
    assert_eq!(covered(&after, space).copies, [old]);
    assert!(!covered(&after, space).current);
    assert!(cluster.rt.application(1).node_requests.try_recv().is_err());
    let (_dir, log) = cluster.shutdown()?;
    assert_eq!(
        written(&log, datamodel::operation_id::cluster::REWRAP_CUSTODY),
        2
    );
    Ok(())
}

/// The holder takes its messages in bursts and declines the first ones.
/// Its return queue takes 32 messages.
#[test]
fn a_holder_of_many_keys_keeps_its_connection_through_a_rotation() -> Result<()> {
    const SPACES: u64 = 40;
    let mut cluster = holders("keys-many")?;
    cluster.fill(SPACES)?;
    let gateway = cluster.rt.gateway();
    let id = cluster.custodian.record.unredacted.id;
    io_runtime().block_on(async {
        let mut peer = tunnel(&gateway, id).await;
        let (rotated, _) = cluster.rotate().unwrap();
        let mut now = 0;
        let mut declined = vec![];
        let mut copied = BTreeSet::new();
        while copied.len() < SPACES as usize {
            let asked = burst(&mut peer).await;
            assert!(asked.len() <= PLACES, "{} requests are open", asked.len());
            for (id, message) in asked {
                let External::RewrapCustody(msg::RewrapCustody::Request(request)) = message else {
                    panic!("the leader holds every key it may hold")
                };
                let key = request.custody.key.id;
                let answer = if declined.len() < PLACES {
                    declined.push(key);
                    msg::RewrapCustody::Declined(not_yet())
                } else {
                    assert!(copied.insert(key));
                    let write = cluster.custodian.rewrap(&request, &rotated.state, now);
                    msg::RewrapCustody::Write(write)
                };
                send(&peer, id, answer).await;
            }
            // Only the declined copies are left. The leader asks for them
            // again after the deadline of the first requests.
            if copied.len() == SPACES as usize - PLACES && now == 0 {
                assert!(declined.iter().all(|key| !copied.contains(key)));
                cluster
                    .settled(|report| rewraps(report).len() == PLACES)
                    .unwrap();
                now = 31_000;
                cluster.clock.store(now, Ordering::Relaxed);
            }
        }
        cluster
            .settled(|report| report.coverage.keys.iter().all(|key| key.current))
            .unwrap();
        assert!(open(&mut peer), "the leader closed the connection");
    });
    cluster.shutdown()?;
    Ok(())
}

/// A leader that lost its keys, or that took the place of another, lacks
/// every key that its entitlement covers.
#[test]
fn a_leader_gets_many_keys_of_one_holder_and_the_holder_keeps_its_connection() -> Result<()> {
    const SPACES: u64 = 60;
    let mut cluster = holders("keys-many-transfers")?;
    cluster.fill(SPACES)?;
    let gateway = cluster.rt.gateway();
    let id = cluster.custodian.record.unredacted.id;
    io_runtime().block_on(async {
        let mut peer = tunnel(&gateway, id).await;
        let widened = cluster.widen().unwrap();
        let mut now = 0;
        let mut declined = vec![];
        let mut given = BTreeSet::new();
        while given.len() < SPACES as usize {
            let asked = burst(&mut peer).await;
            assert!(asked.len() <= PLACES, "{} requests are open", asked.len());
            for (id, message) in asked {
                let External::TransferCustody(msg::TransferCustody::Request(request)) = message
                else {
                    panic!("every key has its copy")
                };
                let key = request.custody.key.id;
                let answer = if declined.len() < PLACES {
                    declined.push(key);
                    msg::TransferCustody::Refused(not_yet())
                } else {
                    assert!(given.insert(key));
                    msg::TransferCustody::Result(cluster.custodian.transfer(&request, &widened))
                };
                send(&peer, id, answer).await;
            }
            if given.len() == SPACES as usize - PLACES && now == 0 {
                assert!(declined.iter().all(|key| !given.contains(key)));
                cluster.settled(|report| lacks(report) == PLACES).unwrap();
                now = 31_000;
                cluster.clock.store(now, Ordering::Relaxed);
                cluster.status().unwrap();
            }
        }
        cluster.settled(|report| report.work.is_empty()).unwrap();
        assert!(open(&mut peer), "the leader closed the connection");
    });
    cluster.shutdown()?;
    Ok(())
}

/// The transfers for the leader and the copies for a new recipient wait in
/// one queue.
#[test]
fn transfers_and_copies_share_the_places_of_a_holder() -> Result<()> {
    const SPACES: u64 = 40;
    let mut cluster = holders("keys-many-of-both")?;
    cluster.fill(SPACES)?;
    let gateway = cluster.rt.gateway();
    let id = cluster.custodian.record.unredacted.id;
    io_runtime().block_on(async {
        let mut peer = tunnel(&gateway, id).await;
        cluster.rotate().unwrap();
        let widened = cluster.widen().unwrap();
        let (mut copied, mut given) = (0, 0);
        let deadline = std::time::Instant::now() + WAIT;
        while !cluster.status().unwrap().work.is_empty() {
            assert!(std::time::Instant::now() < deadline, "{copied} {given}");
            let asked = burst(&mut peer).await;
            assert!(asked.len() <= PLACES, "{} requests are open", asked.len());
            for (id, message) in asked {
                match message {
                    External::RewrapCustody(msg::RewrapCustody::Request(request)) => {
                        copied += 1;
                        let write = cluster.custodian.rewrap(&request, &widened.state, 0);
                        send(&peer, id, msg::RewrapCustody::Write(write)).await;
                    }
                    External::TransferCustody(msg::TransferCustody::Request(request)) => {
                        given += 1;
                        let transfer = cluster.custodian.transfer(&request, &widened);
                        send(&peer, id, msg::TransferCustody::Result(transfer)).await;
                    }
                    other => panic!("unexpected {other:?}"),
                }
            }
        }
        assert!(copied >= PLACES);
        assert_eq!(given, SPACES);
        assert!(open(&mut peer), "the leader closed the connection");
    });
    cluster.shutdown()?;
    Ok(())
}

/// The leader does not hold the keys and relays each request to the one
/// holder that is connected.
#[test]
fn many_requests_of_a_joining_custodian_leave_the_holder_its_connection() -> Result<()> {
    const SPACES: u64 = 40;
    let mut cluster = holders("keys-many-joins")?;
    cluster.fill(SPACES)?;
    let gateway = cluster.rt.gateway();
    let id = cluster.custodian.record.unredacted.id;
    let seed = MachineKeys::from_file(&[8; 128]).unwrap();
    let joining = accepted(cluster.rt.application(0), cluster.alice, &seed, 2)?;
    let node = joining.unredacted.id;
    let mut principal = 0;
    let position = decide(cluster.rt.application(0), *A, |proposal| {
        principal = proposal.create_principal(seed.principal_key());
        let spaces = CustodyEntitlementSelectors::AllSpaces(AllSpaces {});
        proposal.set_entitlement(principal, vec![spaces]);
    })?;
    let entitlement = control::entitlement(&position.state, principal).unwrap();
    let signer = seed.signer();
    let request = |key: &CustodialKey| {
        let seat = auth::custodian::Seat {
            cluster: *A,
            principal,
            suite: CustodySuite::Standard,
            entitlement: entitlement.value.id,
            key,
        };
        let receiver = custody::Receiver::new().unwrap();
        let request = seat.request(&receiver, position.control_head, &signer);
        Exchange::Node(runtime::NodeRequest::Acquire(request.unwrap()))
    };
    io_runtime().block_on(async {
        let mut peer = tunnel(&gateway, id).await;
        let app = cluster.rt.application(0);
        let member = app.connect_member(*A, node).unwrap();
        let held = &cluster.custodian.held;
        let mut wanted: Vec<_> = held.iter().map(|held| &held.custody.key).collect();
        let mut exchange = 0;
        while !wanted.is_empty() {
            let mut requests = std::collections::BTreeMap::new();
            for key in wanted.drain(..) {
                exchange += 1;
                app.open(member, ExchangeId(exchange), request(key))
                    .unwrap();
                requests.insert(exchange, key);
            }
            let asked = burst(&mut peer).await;
            assert!(!asked.is_empty());
            assert!(asked.len() <= PLACES, "{} requests are open", asked.len());
            // The holder refuses the first requests and has its places again.
            let refuses = exchange == SPACES;
            let mut offered = if refuses { 0 } else { asked.len() };
            for (id, message) in asked {
                let External::TransferCustody(msg::TransferCustody::Request(request)) = message
                else {
                    panic!("unexpected {message:?}")
                };
                let answer = if refuses {
                    msg::TransferCustody::Refused(not_yet())
                } else {
                    msg::TransferCustody::Result(cluster.custodian.transfer(&request, &position))
                };
                send(&peer, id, answer).await;
            }
            while !requests.is_empty() {
                let Output::Send {
                    message: Message::Reply { id, result },
                    ..
                } = next_output(app)
                else {
                    panic!("the leader closed the connection")
                };
                let key = requests.remove(&id.0).unwrap();
                match result.unwrap() {
                    Reply::JoinOffer(offer) => {
                        assert_eq!(offer.custody.key, *key);
                        offered -= 1;
                    }
                    Reply::RetryCustody(_) => wanted.push(key),
                    other => panic!("unexpected {other:?}"),
                }
            }
            assert_eq!(offered, 0);
        }
        assert!(open(&mut peer), "the leader closed the connection");
    });
    cluster.shutdown()?;
    Ok(())
}

/// The leader holds the keys of a space and of the ingress by its
/// entitlement, and the leader scope by its role.
#[test]
fn a_leader_drops_the_keys_that_its_entitlement_no_longer_covers() -> Result<()> {
    let dir = directory("keys-withdrawn")?;
    let store = dir.0.join("custody");
    let host = host_with(restarted(LEADER.clone(), CustodySuite::Standard, &store));
    let (mut rt, thread, _) = start_on(&dir, host, true, operator_services(), &[*A])?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    app_request(app, alice, 2, Exchange::Write(create_space("apps")))?;
    let deadline = std::time::Instant::now() + WAIT;
    let before = loop {
        let before = inventory(app, *A)?;
        if before.keys.len() == 3 && before.keys.iter().all(|key| key.public_key().is_some()) {
            break before;
        }
        assert!(std::time::Instant::now() < deadline, "a key is not minted");
        thread::sleep(Duration::from_millis(20));
    };
    let file = |scope| {
        let key = before.keys.iter().find(|key| key.scope() == scope);
        let point = key.unwrap().public_key().unwrap();
        store.join(hex::encode(point))
    };
    let space = file(KeyScope::Space(SpaceNumber(1)));
    let (ingress, leader) = (file(KeyScope::Ingress), file(KeyScope::Leader));
    assert!(space.exists() && ingress.exists() && leader.exists());

    let principal = members::leader_principal();
    decide(app, *A, |proposal| {
        let scope = KeyScope::Ingress.into();
        proposal.set_entitlement(
            principal,
            vec![CustodyEntitlementSelectors::ExactScope(ExactScope {
                scope,
            })],
        );
    })?;
    assert!(!space.exists() && ingress.exists() && leader.exists());
    decide(app, *A, |proposal| {
        proposal.set_entitlement(principal, vec![]);
    })?;
    assert!(!space.exists() && !ingress.exists() && leader.exists());
    position(app, *A)?;
    rt.shutdown()?;
    thread.join().unwrap();

    let e = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
    let stated = e.reported_material(1)?.unwrap();
    assert_eq!(
        stated.private_keys,
        [e.current_key(KeyScope::Leader)?.id],
        "the leader reports the keys it still holds"
    );
    assert_eq!(stated.guard_keys, [1]);
    e.close()?;
    Ok(())
}

/// Under TDH2a the leader holds both shares of its own pair, and the end
/// of its entitlement retires the pair.
#[test]
fn a_leader_drops_both_shares_of_a_pair_that_its_entitlement_lost() -> Result<()> {
    let dir = directory("keys-withdrawn-pair")?;
    let store = dir.0.join("custody");
    let host = host_with(restarted(LEADER.clone(), CustodySuite::Tdh2a, &store));
    let (mut rt, thread, _) = start_on(&dir, host, true, operator_services(), &[*A])?;
    let app = rt.application(0);
    let shares = || {
        let files = fs::read_dir(&store).unwrap().map(|file| file.unwrap());
        files.filter(|file| file.file_name().len() == 64).count()
    };
    let deadline = std::time::Instant::now() + WAIT;
    // The pairs of the ingress and of the leader scope.
    while shares() < 4 {
        assert!(std::time::Instant::now() < deadline, "a key is not minted");
        thread::sleep(Duration::from_millis(20));
    }
    position(app, *A)?;
    decide(app, *A, |proposal| {
        proposal.set_entitlement(members::leader_principal(), vec![]);
    })?;
    assert_eq!(shares(), 2);
    rt.shutdown()?;
    thread.join().unwrap();
    Ok(())
}
