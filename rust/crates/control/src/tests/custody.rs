use super::*;
use datamodel::control::RecoveryPolicy;

#[test]
fn an_entitlement_is_created_extended_cut_back_and_deleted() {
    let founded = start();
    let created = root(&founded, |d| {
        assert_eq!(d.create_entitlement(STANDBY, vec![exact(space(7))]), 2);
    })
    .unwrap();
    let entry = entitlement(&created.state, STANDBY).unwrap();
    assert_eq!((entry.value.id, entry.version.0), (2, 1));
    assert!(may_hold(&created.state, STANDBY, &space(7)));
    assert!(!may_hold(&created.state, STANDBY, &space(8)));
    assert!(!may_hold(&created.state, STANDBY, &ingress()));

    let extended = root(&created, |d| {
        d.update_entitlement(STANDBY, vec![exact(space(7)), exact(space(8))])
    })
    .unwrap();
    let entry = entitlement(&extended.state, STANDBY).unwrap();
    assert_eq!((entry.value.id, entry.version.0), (2, 2));
    assert!(may_hold(&extended.state, STANDBY, &space(8)));
    assert!(
        transition(&created.state, &extended.state)
            .entitlement_losses
            .is_empty()
    );

    let cut = root(&extended, |d| {
        d.update_entitlement(STANDBY, vec![exact(space(8))])
    })
    .unwrap();
    assert_eq!(entitlement(&cut.state, STANDBY).unwrap().version.0, 3);
    assert!(!may_hold(&cut.state, STANDBY, &space(7)));
    assert!(may_hold(&cut.state, STANDBY, &space(8)));
    let losses = transition(&extended.state, &cut.state).entitlement_losses;
    assert_eq!(losses.len(), 1);
    assert_eq!(
        (losses[0].entitlement_id, losses[0].principal_id),
        (2, STANDBY)
    );
    assert!(!losses[0].deleted && !losses[0].all_spaces);
    assert_eq!(losses[0].scopes, [space(7)]);
    assert!(losses[0].lost(&space(7)) && !losses[0].lost(&space(8)));

    let deleted = root(&cut, |d| d.delete_entitlement(STANDBY)).unwrap();
    assert!(entitlement(&deleted.state, STANDBY).is_none());
    assert!(!may_hold(&deleted.state, STANDBY, &space(8)));
    let losses = transition(&cut.state, &deleted.state).entitlement_losses;
    assert!(losses[0].deleted && losses[0].kept.is_empty());
    assert_eq!(losses[0].scopes, [space(8)]);

    let again = root(&deleted, |d| {
        d.create_entitlement(STANDBY, vec![exact(space(7))]);
    })
    .unwrap();
    let entry = entitlement(&again.state, STANDBY).unwrap();
    assert_eq!((entry.value.id, entry.version.0), (3, 1));
}

#[test]
fn all_spaces_covers_every_space_and_not_ingress() {
    let founded = start();
    let state = &founded.state;
    assert!(may_hold(state, LEADER, &space(1)));
    assert!(may_hold(state, LEADER, &space(65535)));
    assert!(may_hold(state, LEADER, &ingress()));
    assert!(may_hold(state, LEADER, &leader_scope()));
    assert!(may_hold(state, STANDBY, &leader_scope()));
    assert!(!may_hold(state, STANDBY, &space(1)));
    assert!(!may_hold(state, 1, &leader_scope()));
    assert!(!may_hold(state, 99, &space(1)));

    let spaces = root(&founded, |d| {
        d.update_entitlement(LEADER, vec![all_spaces()])
    })
    .unwrap();
    assert!(may_hold(&spaces.state, LEADER, &space(9)));
    assert!(!may_hold(&spaces.state, LEADER, &ingress()));
    let losses = transition(state, &spaces.state).entitlement_losses;
    assert_eq!(losses[0].scopes, [ingress()]);
    assert!(!losses[0].all_spaces);

    let one = root(&founded, |d| {
        d.update_entitlement(LEADER, vec![exact(space(7)), exact(ingress())])
    })
    .unwrap();
    let losses = transition(state, &one.state).entitlement_losses;
    assert!(losses[0].all_spaces && losses[0].scopes.is_empty());
    assert!(losses[0].lost(&space(8)));
    assert!(!losses[0].lost(&space(7)));
    assert!(!losses[0].lost(&ingress()));

    let all = root(&one, |d| {
        d.update_entitlement(LEADER, vec![all_spaces(), exact(ingress())])
    })
    .unwrap();
    assert!(
        transition(&one.state, &all.state)
            .entitlement_losses
            .is_empty()
    );
}

#[test]
fn an_entitlement_keeps_its_laws() {
    let founded = start();
    let update =
        |selectors: Vec<Selector>| root(&founded, |d| d.update_entitlement(LEADER, selectors));
    refused(update(vec![]), &l::CONTROL_CUSTODY_ENTITLEMENT_SELECTION);
    refused(
        update(vec![exact(leader_scope())]),
        &l::CONTROL_CUSTODY_ENTITLEMENT_LEADER_BY_ROLE,
    );
    refused(
        update(vec![all_spaces(), exact(space(7))]),
        &l::CONTROL_CUSTODY_ENTITLEMENT_NO_OVERLAP,
    );
    refused(
        update(vec![exact(space(7)), exact(space(7))]),
        &l::CONTROL_CUSTODY_ENTITLEMENT_DISTINCT_SELECTORS,
    );
    for id in [0, 65536] {
        refused(
            update(vec![exact(space(id))]),
            &l::CONTROL_SPACE_SCOPE_SPACE_NUMBER,
        );
    }
    refused(
        root(&founded, |d| {
            d.create_entitlement(LEADER, vec![exact(space(7))]);
        }),
        &l::CONTROL_CUSTODY_ENTITLEMENT_ONE_PER_PRINCIPAL,
    );
    refused(
        root(&founded, |d| {
            d.create_entitlement(9, vec![exact(space(7))]);
        }),
        &l::CONTROL_CONTROL_STATE_ENTITLEMENT_PRINCIPALS,
    );
    refused(
        root(&founded, |d| {
            d.create_entitlement(1, vec![exact(space(7))]);
        }),
        &l::CONTROL_CONTROL_STATE_OPERATIONAL_KEYS,
    );

    let mut moved = changes(&founded, |d| {
        d.update_entitlement(LEADER, vec![all_spaces()])
    });
    let Some(datamodel::control::ControlMutationBody::CustodyEntitlement(body)) =
        &mut moved.mutations[0].body
    else {
        panic!()
    };
    body.principal_id = STANDBY;
    refused(
        decide(&founded, &moved, &ROOT),
        &l::CONTROL_CUSTODY_ENTITLEMENT_FIXED_PRINCIPAL,
    );

    let granted = root(&founded, |d| {
        d.create_grant(STANDBY, vec![Permission::Promote]);
    })
    .unwrap();
    let mut moved = changes(&granted, |d| {
        d.update_grant(STANDBY, vec![Permission::ManageStandbys])
    });
    let Some(datamodel::control::ControlMutationBody::ControlGrant(body)) =
        &mut moved.mutations[0].body
    else {
        panic!()
    };
    body.principal_id = LEADER;
    refused(
        decide(&granted, &moved, &ROOT),
        &l::CONTROL_CONTROL_GRANT_FIXED_PRINCIPAL,
    );
    refused(
        root(&granted, |d| d.update_grant(STANDBY, vec![])),
        &l::CONTROL_CONTROL_GRANT_SOME_PERMISSION,
    );
    refused(
        root(&granted, |d| {
            d.update_grant(STANDBY, vec![Permission::Promote, Permission::Promote])
        }),
        &l::CONTROL_CONTROL_GRANT_DISTINCT_PERMISSIONS,
    );
    refused(
        root(&granted, |d| {
            d.create_grant(STANDBY, vec![Permission::Promote]);
        }),
        &l::CONTROL_CONTROL_GRANT_ONE_PER_PRINCIPAL,
    );
}

#[test]
fn a_recipient_and_the_policy_change_at_once() {
    let founded = start();
    let custody = custody_recipient(&founded.state);
    assert_eq!((custody.value.id, custody.version.0), (1, 1));
    let guard = guard_recipient(&founded.state);
    assert_eq!((guard.value.id, guard.version.0), (2, 1));

    let rekeyed = root(&founded, |d| d.replace_recipient_key(1, hpke(5))).unwrap();
    let custody = custody_recipient(&rekeyed.state);
    assert_eq!((custody.value.id, custody.version.0), (1, 2));
    assert_eq!(custody.value.wrapping_key, hpke(5));
    assert_eq!(rekeyed.state.recovery_policy, founded.state.recovery_policy);
    assert_eq!(leadership_epoch(&rekeyed.state), 1);
    assert!(transition(&founded.state, &rekeyed.state).recovery_changed);

    let selected = root(&rekeyed, |d| {
        let custody = d.create_recipient(hpke(6));
        assert_eq!(custody, 3);
        d.set_recovery_policy(RecoveryPolicy { custody, guard: 2 });
    })
    .unwrap();
    let custody = custody_recipient(&selected.state);
    assert_eq!((custody.value.id, custody.version.0), (3, 1));
    assert_eq!(selected.state.recovery_policy.version.0, 2);
    assert!(transition(&rekeyed.state, &selected.state).recovery_changed);

    refused(
        root(&selected, |d| d.delete_recipient(3)),
        &l::CONTROL_CONTROL_STATE_CUSTODY_RECIPIENT,
    );
    refused(
        root(&selected, |d| d.delete_recipient(2)),
        &l::CONTROL_CONTROL_STATE_GUARD_RECIPIENT,
    );
    let retired = root(&selected, |d| d.delete_recipient(1)).unwrap();
    assert_eq!(retired.state.wrapping_recipients.len(), 2);
    assert!(!transition(&selected.state, &retired.state).recovery_changed);

    refused(
        root(&selected, |d| {
            d.set_recovery_policy(RecoveryPolicy {
                custody: 2,
                guard: 2,
            })
        }),
        &l::CONTROL_CONTROL_STATE_CUSTODY_RECIPIENT,
    );
    refused(
        root(&selected, |d| {
            d.set_recovery_policy(RecoveryPolicy {
                custody: 3,
                guard: 1,
            })
        }),
        &l::CONTROL_CONTROL_STATE_GUARD_RECIPIENT,
    );
    refused(
        root(&selected, |d| d.replace_recipient_key(3, mlkem(6))),
        &l::CONTROL_CONTROL_STATE_CUSTODY_RECIPIENT,
    );
}

#[test]
fn a_ca_fingerprint_is_pinned_once() {
    let founded = start();
    let second = root(&founded, |d| d.set_ca_fingerprint([8; 32])).unwrap();
    assert_eq!(second.state.cluster_identity.version.0, 2);
    assert_eq!(second.history.retired_ca_fingerprints, [[7; 32]]);
    assert!(transition(&founded.state, &second.state).ca_changed);
    assert_eq!(leadership_epoch(&second.state), 1);

    refused(
        root(&second, |d| d.set_ca_fingerprint([7; 32])),
        &l::CONTROL_HISTORY_RETIRED_CA,
    );
    let third = root(&second, |d| d.set_ca_fingerprint([6; 32])).unwrap();
    assert_eq!(third.history.retired_ca_fingerprints, [[7; 32], [8; 32]]);
    for retired in [[7; 32], [8; 32]] {
        refused(
            root(&third, |d| d.set_ca_fingerprint(retired)),
            &l::CONTROL_HISTORY_RETIRED_CA,
        );
    }
}
