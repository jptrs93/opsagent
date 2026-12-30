use super::super::edge_tests::{recv, reply, send};
use super::*;
use ::client::{Message as External, msg, payload as p};
use datamodel::operation_id::cluster as operation;
use runtime::{
    Observation, Peer,
    limits::{Limits, Rate},
    observability::*,
    wire::{Command, Connection, Gateway},
};

fn none(burst: f64) -> Rate {
    Rate {
        burst,
        per_second: 0.0,
    }
}

/// A primary whose node is member 1, with a worker as member 2.
fn two_members(
    name: &str,
    limits: Limits,
) -> Result<(Directory, Runtime, thread::JoinHandle<()>, ConnectionId)> {
    let dir = directory(name)?;
    let mut host = host_with(NodeKeys::new(LEADER.clone(), CustodySuite::Tdh2a));
    host.settings = Some(cluster::settings(":9443", false));
    let services = runtime::Services {
        limits,
        ..Default::default()
    };
    let (mut rt, worker) = start_with(&dir, host, true, services)?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let guest = app.connect(*A)?;
    let mut node = enroll(app, guest, submit(&MachineKeys::generate().unwrap(), 1))?;
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    node.unredacted.operator.enrolled_time = Some(1);
    node.unredacted.operator.name = Label("worker".into());
    update(app, alice, &node, 2)?;
    Ok((dir, rt, worker, alice))
}

async fn member(g: &Gateway, node: u64) -> Connection {
    let mut c = g.connect(*A, Peer::Member(node)).await.unwrap();
    assert!(matches!(recv(&mut c).await, Command::SetLimit(_)));
    super::super::edge_tests::greet(&mut c).await;
    c
}

// Use equal-sized proposals to exercise the two byte budgets. Admission
// charges the request before the engine checks the operation's mutations.
fn proposal(node: u64, operation_id: u32) -> p::ProposedWrite {
    let mut n = primary();
    n.unredacted.reported.release.as_mut().unwrap().version = SoftwareVersion("2".into());
    p::ProposedWrite {
        signing_context_hint: None,
        header: p::ProposalHeader {
            author_kind: AuthorKind::Node,
            author: node,
            session: None,
            author_time: 0,
            operation_id,
            nonce: p::ProposedWrite::fresh_nonce(),
        },
        mutations: vec![
            Mutation::Update {
                entity: n.into(),
                version: 2,
            }
            .into(),
        ],
        signature: None,
    }
}

fn report(node: u64) -> msg::NodeReport {
    msg::NodeReport::Request(proposal(node, operation::NODE_REPORT))
}

fn statuses(node: u64) -> msg::InstanceStatuses {
    msg::InstanceStatuses::Request(proposal(node, operation::INSTANCE_STATUSES))
}

fn busy(message: External) -> bool {
    use datamodel::wire::OperationErrorRejection::Busy;
    match message {
        External::Connect(msg::Connect::Refused(f))
        | External::IngressKey(msg::IngressKey::Refused(f)) => f.reason == p::Reason::Busy,
        External::NodeReport(msg::NodeReport::Refused(e))
        | External::InstanceStatuses(msg::InstanceStatuses::Refused(e)) => {
            matches!(e.rejection, Busy(_))
        }
        External::IngressKey(_) | External::NodeReport(_) | External::InstanceStatuses(_) => false,
        _ => panic!(),
    }
}

fn ingress_key() -> msg::IngressKey {
    msg::IngressKey::Request(p::Empty {})
}

#[test]
fn a_publication_does_not_displace_the_live_member() -> Result<()> {
    let (_dir, rt, worker, _) = two_members("member-publication", Limits::default())?;
    let g = rt.gateway();
    io_runtime().block_on(async {
        let mut active = member(&g, 1).await;
        send(&active, 1, ingress_key()).await;
        assert!(!busy(reply(&mut active, 1).await));
        let mut publisher = member(&g, 1).await;
        // Even a refused publication used to disconnect the active worker.
        send(
            &publisher,
            1,
            msg::PublishConnectivity::Request(proposal(1, operation::PUBLISH_CONNECTIVITY)),
        )
        .await;
        assert!(matches!(
            reply(&mut publisher, 1).await,
            External::PublishConnectivity(msg::PublishConnectivity::Refused(_))
        ));
        drop(publisher);
        send(&active, 3, ingress_key()).await;
        assert!(!busy(reply(&mut active, 3).await));
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_member_over_its_requests_is_busy_on_every_tunnel_of_its_node_and_alone() -> Result<()> {
    let limits = Limits {
        member_requests: [none(100.0), none(100.0), none(4.0)],
        ..Default::default()
    };
    let (_dir, mut rt, worker, alice) = two_members("member-requests", limits)?;
    let g = rt.gateway();
    let logs = Observation::DeploymentLogs(LogQuery {
        scope: WorkloadFilter {
            component: Some(Component::Agent),
            node_id: Some(1),
            ..Default::default()
        },
        ..Default::default()
    });
    io_runtime().block_on(async {
        let mut first = member(&g, 1).await;
        for id in [1, 3, 5] {
            send(&first, id, ingress_key()).await;
            assert!(!busy(reply(&mut first, id).await));
        }
        send(&first, 7, ingress_key()).await;
        assert!(busy(reply(&mut first, 7).await));

        // Its statuses have their own budget, and its progress and its
        // answer to a query of the primary spend from none.
        send(&first, 9, statuses(1)).await;
        assert!(!busy(reply(&mut first, 9).await));
        let progress = msg::NetworkStatus::Request(p::NetworkProgress {
            applied_seq: 1,
            persisted_seq: 1,
            reconciliation_error: false,
        });
        send(&first, 11, progress).await;
        assert!(matches!(
            reply(&mut first, 11).await,
            External::NetworkStatus(msg::NetworkStatus::Result(_))
        ));
        rt.application(0)
            .open(alice, ExchangeId(3), Exchange::Observe(logs))
            .unwrap();
        let Command::Send(body) = recv(&mut first).await else {
            panic!()
        };
        let query = protocol::Frame::decode(&body).unwrap();
        assert!(matches!(
            query.message,
            External::QueryLogs(msg::QueryLogs::Request(_))
        ));
        let rows = LogResults {
            records: vec![LogRecord {
                message: "ready".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        send(&first, query.id.0, msg::QueryLogs::Result(rows)).await;
        let app = rt.application(0);
        let answered = typed_reply(
            &mut VecDeque::from([next_output(app)]),
            alice,
            ExchangeId(3),
        );
        assert!(matches!(answered, Ok(Reply::DeploymentLogs(rows)) if rows.records().len() == 1));

        // Another member and a user spend from their own.
        let mut other = member(&g, 2).await;
        send(&other, 1, ingress_key()).await;
        assert!(!busy(reply(&mut other, 1).await));
        assert!(app_request(app, alice, 5, Exchange::Head).is_ok());

        // The greeting itself uses the same request budget.
        let mut again = g.connect(*A, Peer::Member(1)).await.unwrap();
        assert!(matches!(recv(&mut again).await, Command::SetLimit(_)));
        assert!(busy(super::super::edge_tests::hello(&mut again).await));
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_member_over_its_write_bytes_is_busy_on_every_tunnel_of_its_node_and_alone() -> Result<()> {
    let length = protocol::Frame {
        id: ExchangeId(1),
        message: report(1).into(),
    }
    .encode()
    .len() as f64;
    let limits = Limits {
        member_write_bytes: [none(length * 1.5); 3],
        ..Default::default()
    };
    let (_dir, mut rt, worker, alice) = two_members("member-write-bytes", limits)?;
    let g = rt.gateway();
    io_runtime().block_on(async {
        let mut first = member(&g, 1).await;
        send(&first, 1, report(1)).await;
        assert!(matches!(
            reply(&mut first, 1).await,
            External::NodeReport(msg::NodeReport::Written(_))
        ));
        send(&first, 3, report(1)).await;
        assert!(busy(reply(&mut first, 3).await));

        // A request that writes nothing and a write of statuses have room.
        send(&first, 5, ingress_key()).await;
        assert!(!busy(reply(&mut first, 5).await));
        send(&first, 7, statuses(1)).await;
        assert!(!busy(reply(&mut first, 7).await));
        send(&first, 9, statuses(1)).await;
        assert!(busy(reply(&mut first, 9).await));

        let mut other = member(&g, 2).await;
        send(&other, 1, report(2)).await;
        assert!(!busy(reply(&mut other, 1).await));
        let app = rt.application(0);
        assert!(app_request(app, alice, 5, Exchange::Write(create_space("workloads"))).is_ok());

        let mut again = member(&g, 1).await;
        send(&again, 1, report(1)).await;
        assert!(busy(reply(&mut again, 1).await));
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_member_over_its_statuses_still_writes_its_report() -> Result<()> {
    let length = protocol::Frame {
        id: ExchangeId(1),
        message: statuses(1).into(),
    }
    .encode()
    .len() as f64;
    let rest = Limits::default().member_write_bytes;
    let limits = Limits {
        member_requests: [none(2.0), none(100.0), none(100.0)],
        member_write_bytes: [none(length * 1.5), rest[1], rest[2]],
        ..Default::default()
    };
    let (_dir, rt, worker, _) = two_members("member-statuses", limits)?;
    let g = rt.gateway();
    io_runtime().block_on(async {
        let mut first = member(&g, 1).await;
        send(&first, 1, statuses(1)).await;
        assert!(!busy(reply(&mut first, 1).await));
        for id in [3, 5, 7] {
            send(&first, id, statuses(1)).await;
            assert!(busy(reply(&mut first, id).await));
        }
        send(&first, 9, report(1)).await;
        assert!(matches!(
            reply(&mut first, 9).await,
            External::NodeReport(msg::NodeReport::Written(_))
        ));
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_member_over_its_tunnels_is_closed_and_another_member_is_not() -> Result<()> {
    let limits = Limits {
        member_connections: none(2.0),
        ..Default::default()
    };
    let (_dir, rt, worker, _) = two_members("member-tunnels", limits)?;
    let g = rt.gateway();
    io_runtime().block_on(async {
        for _ in 0..2 {
            let mut admitted = member(&g, 1).await;
            send(&admitted, 1, ingress_key()).await;
            assert!(!busy(reply(&mut admitted, 1).await));
        }
        let mut refused = g.connect(*A, Peer::Member(1)).await.unwrap();
        loop {
            let next = tokio::time::timeout(Duration::from_secs(5), refused.output.recv());
            match next.await.unwrap() {
                Some(Command::SetLimit(_)) => {}
                Some(Command::Close) | None => break,
                Some(Command::Send(_)) => panic!(),
            }
        }
        let mut other = member(&g, 2).await;
        send(&other, 1, ingress_key()).await;
        assert!(!busy(reply(&mut other, 1).await));
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_member_over_its_write_bytes_cannot_confirm_a_custody_join() -> Result<()> {
    let suite = CustodySuite::Tdh2a;
    let rest = Limits::default().member_write_bytes;
    let limits = Limits {
        member_write_bytes: [rest[0], rest[1], none(300.0)],
        ..Default::default()
    };
    let dir = directory("member-join")?;
    let mut host = host_with(NodeKeys::new(LEADER.clone(), suite));
    host.settings = Some(cluster::settings(":9443", false));
    let services = runtime::Services {
        limits,
        ..Default::default()
    };
    let (mut rt, worker) = start_for(&dir, host, true, services, &[*A])?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let guest = app.connect(*A)?;
    let seed = MachineKeys::generate().unwrap();
    let mut node = enroll(app, guest, submit(&seed, 1))?;
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    node.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &node, 2)?;
    let principal = entitle(app, *A, seed.principal_key(), all_scopes())?;
    app_request(app, alice, 4, Exchange::Write(create_space("payments")))?;
    let current = position(app, *A)?;
    let entitlement = control::entitlement(&current.state, principal)
        .unwrap()
        .value
        .id;
    let g = rt.gateway();
    io_runtime().block_on(async {
        let mut member = member(&g, 2).await;
        let mut confirmed = vec![];
        for id in [1, 3] {
            let (recipient, request) = join_request(
                &seed,
                current.control_head,
                principal,
                entitlement,
                3,
                suite,
            );
            send(&member, id, msg::AcquireCustody::Request(request.clone())).await;
            let External::AcquireCustody(msg::AcquireCustody::Join(offer)) =
                reply(&mut member, id).await
            else {
                panic!()
            };
            let (_, proof) = recipient.accept(principal, &request, &offer).unwrap();
            send(&member, id, msg::AcquireCustody::ConfirmJoin(proof)).await;
            let External::AcquireCustody(answer) = reply(&mut member, id).await else {
                panic!()
            };
            confirmed.push(answer);
        }
        assert!(matches!(confirmed[0], msg::AcquireCustody::Acquired(_)));
        assert!(matches!(
            &confirmed[1],
            msg::AcquireCustody::Refused(f) if f.reason == p::Reason::Busy
        ));
        send(&member, 5, ingress_key()).await;
        assert!(!busy(reply(&mut member, 5).await));
    });
    rt.shutdown()?;
    worker.join().unwrap();
    let e = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
    assert_eq!(e.history::<CustodianPair>(4)?.len(), 1);
    assert!(e.history::<CustodianPair>(5)?.is_empty());
    e.close()?;
    Ok(())
}
