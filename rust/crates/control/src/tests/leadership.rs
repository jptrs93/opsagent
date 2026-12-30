use super::*;
use datamodel::control::ControlMutationBody as Body;

#[test]
fn a_promotion_advances_the_epoch_and_nothing_else() {
    let founded = start();
    let promotion = changes(&founded, |d| d.promote(STANDBY, block(3)));
    assert_eq!(resume_from(&promotion), Some(&block(3)));
    let promoted = decide(&founded, &promotion, &ROOT).unwrap();
    let (before, after) = (&founded.state, &promoted.state);

    assert_eq!(leadership_epoch(after), 2);
    assert_eq!(leader(after).id, STANDBY);
    let standby: Vec<u32> = standbys(after).map(|p| p.id).collect();
    assert_eq!(standby, [LEADER]);
    assert_eq!(standby_assignment(after, LEADER).unwrap().value.id, 2);

    assert_eq!(after.principals, before.principals);
    assert_eq!(after.root_signing, before.root_signing);
    assert_eq!(after.grants, before.grants);
    assert_eq!(after.wrapping_recipients, before.wrapping_recipients);
    assert_eq!(after.recovery_policy, before.recovery_policy);
    assert_eq!(after.custody_entitlements, before.custody_entitlements);
    assert_eq!(after.verification, before.verification);
    assert_eq!(after.cluster_identity, before.cluster_identity);
    assert_eq!(promoted.history, founded.history);

    let summary = transition(before, after);
    assert!(summary.leader_changed);
    assert!(!summary.leader_rekeyed);
    assert!(summary.members_joined.is_empty());
    assert!(summary.members_left.is_empty());
    assert!(summary.principals_rekeyed.is_empty());
    assert!(summary.entitlement_losses.is_empty());

    let back = root(&promoted, |d| d.promote(LEADER, block(4))).unwrap();
    assert_eq!(leadership_epoch(&back.state), 3);
    assert_eq!(leader(&back.state).id, LEADER);
}

#[test]
fn a_state_and_its_checkpoint_state_where_the_epoch_began() {
    let founded = start();
    let promoted = root(&founded, |d| d.promote(STANDBY, block(3))).unwrap();
    let later = root(&promoted, |d| d.set_leader_transport([8; 32])).unwrap();
    for position in [&promoted, &later] {
        let checkpoint = checkpoint(position, block(4));
        let digest = checkpoint_digest(&checkpoint);
        let resumed = resume(checkpoint, &digest).unwrap();
        for state in [&position.state, &resumed.state] {
            assert_eq!(state.leader_assignment.value.resume_from, Some(block(3)));
        }
    }
    let back = root(&later, |d| d.promote(LEADER, block(6))).unwrap();
    assert_eq!(
        back.state.leader_assignment.value.resume_from,
        Some(block(6))
    );
}

#[test]
fn a_later_epoch_states_where_it_began() {
    let founded = start();
    let mut bare = changes(&founded, |d| d.promote(STANDBY, block(3)));
    let Some(Body::LeaderAssignment(leader)) = &mut bare.mutations[0].body else {
        panic!()
    };
    leader.resume_from = None;
    refused(
        decide(&founded, &bare, &ROOT),
        &l::CONTROL_LEADER_ASSIGNMENT_LATER_EPOCH,
    );
}

#[test]
fn other_decisions_leave_the_epoch() {
    let founded = start();
    let policy = VerificationPolicy {
        write_trust: WriteTrust::VerifiedWrites,
        ..founded.state.verification.value.clone()
    };
    let set = changes(&founded, |d| d.set_verification_policy(policy.clone()));
    assert_eq!(resume_from(&set), None);
    let next = decide(&founded, &set, &ROOT).unwrap();
    assert_eq!(leadership_epoch(&next.state), 1);
    assert_eq!(
        next.state.leader_assignment,
        founded.state.leader_assignment
    );
    assert!(transition(&founded.state, &next.state).trust_upgraded);

    let standby = root(&next, |d| {
        d.delete_standby(STANDBY);
        let fresh = d.create_participant(participant(20));
        d.create_standby(fresh);
    })
    .unwrap();
    assert_eq!(leadership_epoch(&standby.state), 1);
    let summary = transition(&next.state, &standby.state);
    assert!(!summary.leader_changed && !summary.leader_rekeyed);
    assert_eq!(summary.members_left, [STANDBY]);
    assert_eq!(summary.members_joined, [6]);
    assert_eq!(summary.principals_created, [6]);
    assert!(!summary.trust_upgraded);

    refused(
        root(&founded, |d| d.set_leader(LEADER, block(3))),
        &l::CONTROL_LEADER_ASSIGNMENT_UPDATE_NEEDS_LEADER_CHANGE,
    );
    let promoted = root(&founded, |d| d.promote(STANDBY, block(3))).unwrap();
    refused(
        root(&promoted, |d| d.set_leader(STANDBY, block(3))),
        &l::CONTROL_APPLICATION_UPDATE_NEEDS_CHANGE,
    );
}

#[test]
fn a_leader_replacement_needs_the_root_a_fresh_key_and_effects() {
    let founded = start();
    let effects = effects_commitment(&[[1; 32], [2; 32]]);
    let replace = |d: &mut Decision<'_>| {
        d.replace_principal_key(LEADER, ed(40));
        d.set_leader(LEADER, block(3));
        d.set_effects(effects);
    };
    let replaced = root(&founded, replace).unwrap();
    let state = &replaced.state;
    assert_eq!(leadership_epoch(state), 2);
    assert_eq!(leader(state).id, LEADER);
    assert_eq!(leader(state).keys.signing_key, ed(40));
    assert_eq!(principal(state, LEADER).unwrap().id, LEADER);
    assert_eq!(state.principals[3].version.0, 2);
    assert_eq!(replaced.history.seen_member_keys, [ed(10), ed(11), ed(40)]);
    assert_eq!(replaced.history.retired_member_keys, [ed(10)]);
    assert_eq!(standbys(state).count(), 1);

    let summary = transition(&founded.state, state);
    assert!(summary.leader_rekeyed && !summary.leader_changed);
    assert_eq!(summary.principals_rekeyed, [LEADER]);
    assert!(summary.members_left.is_empty());

    let granted = root(&founded, |d| {
        d.create_grant(
            STANDBY,
            vec![Permission::Promote, Permission::ManageStandbys],
        );
    })
    .unwrap();
    refused(
        decide(
            &granted,
            &changes(&granted, replace),
            &[(Role::Grantee, STANDBY)],
        ),
        &law::CONTROL_WRITE_DELEGATED_CHANGES,
    );

    refused(
        root(&founded, |d| {
            d.replace_principal_key(LEADER, ed(40));
            d.set_leader(LEADER, block(3));
        }),
        &l::CONTROL_CONTROL_CHANGES_LEADER_REPLACEMENT,
    );
    refused(
        root(&founded, |d| {
            d.promote(STANDBY, block(3));
            d.set_effects(effects);
        }),
        &l::CONTROL_CONTROL_CHANGES_LEADER_REPLACEMENT,
    );
    refused(
        root(&founded, |d| d.replace_principal_key(LEADER, ed(40))),
        &l::CONTROL_LEADER_ASSIGNMENT_LEADER_REKEY_NEEDS_UPDATE,
    );

    let incoming = root(&founded, |d| {
        d.replace_principal_key(STANDBY, ed(50));
        d.promote(STANDBY, block(3));
        d.set_effects(effects);
    })
    .unwrap();
    assert_eq!(leader(&incoming.state).keys.signing_key, ed(50));
    let summary = transition(&founded.state, &incoming.state);
    assert!(summary.leader_changed && summary.leader_rekeyed);

    let outgoing = root(&founded, |d| {
        d.replace_principal_key(LEADER, ed(40));
        d.promote(STANDBY, block(3));
    })
    .unwrap();
    assert_eq!(leadership_epoch(&outgoing.state), 2);
    assert_eq!(outgoing.history.retired_member_keys, [ed(10)]);
}

#[test]
fn a_member_key_is_fresh_and_a_retired_one_does_not_return() {
    let founded = start();
    let departed = root(&founded, |d| {
        d.delete_standby(STANDBY);
        d.delete_principal(STANDBY);
    })
    .unwrap();
    assert_eq!(departed.history.seen_member_keys, [ed(10), ed(11)]);
    assert!(departed.history.retired_member_keys.is_empty());
    refused(
        root(&departed, |d| {
            d.replace_principal_key(LEADER, ed(11));
            d.set_leader(LEADER, block(3));
            d.set_effects([1; 32]);
        }),
        &l::CONTROL_HISTORY_REKEY_NEEDS_FRESH_KEY,
    );
    let returned = root(&departed, |d| {
        let again = d.create_participant(participant(11));
        d.create_standby(again);
    })
    .unwrap();
    assert_eq!(standbys(&returned.state).next().unwrap().id, 6);

    refused(
        root(&founded, |d| d.replace_principal_key(STANDBY, ed(10))),
        &l::CONTROL_CONTROL_STATE_DISTINCT_KEYS,
    );
    let standby = root(&founded, |d| d.replace_principal_key(STANDBY, ed(50))).unwrap();
    assert_eq!(leadership_epoch(&standby.state), 1);
    assert_eq!(standby.history.retired_member_keys, [ed(11)]);

    refused(
        root(&standby, |d| {
            let old = d.create_participant(participant(11));
            d.create_standby(old);
        }),
        &l::CONTROL_HISTORY_RETIRED_MEMBER_KEY,
    );
    let outside = root(&standby, |d| {
        d.create_participant(participant(11));
    })
    .unwrap();
    refused(
        root(&outside, |d| {
            d.create_standby(6);
        }),
        &l::CONTROL_HISTORY_RETIRED_MEMBER_KEY,
    );
}
