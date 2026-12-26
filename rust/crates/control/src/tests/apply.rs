use super::*;
use datamodel::control::{
    ControlEntityType as Type, ControlMutationBody as Body, LeaderAssignment, RecoveryPolicy,
    StandbyAssignment,
};

#[test]
fn creates_take_consecutive_ids_in_mutation_order() {
    let founded = start();
    let next = root(&founded, |d| {
        let first = d.create_principal(ed(20));
        let second = d.create_principal(ed(21));
        assert_eq!((first, second), (6, 7));
        assert_eq!(d.create_standby(second), 2);
        assert_eq!(d.create_standby(first), 3);
        assert_eq!(d.create_entitlement(first, vec![exact(space(7))]), 2);
    })
    .unwrap();

    let standby: Vec<(u32, u32)> = next
        .state
        .standby_assignments
        .iter()
        .map(|e| (e.value.id, e.value.principal_id))
        .collect();
    assert_eq!(standby, [(1, STANDBY), (2, 7), (3, 6)]);
    assert_eq!(next.state.last_allocated.principal, 7);
    assert_eq!(next.state.last_allocated.standby_assignment, 3);
    assert_eq!(next.state.last_allocated.custody_entitlement, 2);

    let mut skipped = changes(&founded, |d| {
        d.create_principal(ed(20));
    });
    skipped.mutations[0].header.entity_id = 7;
    let Some(Body::ControlPrincipal(body)) = &mut skipped.mutations[0].body else {
        panic!()
    };
    body.id = 7;
    refused(
        decide(&founded, &skipped, &ROOT),
        &l::CONTROL_APPLICATION_CREATE_NEEDS_NEXT_ID,
    );
}

#[test]
fn a_deleted_id_is_never_allocated_again() {
    let founded = start();
    let without = root(&founded, |d| d.delete_standby(STANDBY)).unwrap();
    assert!(without.state.standby_assignments.is_empty());
    assert_eq!(without.state.last_allocated.standby_assignment, 1);

    let mut reused = changes(&without, |d| {
        d.create_standby(STANDBY);
    });
    reused.mutations[0].header.entity_id = 1;
    let Some(Body::StandbyAssignment(body)) = &mut reused.mutations[0].body else {
        panic!()
    };
    body.id = 1;
    refused(
        decide(&without, &reused, &ROOT),
        &l::CONTROL_APPLICATION_CREATE_NEEDS_NEXT_ID,
    );

    let again = root(&without, |d| {
        assert_eq!(d.create_standby(STANDBY), 2);
    })
    .unwrap();
    assert_eq!(
        standby_assignment(&again.state, STANDBY).unwrap().value.id,
        2
    );
    assert_eq!(
        standby_assignment(&again.state, STANDBY).unwrap().version.0,
        1
    );
}

#[test]
fn a_counter_never_wraps() {
    let mut full = start();
    full.state.last_allocated.principal = u32::MAX;
    for id in [u32::MAX, 1, 6] {
        let mut wrapped = changes(&full, |d| {
            d.create_principal(ed(20));
        });
        wrapped.mutations[0].header.entity_id = id;
        let Some(Body::ControlPrincipal(body)) = &mut wrapped.mutations[0].body else {
            panic!()
        };
        body.id = id;
        refused(
            decide(&full, &wrapped, &ROOT),
            &l::CONTROL_APPLICATION_CREATE_NEEDS_NEXT_ID,
        );
    }

    let mut last = start();
    last.state.verification.version.0 = u32::MAX;
    let policy = VerificationPolicy {
        write_trust: WriteTrust::VerifiedWrites,
        ..last.state.verification.value.clone()
    };
    for version in [0, 2, u32::MAX] {
        let mut wrapped = changes(&last, |d| d.set_verification_policy(policy.clone()));
        wrapped.mutations[0].header.version.0 = version;
        let law = match version {
            0 => &l::CONTROL_ENTITY_VERSION_POSITIVE,
            _ => &l::CONTROL_APPLICATION_CHANGE_NEEDS_NEXT_VERSION,
        };
        refused(decide(&last, &wrapped, &ROOT), law);
    }

    let mut end = start();
    end.control_seq = u32::MAX;
    let changes = changes(&end, |d| d.set_verification_policy(policy.clone()));
    refused(
        prepare(&end, &changes),
        &l::CONTROL_APPLICATION_CHANGE_NEEDS_NEXT_VERSION,
    );
}

#[test]
fn versions_advance_by_one() {
    let founded = start();
    let granted = root(&founded, |d| {
        d.create_grant(STANDBY, vec![Permission::Promote]);
    })
    .unwrap();
    assert_eq!(granted.state.grants[0].version.0, 1);

    let updated = root(&granted, |d| {
        d.update_grant(
            STANDBY,
            vec![Permission::Promote, Permission::ManageStandbys],
        )
    })
    .unwrap();
    assert_eq!(updated.state.grants[0].version.0, 2);
    assert_eq!(updated.state.grants[0].value.permissions.len(), 2);

    let update = changes(&granted, |d| {
        d.update_grant(STANDBY, vec![Permission::ManageStandbys])
    });
    for version in [3, 4] {
        let mut wrong = update.clone();
        wrong.mutations[0].header.version.0 = version;
        refused(
            decide(&granted, &wrong, &ROOT),
            &l::CONTROL_APPLICATION_CHANGE_NEEDS_NEXT_VERSION,
        );
    }
    let mut first = update.clone();
    first.mutations[0].header.version.0 = 1;
    refused(
        decide(&granted, &first, &ROOT),
        &l::CONTROL_CONTROL_MUTATION_HEADER_INITIAL_VERSION,
    );

    let delete = changes(&updated, |d| d.delete_grant(STANDBY));
    assert_eq!(delete.mutations[0].header.version.0, 3);
    let deleted = decide(&updated, &delete, &ROOT).unwrap();
    assert!(deleted.state.grants.is_empty());
    assert_eq!(deleted.state.last_allocated.grant, 1);

    refused(
        decide(&deleted, &delete, &ROOT),
        &l::CONTROL_APPLICATION_CHANGE_NEEDS_LIVE_ENTITY,
    );
    let mut second = changes(&deleted, |d| {
        d.create_grant(STANDBY, vec![Permission::Promote]);
    });
    assert_eq!(second.mutations[0].header.entity_id, 2);
    second.mutations[0].header.version.0 = 2;
    refused(
        decide(&deleted, &second, &ROOT),
        &l::CONTROL_CONTROL_MUTATION_HEADER_INITIAL_VERSION,
    );
}

#[test]
fn a_singleton_is_created_at_genesis_and_never_deleted() {
    let founded = start();
    for ty in [
        Type::Leader,
        Type::Signing,
        Type::Recovery,
        Type::Verification,
        Type::Identity,
    ] {
        assert!(crate::apply::singleton(ty));
    }
    for ty in [
        Type::Principal,
        Type::Recipient,
        Type::Grant,
        Type::Standby,
        Type::Distributor,
        Type::Entitlement,
    ] {
        assert!(!crate::apply::singleton(ty));
    }

    let policy = RecoveryPolicy {
        custody: 1,
        guard: 2,
    };
    let mut create = changes(&founded, |d| d.set_recovery_policy(policy.clone()));
    create.mutations[0].header.kind = Kind::Create;
    create.mutations[0].header.version.0 = 1;
    refused(
        decide(&founded, &create, &ROOT),
        &l::CONTROL_APPLICATION_CREATE_NEEDS_ABSENT_SINGLETON,
    );

    let mut delete = changes(&founded, |d| d.set_recovery_policy(policy.clone()));
    delete.mutations[0].header.kind = Kind::Delete;
    delete.mutations[0].body = None;
    refused(
        decide(&founded, &delete, &ROOT),
        &l::CONTROL_CONTROL_MUTATION_HEADER_SINGLETON_RETAINED,
    );

    let mut second = changes(&founded, |d| d.set_recovery_policy(policy.clone()));
    second.mutations[0].header.entity_id = 2;
    refused(
        decide(&founded, &second, &ROOT),
        &l::CONTROL_CONTROL_MUTATION_HEADER_SINGLETON,
    );

    refused(
        root(&founded, |d| d.set_recovery_policy(policy.clone())),
        &l::CONTROL_APPLICATION_UPDATE_NEEDS_CHANGE,
    );
}

#[test]
fn the_founding_nonce_is_fixed() {
    let founded = start();
    let rotated = root(&founded, |d| d.set_ca_fingerprint([8; 32])).unwrap();
    let identity = &rotated.state.cluster_identity;
    assert_eq!(identity.version.0, 2);
    assert_eq!(identity.value.cluster_ca_fingerprint, [8; 32]);
    assert_eq!(
        identity.value.nonce,
        founded.state.cluster_identity.value.nonce
    );

    for fingerprint in [[7; 32], [8; 32]] {
        let mut renamed = changes(&founded, |d| d.set_ca_fingerprint(fingerprint));
        let Some(Body::ClusterIdentity(identity)) = &mut renamed.mutations[0].body else {
            panic!()
        };
        identity.nonce[0] ^= 1;
        refused(
            decide(&founded, &renamed, &ROOT),
            &l::CONTROL_CLUSTER_IDENTITY_FIXED_NONCE,
        );
    }
}

#[test]
fn a_mutation_keeps_its_value_laws() {
    let founded = start();
    refused(
        decide(&founded, &changes(&founded, |_| {}), &ROOT),
        &l::CONTROL_CONTROL_CHANGES_CHANGES,
    );

    let standby = |d: &mut Decision<'_>| {
        d.create_standby(1);
    };
    let mut zero = changes(&founded, standby);
    zero.mutations[0].header.entity_id = 0;
    refused(
        decide(&founded, &zero, &ROOT),
        &l::CONTROL_CONTROL_MUTATION_HEADER_IDENTITY,
    );

    let mut update = changes(&founded, standby);
    update.mutations[0].header.kind = Kind::Update;
    update.mutations[0].header.version.0 = 2;
    refused(
        decide(&founded, &update, &ROOT),
        &l::CONTROL_CONTROL_MUTATION_HEADER_APPOINTMENT,
    );

    let mut empty = changes(&founded, standby);
    empty.mutations[0].body = None;
    refused(
        decide(&founded, &empty, &ROOT),
        &l::CONTROL_CONTROL_MUTATION_PAYLOAD,
    );

    let mut body = changes(&founded, |d| d.delete_standby(STANDBY));
    body.mutations[0].body = Some(Body::StandbyAssignment(StandbyAssignment {
        id: 1,
        principal_id: STANDBY,
    }));
    refused(
        decide(&founded, &body, &ROOT),
        &l::CONTROL_CONTROL_MUTATION_PAYLOAD,
    );

    let mut other = changes(&founded, standby);
    other.mutations[0].body = Some(Body::LeaderAssignment(LeaderAssignment {
        principal_id: 1,
        resume_from: None,
    }));
    refused(
        decide(&founded, &other, &ROOT),
        &l::CONTROL_CONTROL_MUTATION_MATCH_HEADER,
    );

    let mut key = changes(&founded, standby);
    key.mutations[0].header.entity_id = 3;
    refused(
        decide(&founded, &key, &ROOT),
        &l::CONTROL_CONTROL_MUTATION_MATCH_KEY,
    );

    let twice = changes(&founded, |d| {
        d.delete_standby(STANDBY);
        d.delete_standby(STANDBY);
    });
    refused(
        decide(&founded, &twice, &ROOT),
        &l::CONTROL_CONTROL_CHANGES_ONCE,
    );

    let mut short = changes(&founded, |d| {
        d.create_principal(ed(20));
    });
    let Some(Body::ControlPrincipal(principal)) = &mut short.mutations[0].body else {
        panic!()
    };
    principal.signing_key.public_key.pop();
    refused(
        decide(&founded, &short, &ROOT),
        &l::CONTROL_SIGNING_KEY_KEY_LENGTH,
    );

    let mut compressed = p256(20);
    compressed.public_key[0] = 2;
    refused(
        root(&founded, |d| {
            d.create_principal(compressed.clone());
        }),
        &l::CONTROL_SIGNING_KEY_UNCOMPRESSED_POINT,
    );

    refused(
        root(&founded, |d| {
            d.create_recipient(WrappingKey {
                scheme: WrappingScheme::MlKem768X25519,
                public_key: vec![1; 32],
            });
        }),
        &l::CONTROL_WRAPPING_KEY_KEY_LENGTH,
    );
}

#[test]
fn a_reference_names_a_live_principal() {
    let founded = start();
    refused(
        root(&founded, |d| {
            d.create_standby(9);
        }),
        &l::CONTROL_CONTROL_STATE_STANDBY_PRINCIPALS,
    );
    refused(
        root(&founded, |d| {
            d.create_distributor(9);
        }),
        &l::CONTROL_CONTROL_STATE_DISTRIBUTOR_PRINCIPALS,
    );
    refused(
        root(&founded, |d| {
            d.create_grant(9, vec![Permission::Promote]);
        }),
        &l::CONTROL_CONTROL_STATE_GRANT_PRINCIPALS,
    );
    refused(
        root(&founded, |d| d.delete_principal(STANDBY)),
        &l::CONTROL_CONTROL_STATE_STANDBY_PRINCIPALS,
    );
    refused(
        root(&founded, |d| d.delete_principal(LEADER)),
        &l::CONTROL_CONTROL_STATE_LEADER,
    );
    refused(
        root(&founded, |d| d.delete_principal(3)),
        &l::CONTROL_CONTROL_STATE_ROOT_SIGNERS,
    );
    refused(
        root(&founded, |d| {
            d.create_principal(ed(2));
        }),
        &l::CONTROL_CONTROL_STATE_DISTINCT_KEYS,
    );
    refused(
        root(&founded, |d| {
            d.create_standby(LEADER);
        }),
        &l::CONTROL_CONTROL_STATE_STANDBY_NOT_LEADER,
    );
    refused(
        root(&founded, |d| {
            d.create_standby(STANDBY);
        }),
        &l::CONTROL_STANDBY_ASSIGNMENT_ONE_PER_PRINCIPAL,
    );
    refused(
        root(&founded, |d| {
            d.create_standby(1);
        }),
        &l::CONTROL_CONTROL_STATE_OPERATIONAL_KEYS,
    );

    let removed = root(&founded, |d| {
        d.delete_standby(STANDBY);
        d.delete_principal(STANDBY);
    })
    .unwrap();
    assert!(principal(&removed.state, STANDBY).is_none());
    assert!(principal_by_key(&removed.state, &ed(11)).is_none());
    assert_eq!(
        principal_by_key(&removed.state, &ed(10)).unwrap().id,
        LEADER
    );
}
