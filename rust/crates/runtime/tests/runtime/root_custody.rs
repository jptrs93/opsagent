//! The root grants an entitlement to the principal of a second node where
//! the cluster has no custodian, then stands in for the holder that is
//! gone.
use super::*;
use datamodel::protocols::{CustodySourceHolder as By, KeyWork, KeyWorkKind, KeyWorkMaterial};
use runtime::node_subscription::Data;

#[test]
fn an_entitlement_granted_to_a_second_node_leads_to_its_standard_acquire() -> Result<()> {
    entitle_second_node("entitle-standard", CustodySuite::Standard, false)
}

#[test]
fn an_entitlement_granted_to_a_second_node_leads_to_its_threshold_acquire() -> Result<()> {
    entitle_second_node("entitle-threshold", CustodySuite::Tdh2a, false)
}

#[test]
fn the_root_gives_a_standard_custodian_the_keys_nobody_else_holds() -> Result<()> {
    entitle_second_node("restore-standard", CustodySuite::Standard, true)
}

#[test]
fn the_root_gives_a_threshold_custodian_the_keys_nobody_else_holds() -> Result<()> {
    entitle_second_node("restore-threshold", CustodySuite::Tdh2a, true)
}

fn work(kind: KeyWorkKind, principal_id: Option<u32>, keys: &[CustodialKey]) -> Vec<KeyWork> {
    let item = |key: &CustodialKey| KeyWork {
        kind,
        principal_id,
        material: KeyWorkMaterial::CustodialKeyId(key.id),
    };
    keys.iter().map(item).collect()
}

fn entitle_second_node(name: &str, suite: CustodySuite, restore: bool) -> Result<()> {
    let dir = directory(name)?;
    let host = host_with(NodeKeys::new(LEADER.clone(), suite));
    host.managed.store(true, Ordering::Relaxed);
    let (mut rt, thread) = start_for(&dir, host, true, operator_services(), &[*A])?;
    let (op, web) = operator(&mut rt, *A, fixture_root());
    let op = Arc::new(op);
    let io = rt.io_handle().clone();
    let alice = admin(rt.application(0), *A)?;
    app_request(
        rt.application(0),
        alice,
        2,
        Exchange::Write(create_space("apps")),
    )?;
    let seed = Seed::from_file(&[7; 32]).unwrap();
    let key = seed.principal_key();
    let record = accepted(rt.application(0), alice, &seed, 1)?;
    let node = record.unredacted.id;

    let pending = [
        pending_key(1, KeyScope::Ingress),
        pending_key(3, KeyScope::Space(SpaceNumber(1))),
    ];
    let before = inventory(rt.application(0), *A)?;
    assert_eq!(
        before.work,
        work(KeyWorkKind::NeedsOperator, None, &pending)
    );
    assert!(
        before
            .keys
            .iter()
            .all(|key| key.scope() == KeyScope::Leader)
    );
    let member = rt.application(1).connect_member(*A, node)?;
    let first = member_stream(rt.application(1), member)?;
    assert!(matches!(first, Data::Projection(frame, None) if frame.snapshot));

    let selectors = all_scopes();
    let decided = op.decide(&[], |proposal, _| {
        let principal = proposal.create_principal(key.clone());
        proposal.set_entitlement(principal, selectors);
        Ok(())
    });
    io.block_on(decided).unwrap();
    let position = position(rt.application(0), *A)?;
    assert_eq!(position.control_seq, 2);
    let principal = control::principal_by_key(&position.state, &key).unwrap().id;
    let leader = control::leader(&position.state).id;
    assert!(control::entitlement(&position.state, leader).is_none());
    for key in &pending {
        assert!(control::may_hold(
            &position.state,
            principal,
            &key.scope.kind
        ));
    }
    // The decision changes the mode of the node, so the leader ends its
    // projection stream. The node comes back on the redacted stream.
    let entitled = inventory(rt.application(0), *A)?;
    assert_eq!(
        entitled.work,
        work(KeyWorkKind::Acquire, Some(principal), &pending)
    );
    loop {
        match next_output(rt.application(1)) {
            Output::Close { connection } if connection == member => break,
            Output::Send {
                message:
                    Message::Reply {
                        result: Ok(Reply::NodeData(_)),
                        ..
                    },
                ..
            } => {}
            other => panic!("unexpected {other:?}"),
        }
    }
    rt.application(1).disconnect(member)?;
    let member = rt.application(1).connect_member(*A, node)?;
    let first = member_stream(rt.application(1), member)?;
    assert!(matches!(first, Data::Replay(_)));

    let mut custodian = Custodian {
        seed,
        record,
        version: 3,
        principal,
        suite,
        connection: member,
        exchange: 10,
        held: vec![],
    };
    custodian.record.unredacted.principal_id = Some(principal);
    for key in &pending {
        custodian.acquire(rt.application(1), &position, key, 0)?;
    }
    let task = if restore {
        let lost = std::mem::take(&mut custodian.held);
        let task = io.spawn({
            let op = op.clone();
            async move { op.restore_custody(principal).await }
        });
        let established = io.block_on(op.inventory()).unwrap();
        for lost in lost {
            let id = lost.custody.key.id;
            let key = established.keys.iter().find(|k| k.id == id).unwrap();
            custodian.acquire(rt.application(1), &position, key, 0)?;
            let held = custodian.held.last().unwrap();
            match held.source.holder {
                By::CustodyEntitlementId(_) => {
                    assert_eq!(Some(held.share.public()), key.public_key());
                    assert_eq!(held.share.public(), lost.share.public());
                }
                By::CustodianPairId(_) => {
                    assert_ne!(held.share.public(), lost.share.public());
                    assert_ne!(held.source, lost.source);
                }
                By::LeaderAndStandbys(_) => panic!("wrong source"),
            }
        }
        Some(task)
    } else {
        None
    };
    custodian.report(rt.application(1), 0)?;
    if let Some(task) = task {
        assert_eq!(io.block_on(task).unwrap().unwrap(), 2);
        assert_eq!(io.block_on(op.restore_custody(principal)).unwrap(), 0);
    }
    let done = inventory(rt.application(0), *A)?;
    assert!(done.work.is_empty());
    assert_eq!(done.keys.len(), 3);
    for key in &pending {
        let covered = done.coverage.keys.iter().find(|k| k.key_id == key.id);
        assert!(covered.unwrap().current);
    }
    web.abort();
    rt.shutdown()?;
    thread.join().unwrap();
    Ok(())
}
