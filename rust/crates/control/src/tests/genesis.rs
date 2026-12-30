use super::*;
use datamodel::control::{
    AllocationCounters, ControlEntityType as Type, ControlMutationBody as Body,
};

const SINGLETONS: [Type; 5] = [
    Type::Leader,
    Type::Signing,
    Type::Recovery,
    Type::Verification,
    Type::Identity,
];

#[test]
fn a_bundle_founds_a_cluster() {
    let changes = founding().changes();
    let founded = genesis(&changes, &[]).unwrap();
    let state = &founded.state;

    assert_eq!(founded.control_seq, 1);
    assert_eq!(founded.cluster_id, founded.control_head);
    assert_eq!(
        founded.control_head,
        control_head(&[0; 32], 1, &changes, &state_hash(state))
    );
    let ids: Vec<u32> = state.principals.iter().map(|e| e.value.id).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    assert!(state.principals.iter().all(|e| e.version.0 == 1));
    assert_eq!(state.root_signing.value.signers, [1, 2, 3]);
    assert_eq!(state.root_signing.value.threshold, 2);
    let signers: Vec<_> = root_signers(state)
        .map(|p| p.keys.signing_key.clone())
        .collect();
    assert_eq!(signers, [p256(1), ed(2), ed(3)]);
    assert_eq!(leader(state).keys.signing_key, ed(10));
    assert_eq!(leadership_epoch(state), 1);
    assert_eq!(state.leader_assignment.value.resume_from, None);
    assert_eq!(resume_from(&changes), None);
    assert_eq!(state.cluster_identity.value.nonce, [9; 32]);
    let standby: Vec<u32> = standbys(state).map(|p| p.id).collect();
    assert_eq!(standby, [STANDBY]);
    assert_eq!(entitlement(state, LEADER).unwrap().value.id, 1);
    assert_eq!(custody_recipient(state).value.wrapping_key, hpke(1));
    assert_eq!(guard_recipient(state).value.wrapping_key, mlkem(2));
    assert_eq!(
        state.last_allocated,
        AllocationCounters {
            principal: 5,
            wrapping_recipient: 2,
            grant: 0,
            standby_assignment: 1,
            distributor_assignment: 0,
            custody_entitlement: 1,
        }
    );
    assert_eq!(founded.history.seen_member_keys, [ed(10), ed(11)]);
    assert!(founded.history.retired_member_keys.is_empty());
    assert!(founded.history.retired_root_signers.is_empty());
    assert!(founded.history.retired_tls_fingerprints.is_empty());
}

#[test]
fn the_cluster_id_is_pinned() {
    let changes = founding().changes();
    let cluster_id = genesis(&changes, &[]).unwrap().cluster_id;
    assert!(genesis_pinned(&changes, &[], &cluster_id).is_ok());

    let mut other = founding();
    other.nonce = [8; 32];
    let other = other.changes();
    assert_ne!(genesis(&other, &[]).unwrap().cluster_id, cluster_id);
    refused(
        genesis_pinned(&other, &[], &cluster_id),
        &law::CONTROL_WRITE_COMMITMENT,
    );
}

#[test]
fn a_signer_can_lead() {
    let mut founding = founding();
    founding.leader.signing_key = ed(2);
    let state = genesis(&founding.changes(), &[]).unwrap().state;
    assert_eq!(leader(&state).id, 2);
    assert_eq!(state.principals.len(), 4);
}

#[test]
fn every_decision_states_the_control_operation() {
    use datamodel::operation_id::{client::SUBMIT_CONTROL, control, system::APPLY_CONTROL};

    let first = founding().changes();
    let founded = genesis(&first, &[]).unwrap();
    let mut next = Decision::new(&founded.state);
    next.create_principal(ed(9));
    let next = next.finish();
    assert_eq!(control::ENTITY_WRITES, 0x0005_0001);
    assert_eq!(first.operation_id, control::ENTITY_WRITES);
    assert_eq!(next.operation_id, control::ENTITY_WRITES);
    assert!(prepare(&founded, &next).is_ok());

    for other in [
        0,
        1,
        0x0005_0000,
        0x0005_0002,
        SUBMIT_CONTROL,
        APPLY_CONTROL,
    ] {
        let stating = |changes: &ControlChanges| ControlChanges {
            operation_id: other,
            ..changes.clone()
        };
        refused(
            genesis(&stating(&first), &[]),
            &l::CONTROL_CONTROL_CHANGES_OPERATION,
        );
        refused(
            prepare(&founded, &stating(&next)),
            &l::CONTROL_CONTROL_CHANGES_OPERATION,
        );
    }
}

#[test]
fn a_founding_decision_keeps_its_laws() {
    let signature = ControlSignature {
        principal_id: 1,
        role: Role::Root,
        signature: [0; 64],
    };
    refused(
        genesis(&founding().changes(), &[signature]),
        &law::CONTROL_WRITE_UNSIGNED_GENESIS,
    );

    for ty in SINGLETONS {
        let mut changes = founding().changes();
        changes.mutations.retain(|m| m.header.entity_type != ty);
        refused(genesis(&changes, &[]), &l::CONTROL_APPLICATION_FOUNDING);
    }

    let mut changes = founding().changes();
    let last = changes.mutations.last_mut().unwrap();
    last.header.kind = Kind::Update;
    last.header.version.0 = 2;
    refused(
        genesis(&changes, &[]),
        &l::CONTROL_APPLICATION_CHANGE_NEEDS_LIVE_ENTITY,
    );

    let mut changes = founding().changes();
    let leader = changes
        .mutations
        .iter_mut()
        .find_map(|m| match &mut m.body {
            Some(Body::LeaderAssignment(leader)) => Some(leader),
            _ => None,
        });
    leader.unwrap().resume_from = Some(block(1));
    refused(
        genesis(&changes, &[]),
        &l::CONTROL_LEADER_ASSIGNMENT_FIRST_EPOCH,
    );

    let mut changes = founding().changes();
    changes.effects = Some([1; 32]);
    refused(
        genesis(&changes, &[]),
        &l::CONTROL_CONTROL_CHANGES_LEADER_REPLACEMENT,
    );

    let mut out_of_order = founding();
    out_of_order.bundle.signers.swap(0, 1);
    refused(
        genesis(&out_of_order.changes(), &[]),
        &l::CONTROL_APPLICATION_CREATE_NEEDS_NEXT_ID,
    );

    let mut same_key = founding();
    same_key.bundle.signers[2].keys.signing_key = ed(2);
    refused(
        genesis(&same_key.changes(), &[]),
        &l::CONTROL_CONTROL_STATE_DISTINCT_KEYS,
    );

    let mut leader = founding();
    leader.leader.signing_key = p256(1);
    refused(
        genesis(&leader.changes(), &[]),
        &l::CONTROL_CONTROL_STATE_OPERATIONAL_KEYS,
    );

    let mut threshold = founding();
    threshold.bundle.threshold = 4;
    refused(
        genesis(&threshold.changes(), &[]),
        &l::CONTROL_ROOT_SIGNING_REACHABLE,
    );

    let mut recipients = founding();
    recipients.bundle.custody.wrapping_key = mlkem(1);
    refused(
        genesis(&recipients.changes(), &[]),
        &l::CONTROL_CONTROL_STATE_CUSTODY_RECIPIENT,
    );
}

#[test]
fn a_successor_is_no_founding_decision() {
    let founded = start();
    let again = founding().changes();
    refused(
        prepare(&founded, &again),
        &l::CONTROL_APPLICATION_CREATE_NEEDS_NEXT_ID,
    );
    for ty in SINGLETONS {
        let mut second = again.clone();
        second.mutations.retain(|m| m.header.entity_type == ty);
        assert_eq!(second.mutations.len(), 1);
        refused(
            prepare(&founded, &second),
            &l::CONTROL_APPLICATION_CREATE_NEEDS_ABSENT_SINGLETON,
        );
    }

    let promotion = changes(&founded, |d| d.promote(STANDBY, block(3)));
    refused(genesis(&promotion, &[]), &l::CONTROL_APPLICATION_FOUNDING);
}
