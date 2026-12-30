use super::*;
use datamodel::control::RootSigning;

fn policy_change(previous: &Verified) -> ControlChanges {
    let policy = VerificationPolicy {
        write_trust: WriteTrust::VerifiedWrites,
        ..previous.state.verification.value.clone()
    };
    changes(previous, |d| d.set_verification_policy(policy))
}

#[test]
fn the_root_threshold_authorises_a_decision() {
    let founded = start();
    let change = policy_change(&founded);
    for signers in [[1, 2], [2, 3], [3, 1]] {
        let by = signers.map(|id| (Role::Root, id));
        let next = decide(&founded, &change, &by).unwrap();
        assert_eq!(next.control_seq, 2);
        assert_eq!(next.cluster_id, founded.cluster_id);
        assert_eq!(
            next.state.verification.value.write_trust,
            WriteTrust::VerifiedWrites
        );
    }
    let all = [(Role::Root, 1), (Role::Root, 2), (Role::Root, 3)];
    assert!(decide(&founded, &change, &all).is_ok());

    denied(
        decide(&founded, &change, &[(Role::Root, 2)]),
        &law::CONTROL_WRITE_ROOT,
    );
    refused(
        decide(&founded, &change, &[]),
        &law::CONTROL_WRITE_SIGNED_SUCCESSOR,
    );
    refused(
        decide(&founded, &change, &[(Role::Root, 2), (Role::Root, 2)]),
        &law::CONTROL_WRITE_DISTINCT_SIGNERS,
    );
    for unknown in [LEADER, 99] {
        denied(
            decide(&founded, &change, &[(Role::Root, 1), (Role::Root, unknown)]),
            &law::CONTROL_WRITE_ROOT_SIGNATURE_NEEDS_SIGNER,
        );
    }

    let mut forged = signatures(&founded, &change, &ROOT);
    forged[1].signature[0] ^= 1;
    denied(
        accept(&founded, 2, &change, &forged, check),
        &law::CONTROL_WRITE_VALID_SIGNATURES,
    );

    let mut swapped = signatures(&founded, &change, &ROOT);
    swapped[0].principal_id = 3;
    denied(
        accept(&founded, 2, &change, &swapped, check),
        &law::CONTROL_WRITE_VALID_SIGNATURES,
    );
}

#[test]
fn a_change_of_root_signing_needs_the_incoming_root() {
    let founded = start();
    let rekey = changes(&founded, |d| d.replace_principal_key(3, ed(33)));
    let incoming = [
        (Role::Root, 1),
        (Role::Root, 2),
        (Role::IncomingRoot, 3),
        (Role::IncomingRoot, 1),
    ];
    let next = decide(&founded, &rekey, &incoming).unwrap();
    assert_eq!(principal(&next.state, 3).unwrap().keys.signing_key, ed(33));
    assert_eq!(next.history.retired_root_signers, [ed(3)]);

    denied(
        decide(&founded, &rekey, &ROOT),
        &law::CONTROL_WRITE_INCOMING_ROOT,
    );
    denied(
        decide(&founded, &rekey, &incoming[..3]),
        &law::CONTROL_WRITE_INCOMING_ROOT,
    );
    let pooled = [
        (Role::Root, 1),
        (Role::IncomingRoot, 1),
        (Role::IncomingRoot, 2),
        (Role::IncomingRoot, 3),
    ];
    denied(decide(&founded, &rekey, &pooled), &law::CONTROL_WRITE_ROOT);
    let outsider = [
        (Role::Root, 1),
        (Role::Root, 2),
        (Role::IncomingRoot, 3),
        (Role::IncomingRoot, LEADER),
    ];
    denied(
        decide(&founded, &rekey, &outsider),
        &law::CONTROL_WRITE_INCOMING_NEEDS_SIGNER,
    );

    let mut old_key = signatures(&founded, &rekey, &incoming);
    let head = prepare(&founded, &rekey).unwrap().control_head;
    old_key[2].signature = sign(&ed(3), &head);
    denied(
        accept(&founded, 2, &rekey, &old_key, check),
        &law::CONTROL_WRITE_VALID_SIGNATURES,
    );

    let only_incoming = [(Role::IncomingRoot, 3), (Role::IncomingRoot, 1)];
    refused(
        decide(&founded, &rekey, &only_incoming),
        &law::CONTROL_WRITE_AUTHORISING_SIGNATURE,
    );

    let needless = [(Role::Root, 1), (Role::Root, 2), (Role::IncomingRoot, 1)];
    denied(
        decide(&founded, &policy_change(&founded), &needless),
        &law::CONTROL_WRITE_INCOMING_NEEDS_ROOT_CHANGE,
    );
}

#[test]
fn the_incoming_root_reaches_the_resulting_threshold() {
    let founded = start();
    let all = RootSigning {
        signers: vec![1, 2, 3],
        threshold: 3,
    };
    let raise = changes(&founded, |d| d.set_root_signing(all.clone()));
    let two = [
        (Role::Root, 1),
        (Role::Root, 2),
        (Role::IncomingRoot, 1),
        (Role::IncomingRoot, 2),
    ];
    denied(
        decide(&founded, &raise, &two),
        &law::CONTROL_WRITE_INCOMING_ROOT,
    );
    let three = [two.as_slice(), &[(Role::IncomingRoot, 3)]].concat();
    let raised = decide(&founded, &raise, &three).unwrap();
    assert_eq!(raised.state.root_signing.version.0, 2);
    denied(
        decide(&raised, &policy_change(&raised), &ROOT),
        &law::CONTROL_WRITE_ROOT,
    );

    let joined = changes(&founded, |d| {
        let signer = d.create_principal(p256(6));
        d.set_root_signing(RootSigning {
            signers: vec![1, 2, 3, signer],
            threshold: 2,
        });
    });
    let by = [
        (Role::Root, 2),
        (Role::Root, 3),
        (Role::IncomingRoot, 6),
        (Role::IncomingRoot, 2),
    ];
    let next = decide(&founded, &joined, &by).unwrap();
    assert_eq!(root_signers(&next.state).count(), 4);
    assert!(next.history.retired_root_signers.is_empty());
    denied(
        decide(&founded, &joined, &[(Role::Root, 2), (Role::Root, 6)]),
        &law::CONTROL_WRITE_ROOT_SIGNATURE_NEEDS_SIGNER,
    );
}

#[test]
fn a_retired_root_key_is_not_reinstated() {
    let founded = start();
    let by = [
        (Role::Root, 1),
        (Role::Root, 2),
        (Role::IncomingRoot, 1),
        (Role::IncomingRoot, 3),
    ];
    let rekey = changes(&founded, |d| d.replace_principal_key(3, ed(33)));
    let rekeyed = decide(&founded, &rekey, &by).unwrap();
    let back = changes(&rekeyed, |d| d.replace_principal_key(3, ed(3)));
    refused(
        decide(&rekeyed, &back, &by),
        &l::CONTROL_HISTORY_RETIRED_ROOT_KEY,
    );

    let two = RootSigning {
        signers: vec![1, 2],
        threshold: 2,
    };
    let leave = changes(&founded, |d| d.set_root_signing(two.clone()));
    let by = [
        (Role::Root, 1),
        (Role::Root, 3),
        (Role::IncomingRoot, 1),
        (Role::IncomingRoot, 2),
    ];
    let left = decide(&founded, &leave, &by).unwrap();
    assert_eq!(left.history.retired_root_signers, [ed(3)]);
    assert!(principal(&left.state, 3).is_some());
    let three = RootSigning {
        signers: vec![1, 2, 3],
        threshold: 2,
    };
    let rejoin = changes(&left, |d| d.set_root_signing(three.clone()));
    refused(
        decide(&left, &rejoin, &by),
        &l::CONTROL_HISTORY_RETIRED_ROOT_KEY,
    );
}

/// A provider as principal 6 with a grant, and a spare principal 7.
fn delegated(permissions: &[Permission]) -> Verified {
    root(&start(), |d| {
        let provider = d.create_principal(p256(60));
        d.create_grant(provider, permissions.to_vec());
        d.create_participant(participant(70));
    })
    .unwrap()
}

const PROVIDER: [(Role, u32); 1] = [(Role::Grantee, 6)];

fn grantee(previous: &Verified, build: impl FnOnce(&mut Decision<'_>)) -> Result<Verified, Error> {
    decide(previous, &changes(previous, build), &PROVIDER)
}

#[test]
fn a_grantee_decides_within_its_permissions() {
    let granted = delegated(&[Permission::ManageStandbys]);
    let next = grantee(&granted, |d| {
        d.create_standby(7);
        let fresh = d.create_participant(participant(80));
        d.create_standby(fresh);
        d.delete_standby(STANDBY);
    })
    .unwrap();
    let standby: Vec<u32> = standbys(&next.state).map(|p| p.id).collect();
    assert_eq!(standby, [7, 8]);
    assert_eq!(leadership_epoch(&next.state), 1);

    denied(
        grantee(&granted, |d| {
            d.create_distributor(7);
        }),
        &law::CONTROL_WRITE_DISTRIBUTOR_NEEDS_PERMISSION,
    );
    denied(
        grantee(&granted, |d| {
            d.create_entitlement(7, vec![exact(space(7))]);
        }),
        &law::CONTROL_WRITE_ENTITLEMENT_NEEDS_PERMISSION,
    );
    denied(
        grantee(&granted, |d| {
            d.update_entitlement(LEADER, vec![all_spaces()])
        }),
        &law::CONTROL_WRITE_ENTITLEMENT_NEEDS_PERMISSION,
    );
    denied(
        grantee(&granted, |d| d.promote(STANDBY, block(1))),
        &law::CONTROL_WRITE_PROMOTION,
    );

    let others = delegated(&[
        Permission::ManageDistributors,
        Permission::ManageCustodyEntitlements,
    ]);
    let next = grantee(&others, |d| {
        d.create_distributor(7);
        let fresh = d.create_participant(participant(80));
        d.create_entitlement(fresh, vec![exact(space(7))]);
        d.delete_entitlement(LEADER);
    })
    .unwrap();
    assert!(is_distributor(&next.state, 7));
    assert!(may_hold(&next.state, 8, &space(7)));
    assert!(entitlement(&next.state, LEADER).is_none());
    denied(
        grantee(&others, |d| d.delete_standby(STANDBY)),
        &law::CONTROL_WRITE_STANDBY_NEEDS_PERMISSION,
    );
}

#[test]
fn a_grantee_changes_nothing_else() {
    let granted = delegated(&[
        Permission::Promote,
        Permission::ManageStandbys,
        Permission::ManageDistributors,
        Permission::ManageCustodyEntitlements,
    ]);
    let attempts: [&dyn Fn(&mut Decision<'_>); 9] = [
        &|d| d.replace_principal_key(7, ed(71)),
        &|d| d.delete_principal(7),
        &|d| d.update_grant(6, vec![Permission::Promote]),
        &|d| d.delete_grant(6),
        &|d| {
            d.create_grant(7, vec![Permission::Promote]);
        },
        &|d| {
            d.create_recipient(hpke(3));
        },
        &|d| d.set_leader_transport([8; 32]),
        &|d| {
            d.set_root_signing(RootSigning {
                signers: vec![1, 2],
                threshold: 1,
            })
        },
        &|d| {
            d.set_verification_policy(VerificationPolicy {
                write_trust: WriteTrust::VerifiedWrites,
                leader_projections: true,
                worker_minimum: VerificationLevel::Projection,
            })
        },
    ];
    for attempt in attempts {
        refused(
            grantee(&granted, attempt),
            &law::CONTROL_WRITE_DELEGATED_CHANGES,
        );
    }

    denied(
        grantee(&granted, |d| {
            d.create_participant(participant(80));
        }),
        &law::CONTROL_WRITE_NEW_PRINCIPAL,
    );
    denied(
        grantee(&granted, |d| {
            d.create_participant(participant(80));
            d.create_standby(7);
        }),
        &law::CONTROL_WRITE_NEW_PRINCIPAL,
    );
    denied(
        grantee(&granted, |d| {
            d.create_participant(participant(80));
            d.update_entitlement(LEADER, vec![all_spaces()]);
        }),
        &law::CONTROL_WRITE_NEW_PRINCIPAL,
    );

    let appoint = changes(&granted, |d| {
        d.create_standby(7);
    });
    let mut forged = signatures(&granted, &appoint, &PROVIDER);
    forged[0].signature[63] ^= 1;
    denied(
        accept(&granted, 3, &appoint, &forged, check),
        &law::CONTROL_WRITE_VALID_SIGNATURES,
    );
}

#[test]
fn grantees_do_not_pool_and_a_grant_does_not_authorise_itself() {
    let granted = delegated(&[Permission::ManageStandbys]);
    let appoint = changes(&granted, |d| {
        d.create_standby(7);
    });
    for by in [
        [(Role::Grantee, 6), (Role::Grantee, 7)],
        [(Role::Grantee, 6), (Role::Root, 1)],
        [(Role::Grantee, 6), (Role::IncomingRoot, 1)],
    ] {
        refused(
            decide(&granted, &appoint, &by),
            &law::CONTROL_WRITE_ONE_GRANTEE,
        );
    }

    for outsider in [7, STANDBY, 1, 99] {
        denied(
            decide(&granted, &appoint, &[(Role::Grantee, outsider)]),
            &law::CONTROL_WRITE_GRANTEE_NEEDS_GRANT,
        );
    }

    let own_grant = changes(&granted, |d| {
        d.create_grant(7, vec![Permission::ManageStandbys]);
        d.create_standby(7);
    });
    refused(
        decide(&granted, &own_grant, &[(Role::Grantee, 7)]),
        &law::CONTROL_WRITE_DELEGATED_CHANGES,
    );

    let revoked = root(&granted, |d| d.delete_grant(6)).unwrap();
    denied(
        decide(&revoked, &appoint, &PROVIDER),
        &law::CONTROL_WRITE_GRANTEE_NEEDS_GRANT,
    );
}

#[test]
fn promote_covers_the_exchange_and_nothing_more() {
    let granted = delegated(&[Permission::Promote]);
    let promoted = grantee(&granted, |d| d.promote(STANDBY, block(3))).unwrap();
    assert_eq!(leader(&promoted.state).id, STANDBY);
    let standby: Vec<u32> = standbys(&promoted.state).map(|p| p.id).collect();
    assert_eq!(standby, [LEADER]);

    denied(
        grantee(&granted, |d| d.set_leader(7, block(3))),
        &law::CONTROL_WRITE_PROMOTION,
    );
    denied(
        grantee(&granted, |d| {
            d.set_leader(STANDBY, block(3));
            d.delete_standby(STANDBY);
        }),
        &law::CONTROL_WRITE_STANDBY_NEEDS_PERMISSION,
    );
    denied(
        grantee(&granted, |d| {
            d.promote(STANDBY, block(3));
            d.create_standby(7);
        }),
        &law::CONTROL_WRITE_STANDBY_NEEDS_PERMISSION,
    );
    denied(
        grantee(&granted, |d| d.delete_standby(STANDBY)),
        &law::CONTROL_WRITE_STANDBY_NEEDS_PERMISSION,
    );

    let both = delegated(&[Permission::Promote, Permission::ManageStandbys]);
    let next = grantee(&both, |d| {
        d.set_leader(STANDBY, block(3));
        d.delete_standby(STANDBY);
        d.create_standby(7);
    })
    .unwrap();
    assert_eq!(leader(&next.state).id, STANDBY);
    assert!(!is_member(&next.state, LEADER));
    assert_eq!(transition(&both.state, &next.state).members_left, [LEADER]);

    let manage = delegated(&[Permission::ManageStandbys]);
    denied(
        grantee(&manage, |d| d.promote(STANDBY, block(3))),
        &law::CONTROL_WRITE_PROMOTION,
    );
}

#[test]
fn the_root_ends_a_provider_without_its_signature() {
    let hosted = root(&start(), |d| {
        let provider = d.create_participant(participant(60));
        d.create_grant(
            provider,
            vec![Permission::Promote, Permission::ManageStandbys],
        );
        let customer = d.create_participant(participant(70));
        d.create_standby(provider);
        d.create_standby(customer);
    })
    .unwrap();
    assert_eq!(hosted.state.standby_assignments.len(), 3);

    let exit = changes(&hosted, |d| {
        d.set_leader(7, block(5));
        d.delete_standby(7);
        d.delete_standby(6);
        d.delete_standby(STANDBY);
        d.delete_grant(6);
    });
    let own = decide(&hosted, &exit, &ROOT).unwrap();
    assert_eq!(leader(&own.state).id, 7);
    assert_eq!(standbys(&own.state).count(), 0);
    assert!(own.state.grants.is_empty());
    assert_eq!(leadership_epoch(&own.state), 2);
    assert!(principal(&own.state, 6).is_some());
    let summary = transition(&hosted.state, &own.state);
    assert!(summary.leader_changed);
    assert_eq!(summary.members_left, [LEADER, STANDBY, 6]);

    let back = changes(&own, |d| {
        d.create_standby(6);
    });
    denied(
        decide(&own, &back, &PROVIDER),
        &law::CONTROL_WRITE_GRANTEE_NEEDS_GRANT,
    );
}

fn lacks(previous: &Verified, changes: &ControlChanges, by: &[(Role, u32)]) -> Outstanding {
    let after = prepare(previous, changes).unwrap().state;
    let signatures = signatures(previous, changes, by);
    outstanding(&previous.state, &after, changes, &signatures)
}

#[test]
fn a_decision_states_the_signatures_it_lacks_by_role() {
    let founded = start();
    let change = policy_change(&founded);
    let after = prepare(&founded, &change).unwrap().state;
    assert!(!changes_root(&founded.state, &after));
    assert_eq!(
        lacks(&founded, &change, &[]),
        Outstanding {
            root: 2,
            root_signers: vec![1, 2, 3],
            ..Outstanding::default()
        }
    );
    assert_eq!(
        lacks(&founded, &change, &[(Role::Root, 2)]),
        Outstanding {
            root: 1,
            root_signers: vec![1, 3],
            ..Outstanding::default()
        }
    );
    let all = [(Role::Root, 3), (Role::Root, 1), (Role::Root, 2)];
    for (by, left) in [(&ROOT[..], vec![3]), (&all[..], vec![])] {
        assert_eq!(
            lacks(&founded, &change, by),
            Outstanding {
                root_signers: left,
                ..Outstanding::default()
            }
        );
        assert!(decide(&founded, &change, by).is_ok());
    }

    let rekey = changes(&founded, |d| d.replace_principal_key(3, ed(33)));
    let after = prepare(&founded, &rekey).unwrap().state;
    assert!(changes_root(&founded.state, &after));
    assert_eq!(
        lacks(&founded, &rekey, &[(Role::Root, 1)]),
        Outstanding {
            root: 1,
            root_signers: vec![2, 3],
            incoming: 2,
            incoming_signers: vec![1, 2, 3],
            grantees: vec![],
        }
    );
    let short = [(Role::Root, 1), (Role::Root, 2), (Role::IncomingRoot, 3)];
    assert_eq!(
        lacks(&founded, &rekey, &short),
        Outstanding {
            root: 0,
            root_signers: vec![3],
            incoming: 1,
            incoming_signers: vec![1, 2],
            grantees: vec![],
        }
    );
    denied(
        decide(&founded, &rekey, &short),
        &law::CONTROL_WRITE_INCOMING_ROOT,
    );

    let smaller = changes(&founded, |d| {
        let fresh = d.create_participant(participant(60));
        d.set_root_signing(RootSigning {
            signers: vec![2, fresh],
            threshold: 1,
        });
    });
    let by = [(Role::Root, 1), (Role::Root, 3), (Role::IncomingRoot, 6)];
    assert_eq!(
        lacks(&founded, &smaller, &by[..2]),
        Outstanding {
            root: 0,
            root_signers: vec![2],
            incoming: 1,
            incoming_signers: vec![2, 6],
            grantees: vec![],
        }
    );
    assert_eq!(
        lacks(&founded, &smaller, &by),
        Outstanding {
            root_signers: vec![2],
            incoming_signers: vec![2],
            ..Outstanding::default()
        }
    );
    assert!(decide(&founded, &smaller, &by).is_ok());

    let unrelated = changes(&founded, |d| d.replace_principal_key(STANDBY, ed(50)));
    let after = prepare(&founded, &unrelated).unwrap().state;
    assert!(!changes_root(&founded.state, &after));
}

#[test]
fn a_decision_names_the_grantees_that_may_sign_it_alone() {
    let granted = delegated(&[Permission::ManageStandbys]);
    let standby = changes(&granted, |d| {
        d.create_standby(7);
    });
    let root = Outstanding {
        root: 2,
        root_signers: vec![1, 2, 3],
        ..Outstanding::default()
    };
    assert_eq!(
        lacks(&granted, &standby, &[]),
        Outstanding {
            grantees: vec![6],
            ..root.clone()
        }
    );
    assert_eq!(
        lacks(&granted, &standby, &[(Role::Root, 1)]),
        Outstanding {
            root: 1,
            root_signers: vec![2, 3],
            ..Outstanding::default()
        }
    );
    assert_eq!(lacks(&granted, &standby, &PROVIDER), Outstanding::default());
    assert!(decide(&granted, &standby, &PROVIDER).is_ok());

    let distributor = changes(&granted, |d| {
        d.create_distributor(7);
    });
    assert_eq!(lacks(&granted, &distributor, &[]), root);
    assert_eq!(lacks(&granted, &policy_change(&granted), &[]), root);
}

#[test]
fn transport_rotation_requires_the_owner_or_root_and_keeps_the_epoch() {
    let before = start();
    let leader = leader(&before.state);
    let mut keys = leader.keys.clone();
    keys.tls_key_fingerprint = Some([71; 32]);
    let rotation = changes(&before, |d| d.replace_keys(leader.id, keys.clone()));
    assert!(decide(&before, &rotation, &[(Role::Grantee, 5)]).is_err());
    let next = decide(&before, &rotation, &[(Role::Grantee, leader.id)]).unwrap();
    assert_eq!(next.state.leader_assignment, before.state.leader_assignment);
    assert!(!transition(&before.state, &next.state).leader_rekeyed);
    assert_eq!(decide(&before, &rotation, &ROOT).unwrap(), next);
    keys.signing_key = ed(72);
    let escalation = changes(&before, |d| {
        d.replace_keys(leader.id, keys);
        d.set_leader(leader.id, block(1));
        d.set_effects([1; 32]);
    });
    assert!(decide(&before, &escalation, &[(Role::Grantee, leader.id)]).is_err());
}
