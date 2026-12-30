use super::*;
use datamodel::{Record, authorisation::Facts};
use projection::authorisation::{AuthorisationScope, Publication};

fn change(value: Mutation) -> Operation {
    Operation {
        signing_context_hint: None,
        header: user_header(submission::ENTITY_WRITES),
        changes: vec![value.into()],
        signature: None,
    }
}

fn account(space: u64, name: &str) -> Operation {
    change(Mutation::Create(
        SpaceServiceAccount {
            id: 0,
            space_id: SpaceNumber(space),
            name: Label(name.into()),
        }
        .into(),
    ))
}

fn publish(committer: &mut Committer<()>, batch: Vec<Operation>) -> Result<()> {
    let host = TestHost::default();
    committer.run(
        *A,
        |e| {
            if e.head().unwrap().block_seq.0 == 1 {
                e.start_primary(1, 1, 1)?;
            }
            for operation in batch {
                e.submit(1, Caller::UserSession(88), operation)?;
            }
            Ok(())
        },
        |p| host.sign(*A, p),
    )?;
    committer.wait()?.unwrap();
    Ok(())
}

fn pin(e: &Engine) -> datamodel::control::BlockReference {
    let h = e.head().unwrap();
    engine::control::reference(h.block_seq.0, &h.seal)
}

#[test]
fn scoped_delivery_rechecks_access_and_skips_busy_unrelated_spaces() -> Result<()> {
    let (dir, log, mut configs, worker) = tenants("scoped-delivery", &[*A])?;
    let mut committer = Committer::new(log);
    committer.attach(*A, configs.pop().unwrap().engine, |id, block| {
        TestHost::default().verify(id, block)
    })?;
    publish(
        &mut committer,
        vec![create_space("first"), create_space("second")],
    )?;
    publish(
        &mut committer,
        vec![change(recover_space(1)), change(recover_space(2))],
    )?;
    let mut cursor = AuthorisationScope::default();
    let alice = Caller::UserSession(88);
    let e = committer.ready(&A).unwrap();
    let Publication::Update(snapshot) = cursor.publish(e, &e.permissions(alice, 1)?, 1) else {
        panic!()
    };
    let mut facts = Facts::new();
    assert!(snapshot.install(&pin(e), 1, None, &mut facts));
    assert_eq!(facts.len(), 1);
    assert_eq!(snapshot.changes.len(), 1);
    let first = snapshot.evidence.head;
    for group in 0..4 {
        publish(
            &mut committer,
            (0..25)
                .map(|item| account(2, &format!("account-{group}-{item}")))
                .collect(),
        )?;
        let e = committer.ready(&A).unwrap();
        assert_eq!(
            cursor.publish(e, &e.permissions(alice, 1)?, 1),
            Publication::Unchanged
        );
    }
    publish(&mut committer, vec![account(1, "local")])?;
    let e = committer.ready(&A).unwrap();
    assert_eq!(e.authorisation_head(2).seq, 101);
    let Publication::Update(delta) = cursor.publish(e, &e.permissions(alice, 1)?, 1) else {
        panic!()
    };
    assert_eq!(delta.changes.len(), 1);
    let evidence_bytes =
        delta.evidence.anchor.encoded().len() + delta.evidence.head.encoded().len();
    eprintln!("Two live spaces, {evidence_bytes} bytes of anchor and selected head");
    let mut omitted = delta.clone();
    omitted.changes.clear();
    assert!(!omitted.install(&pin(e), 1, Some(&first), &mut facts));
    assert!(!delta.install(&pin(e), 2, Some(&first), &mut facts));
    assert_eq!(facts.len(), 1);
    assert!(delta.install(&pin(e), 1, Some(&first), &mut facts));
    assert_eq!(facts, *e.authorisation_facts(1));
    assert!(!delta.install(&pin(e), 1, Some(&first), &mut facts));
    let mut reconnect = AuthorisationScope::default();
    let Publication::Update(full) = reconnect.publish(e, &e.permissions(alice, 1)?, 1) else {
        panic!()
    };
    assert_eq!(full.previous, None);
    let mut caught_up = Facts::new();
    assert!(full.install(&pin(e), 1, None, &mut caught_up));
    assert_eq!(caught_up, facts);
    let start = Instant::now();
    committer.detach(&A).close()?;
    let restored = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
    let elapsed = start.elapsed();
    assert_eq!(restored.authorisation_head(1), delta.evidence.head);
    assert_eq!(restored.authorisation_head(2).seq, 101);
    eprintln!("Close, reopen and rebuild indexes and commitments in {elapsed:?}");
    committer.attach(*A, restored, |id, block| {
        TestHost::default().verify(id, block)
    })?;
    committer.run(
        *A,
        |e| {
            e.fixture_unsigned = true;
            e.start_primary(1, 1, 1)
        },
        |p| TestHost::default().sign(*A, p),
    )?;
    // Alice keeps her access while Bob gains and then loses a grant.
    let previous = delta.evidence.head;
    publish(&mut committer, vec![change(appoint_space_admin(1, 10))])?;
    let e = committer.ready(&A).unwrap();
    let Publication::Update(added) = cursor.publish(e, &e.permissions(alice, 1)?, 1) else {
        panic!()
    };
    assert!(added.install(&pin(e), 1, Some(&previous), &mut facts));
    let mut grant = e.latest::<SpaceGrant>(3)?.unwrap().value.unwrap();
    grant.disabled = true;
    publish(
        &mut committer,
        vec![
            change(Mutation::Update {
                entity: grant.into(),
                version: 2,
            }),
            change(Mutation::Delete {
                entity_type: engine::EntityType::SpaceGrant,
                id: 3,
                version: 3,
            }),
        ],
    )?;
    let e = committer.ready(&A).unwrap();
    let Publication::Update(removed) = cursor.publish(e, &e.permissions(alice, 1)?, 1) else {
        panic!()
    };
    let before = &added.evidence.head;
    assert_eq!(removed.evidence.head.seq, before.seq + 2);
    assert_eq!(removed.changes.len(), 1);
    let mut omitted = removed.clone();
    omitted.changes.clear();
    assert!(!omitted.install(&pin(e), 1, Some(before), &mut facts));
    assert!(removed.install(&pin(e), 1, Some(before), &mut facts));
    assert_eq!(facts, caught_up);

    publish(
        &mut committer,
        vec![change(Mutation::Delete {
            entity_type: engine::EntityType::SpaceGrant,
            id: 1,
            version: 2,
        })],
    )?;
    let e = committer.ready(&A).unwrap();
    assert_eq!(
        cursor.publish(e, &e.permissions(alice, 1)?, 1),
        Publication::Withdrawn
    );
    committer.detach(&A).close()?;
    drop(committer);
    worker.join().unwrap();
    Ok(())
}
