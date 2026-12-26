use super::*;
use datamodel::custody::Scope;

pub(super) fn key(id: u64, space: Option<u64>, epoch: u64) -> CustodialKey {
    CustodialKey {
        id,
        scope: space
            .map_or(Scope::Ingress, |s| Scope::Space(SpaceNumber(s)))
            .into(),
        epoch: PositiveU64(epoch),
        state: CustodialKeyState::Pending(Pending {}),
    }
}

pub(super) fn established(mut key: CustodialKey) -> CustodialKey {
    key.state = CustodialKeyState::Established(Established {
        public_key: [9; 32],
    });
    key
}

#[test]
fn the_leader_cannot_substitute_a_custodial_epoch_or_its_scope() -> Result<()> {
    let mut c = start_from(
        &custodian_founding(WriteTrust::VerifiedWrites),
        Some(config()),
    )?;
    let first = key(1, None, 1);
    // A rotation reserves the epoch after an established one, never the
    // first epoch of a scope.
    let opening = c.signed(ROTATE_CUSTODIAL_KEYS, vec![create(first.clone())], 5);
    assert!(matches!(c.push(&[opening]), Err(Error::Denied)));
    let [contribution, establish] = c.mint(
        CustodySuite::Standard,
        first.clone(),
        c.leader_holder(),
        (1, 2),
        1,
    );
    c.push(&[
        event(
            system::PREPARE_CUSTODY,
            Kind::Node,
            1,
            vec![create(first.clone())],
        ),
        contribution,
        establish,
    ])?;
    let next = key(2, None, 2);
    let signed = c.signed(ROTATE_CUSTODIAL_KEYS, vec![create(next.clone())], 5);
    for bad in [
        event(
            system::PREPARE_CUSTODY,
            Kind::Node,
            1,
            vec![create(next.clone())],
        ),
        c.signed(ENTITY_WRITES, vec![create(next.clone())], 5),
        c.signed(ROTATE_CUSTODIAL_KEYS, vec![create(key(3, None, 2))], 5),
        c.signed(ROTATE_CUSTODIAL_KEYS, vec![create(key(2, None, 3))], 5),
        c.signed(ROTATE_CUSTODIAL_KEYS, vec![create(key(2, Some(1), 2))], 5),
        c.signed(
            ROTATE_CUSTODIAL_KEYS,
            vec![create(established(next.clone()))],
            5,
        ),
        c.signed(
            ROTATE_CUSTODIAL_KEYS,
            vec![create(next.clone()), create(issuer_session())],
            5,
        ),
        c.signed(ROTATE_CUSTODIAL_KEYS, vec![create(next.clone())], 4),
    ] {
        assert!(c.push(&[bad]).is_err());
    }
    let third = c.signed(ROTATE_CUSTODIAL_KEYS, vec![create(key(3, None, 3))], 5);
    assert!(c.push(&[signed.clone(), third]).is_err());

    let mut scoped = permissions::admin_grant(1, 1);
    for rule in permissions::rules_mut(&mut scoped) {
        if let AuthzRuleKind::AuthzCustodyRule(r) = &mut rule.kind {
            r.spaces = AuthzCustodyRuleSpaces::AuthzAllSpaces(AuthzAllSpaces {});
        }
    }
    let restrict = c.signed(ENTITY_WRITES, vec![update(scoped, 2)], 4);
    assert!(matches!(
        c.push(&[restrict, signed.clone()]),
        Err(Error::Denied)
    ));
    c.push(&[signed])
}

pub(super) fn rotate(
    engine: &mut Engine,
    c: &Chain,
    log: &mut SignedLog,
    verifier: &mut CoreVerifier,
) -> Result<()> {
    let caller = Caller::UserSession(1);
    let rotate = |k| submit(c.signed(ROTATE_CUSTODIAL_KEYS, vec![create(k)], 5));
    let proposed = key(0, Some(1), 2);
    assert!(engine.submit(23, caller, rotate(proposed.clone())).is_err());
    // The leader mints the first epoch of space 1 as its custodian.
    engine.write(23, |w| establish_key_as(w, 1, &pair(2)))?;
    let block = engine.commit(log)?.unwrap();
    verifier.apply(&CoreStreamFrame::from_block(&block))?;
    let first = engine.current_key(Scope::Space(SpaceNumber(1)))?;
    assert_eq!(first.id, 1);
    let mut unsigned = rotate(proposed.clone());
    unsigned.signature = None;
    for bad in [
        unsigned,
        rotate(key(3, Some(1), 2)),
        rotate(key(0, Some(1), 3)),
        rotate(key(0, None, 1)),
        rotate(established(proposed.clone())),
        submit(c.signed(ENTITY_WRITES, vec![create(proposed.clone())], 5)),
    ] {
        assert!(engine.submit(23, caller, bad).is_err());
    }
    let receipt = engine.submit(23, caller, rotate(proposed))?;
    assert_eq!(receipt[0].entity_id, 3);
    assert!(
        engine
            .submit(23, caller, rotate(key(0, Some(1), 3)))
            .is_err()
    );
    let block = engine.commit(log)?.unwrap();
    assert_eq!(block.writes.len(), 1);
    verifier.apply(&CoreStreamFrame::from_block(&block))?;
    assert!(matches!(
        engine.current_key(Scope::Space(SpaceNumber(1))),
        Err(Error::Unavailable)
    ));
    assert_eq!(
        engine.latest::<CustodialKey>(1)?.unwrap().value,
        Some(first)
    );
    assert_eq!(
        engine.latest::<CustodialKey>(3)?.unwrap().value,
        Some(key(3, Some(1), 2))
    );
    let (_file, mut replica) = fresh_engine(if !block.seal.signature.is_empty() {
        "custodial-verified"
    } else {
        "custodial-trusted"
    });
    for b in &log.1[..log.1.len() - 1] {
        replica.replay(b)?;
    }
    let mut wrong = block.clone();
    wrong.writes[0].signature = None;
    assert!(matches!(replica.verify_next(&wrong), Err(Error::Denied)));
    replica.replay(&block)
}

pub(super) fn rotate_guard(
    engine: &mut Engine,
    c: &Chain,
    log: &mut SignedLog,
    verifier: &mut CoreVerifier,
) -> Result<()> {
    let caller = Caller::UserSession(1);
    let guard = |id, version, commitment| GuardKey {
        id,
        version: PositiveU32(version),
        commitment,
    };
    let rotate = |k| submit(c.signed(ROTATE_GUARD_KEY, vec![create(k)], 5));
    let mut unsigned = rotate(guard(0, 2, None));
    unsigned.signature = None;
    for bad in [
        unsigned,
        rotate(guard(2, 2, None)),
        rotate(guard(0, 3, None)),
        rotate(guard(0, 2, Some([7; 32]))),
        submit(c.signed(ENTITY_WRITES, vec![create(guard(0, 2, None))], 5)),
    ] {
        assert!(engine.submit(23, caller, bad).is_err());
    }
    let receipt = engine.submit(23, caller, rotate(guard(0, 2, None)))?;
    assert_eq!(receipt[0].entity_id, 2);
    assert!(matches!(
        engine.submit(23, caller, rotate(guard(0, 3, None))),
        Err(Error::Law(&law::GUARD_KEY_NEXT_VERSION))
    ));
    let block = engine.commit(log)?.unwrap();
    assert_eq!(block.writes.len(), 1);
    verifier.apply(&CoreStreamFrame::from_block(&block))?;
    // Values keep the established version until the leader has the next.
    assert_eq!(engine.guard_key()?.version, PositiveU32(1));
    assert_eq!(engine.pending_guard_key()?, Some(guard(2, 2, None)));

    let bytes = || NonEmptyBytes(vec![5; 32]);
    let wrap = SealedCopy {
        encapsulation: bytes(),
        nonce: bytes(),
        ciphertext: bytes(),
    };
    engine.establish_guard_key(23, 2, [7; 32], wrap.clone())?;
    let block = engine.commit(log)?.unwrap();
    // The write that establishes a version holds its one copy, for the
    // current guard recipient.
    let (recipient, _) = engine.guard_recipient();
    let copy = |guard_key_id, recipient: &WrappingKeyRef| {
        create(GuardKeyRecovery::from(LogicalGuardKeyRecovery {
            id: 2,
            guard_key_id,
            recipient: recipient.clone(),
            wrap: wrap.clone(),
        }))
        .into()
    };
    assert_eq!(block.writes[0].mutations[1], copy(2, &recipient));
    let (_file, mut replica) = fresh_engine(if !block.seal.signature.is_empty() {
        "guard-verified"
    } else {
        "guard-trusted"
    });
    for b in &log.1[..log.1.len() - 1] {
        replica.replay(b)?;
    }
    let mut stale = recipient.clone();
    stale.version.0 += 1;
    let (custody, _) = engine.custody_recipient();
    for (wrong, law) in [
        (copy(1, &recipient), &law::GUARD_KEY_RECOVERY),
        (copy(2, &stale), &law::RECOVERY_COVERAGE_CURRENT_RECIPIENT),
        (copy(2, &custody), &law::RECOVERY_COVERAGE_CURRENT_RECIPIENT),
    ] {
        let mut altered = block.clone();
        altered.writes[0].mutations[1] = wrong;
        assert!(matches!(replica.verify_next(&altered), Err(Error::Law(l)) if l == law));
        let frame = log.altered(|b| *b = altered);
        assert!(matches!(verifier.apply(&frame), Err(Error::Law(l)) if l == law));
    }
    let unheld = log.altered(|b| {
        b.writes[0].mutations.pop();
    });
    assert!(verifier.apply(&unheld).is_err());
    verifier.apply(&CoreStreamFrame::from_block(&block))?;
    assert_eq!(engine.guard_key()?, guard(2, 2, Some([7; 32])));
    assert_eq!(engine.pending_guard_key()?, None);

    // Another operation cannot establish the version.
    let mut wrong = block.clone();
    wrong.writes[0].header.operation_id = system::RENEW_PRIMARY_CERTIFICATE;
    assert!(replica.verify_next(&wrong).is_err());
    replica.replay(&block)
}

#[test]
fn rotation_stops_old_seals_immediately_but_preserves_placements() -> Result<()> {
    let (_file, mut e) = File::create("custodial-seals");
    let mut w = e.open_block(1, 23)?;
    fixture_vault(&mut w)?;
    let mut secret = Secret::from(LogicalSecret {
        id: 1,
        key: FileName("old".into()),
        directory_id: None,
        space_id: Some(SpaceNumber(1)),
        sealed: Some(crate::tests::content(Some(SpaceNumber(1)))),
    });
    fixture(&mut w, vec![create(secret.clone())])?;
    w.commit(&mut Log::default())?;

    let mut w = e.open_block(1, 24)?;
    let second = key(4, Some(1), 2);
    fixture(&mut w, vec![create(second.clone())])?;
    secret.unredacted.key = FileName("renamed".into());
    let change = w.prepare_changes([update(secret.clone(), 2)])?;
    w.check_seal_versions(SECRET_PLACEMENT, &change)?;
    assert!(matches!(
        w.check_seal_versions(SECRET_VALUE, &change),
        Err(Error::Law(&law::SECRET_KEY_EPOCH))
    ));
    fixture(&mut w, vec![update(established(second), 2)])?;
    w.check_seal_versions(SECRET_PLACEMENT, &change)?;
    assert!(matches!(
        w.check_seal_versions(SECRET_VALUE, &change),
        Err(Error::Law(&law::SECRET_KEY_EPOCH))
    ));
    let Some(s) = &mut secret.redacted.sealed else {
        unreachable!()
    };
    s.key_id = 4;
    let change = w.prepare_changes([update(secret, 2)])?;
    assert!(w.check_seal_versions(SECRET_PLACEMENT, &change).is_err());
    w.check_seal_versions(SECRET_VALUE, &change)
}

#[test]
fn only_a_lost_scope_under_standard_reserves_the_next_epoch() -> Result<()> {
    use datamodel::control::{
        CustodyEntitlementSelectors, CustodyScopeId, CustodyScopeIdKind, ExactScope, IngressScope,
    };
    let ingress = || {
        vec![CustodyEntitlementSelectors::ExactScope(ExactScope {
            scope: CustodyScopeId {
                kind: CustodyScopeIdKind::IngressScope(IngressScope {}),
            },
        })]
    };
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        let mut settings = config();
        settings.unredacted.custody_suite = suite;
        let mut c = start_configured(Some(settings), WriteTrust::VerifiedWrites)?;
        let mut node = enrolled_worker(&mut c)?;
        let custodian = crate::control::principal_key(&node.unredacted.signing_key);
        let entitle = c.decision(|d| {
            let principal = d.create_principal(custodian);
            d.create_entitlement(principal, ingress());
        });
        node.unredacted.principal_id = Some(3);
        c.push(&[c.applies(entitle, vec![update(node.clone(), 3)])])?;
        let first = key(1, None, 1);
        let held = ::control::entitlement(&c.control.state, 3)
            .unwrap()
            .value
            .id;
        let holder = datamodel::custody::Holder::Entitlement(held);
        let [contribution, establish] = c.mint(suite, first.clone(), holder, (2, 7), 1);
        c.push(&[
            event(
                system::PREPARE_CUSTODY,
                Kind::Node,
                1,
                vec![create(first.clone())],
            ),
            contribution,
            establish,
        ])?;
        // The leader reserves the first epoch of a scope and no later one.
        let next = key(2, None, 2);
        let reserve = event(
            system::PREPARE_CUSTODY,
            Kind::Node,
            1,
            vec![create(next.clone())],
        );
        assert!(matches!(c.push(&[reserve]), Err(Error::Denied)));
        // A decision that takes no scope from an entitlement reserves none.
        let other = c.decision(|d| {
            d.create_principal(cluster::signing_key(&pair(40)));
        });
        assert!(matches!(
            c.push(&[c.applies(other.clone(), vec![create(next.clone())])]),
            Err(Error::Law(&law::CONTROL_EFFECTS_COMPLETE))
        ));
        c.push(&[c.applies(other, vec![])])?;
        let lose = c.decision(|d| d.delete_entitlement(3));
        // Under TDH2a the pair of the entitlement for the scope goes.
        let retired = Delete {
            entity_type: EntityType::CustodianPair,
            id: 1,
            version: 2,
        };
        let (accepted, refused) = match suite {
            CustodySuite::Standard => (
                c.applies(lose.clone(), vec![create(next.clone())]),
                c.applies(lose, vec![]),
            ),
            CustodySuite::Tdh2a => (
                c.applies(lose.clone(), vec![retired]),
                c.applies(lose, vec![create(next.clone())]),
            ),
        };
        assert!(matches!(
            c.push(&[refused]),
            Err(Error::Law(&law::CONTROL_EFFECTS_COMPLETE))
        ));
        c.push(&[accepted])?;
    }
    Ok(())
}
