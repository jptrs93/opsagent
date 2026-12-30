use super::*;
use datamodel::control::RootSigning;

type Step = (ControlChanges, Vec<ControlSignature>);

/// One history that uses every kind of change: it empties the grants, the
/// standbys and the distributors, replaces keys, retires a root key and a
/// CA fingerprint, and changes the leader twice.
fn history() -> (Verified, Vec<Step>) {
    let founded = start();
    let mut position = founded.clone();
    let mut steps = Vec::new();
    let mut step = |by: &[(Role, u32)], build: &dyn Fn(&mut Decision<'_>)| {
        let changes = changes(&position, build);
        let signatures = signatures(&position, &changes, by);
        position = accept(
            &position,
            position.control_seq + 1,
            &changes,
            &signatures,
            check,
        )
        .unwrap();
        steps.push((changes, signatures));
    };
    let incoming = [
        (Role::Root, 1),
        (Role::Root, 2),
        (Role::IncomingRoot, 1),
        (Role::IncomingRoot, 3),
    ];
    step(&ROOT, &|d| {
        let provider = d.create_participant(participant(60));
        d.create_grant(provider, vec![Permission::Promote]);
        d.create_distributor(provider);
    });
    step(&[(Role::Grantee, 6)], &|d| d.promote(STANDBY, block(3)));
    step(&ROOT, &|d| {
        d.delete_grant(6);
        d.delete_distributor(6);
        d.delete_standby(LEADER);
    });
    step(&incoming, &|d| d.replace_principal_key(3, ed(33)));
    step(&ROOT, &|d| {
        d.set_leader_transport([8; 32]);
        d.replace_recipient_key(1, hpke(5));
        d.update_entitlement(LEADER, vec![exact(space(7))]);
    });
    step(&ROOT, &|d| {
        d.replace_principal_key(STANDBY, ed(50));
        d.set_leader(STANDBY, block(6));
        d.set_effects([4; 32]);
    });
    step(&ROOT, &|d| {
        d.create_grant(LEADER, vec![Permission::ManageDistributors]);
        d.create_standby(6);
        d.delete_entitlement(LEADER);
    });
    step(&incoming, &|d| {
        d.set_root_signing(RootSigning {
            signers: vec![1, 3],
            threshold: 2,
        })
    });
    step(&[(Role::Grantee, LEADER)], &|d| {
        d.create_distributor(6);
    });
    (founded, steps)
}

fn replay(mut position: Verified, steps: &[Step]) -> Vec<Verified> {
    let mut positions = Vec::new();
    for (changes, signatures) in steps {
        position = accept(
            &position,
            position.control_seq + 1,
            changes,
            signatures,
            check,
        )
        .unwrap();
        positions.push(position.clone());
    }
    positions
}

#[test]
fn replay_from_a_checkpoint_equals_replay_from_genesis() {
    let (founded, steps) = history();
    let positions = replay(founded.clone(), &steps);
    let last = positions.last().unwrap();
    assert_eq!(last.control_seq, 10);
    assert_eq!(last.cluster_id, founded.cluster_id);
    assert!(last.state.custody_entitlements.is_empty());
    assert_eq!(last.state.last_allocated.grant, 2);
    assert_eq!(last.state.last_allocated.distributor_assignment, 2);
    assert_eq!(last.history.retired_member_keys, [ed(11)]);
    assert_eq!(last.history.retired_root_signers, [ed(2), ed(3)]);
    assert_eq!(last.history.retired_tls_fingerprints, [[11; 32]]);

    let from = |position: &Verified| {
        let checkpoint = checkpoint(position, block(position.control_seq as u8));
        let digest = checkpoint_digest(&checkpoint);
        resume(checkpoint, &digest).unwrap()
    };
    assert_eq!(from(&founded), founded);
    for (at, position) in positions.iter().enumerate() {
        let resumed = from(position);
        assert_eq!(resumed, *position);
        assert_eq!(replay(resumed, &steps[at + 1..]), positions[at + 1..]);
    }
}

#[test]
fn a_checkpoint_is_trusted_by_its_digest() {
    let (founded, steps) = history();
    let position = replay(founded, &steps[..3]).pop().unwrap();
    let pinned = checkpoint(&position, block(4));
    let digest = checkpoint_digest(&pinned);
    assert_eq!(pinned.control_seq.0, 4);
    assert_eq!(pinned.block, block(4));

    let mut counters = pinned.clone();
    counters.state.last_allocated.grant = 0;
    let mut head = pinned.clone();
    head.control_head_hash[0] ^= 1;
    let mut constraint = pinned.clone();
    constraint.history.seen_member_keys.pop();
    let mut cluster = pinned.clone();
    cluster.cluster_id[0] ^= 1;
    for tampered in [counters, head, constraint, cluster] {
        refused(
            resume(tampered, &digest),
            &l::CONTROL_CONTROL_CHECKPOINT_PINNED,
        );
    }
    assert!(resume(pinned, &digest).is_ok());
}

#[test]
fn a_pinned_checkpoint_keeps_its_laws() {
    let founded = start();
    let pin = |change: &dyn Fn(&mut datamodel::control::ControlCheckpoint)| {
        let mut checkpoint = checkpoint(&founded, block(1));
        change(&mut checkpoint);
        let digest = checkpoint_digest(&checkpoint);
        resume(checkpoint, &digest)
    };
    assert!(pin(&|_| {}).is_ok());
    refused(
        pin(&|c| c.control_head_hash = [1; 32]),
        &l::CONTROL_CONTROL_CHECKPOINT_FOUNDING_HEAD,
    );
    refused(
        pin(&|c| c.control_seq.0 = 0),
        &l::CONTROL_ENTITY_VERSION_POSITIVE,
    );
    refused(
        pin(&|c| c.state.principals.swap(0, 1)),
        &l::CONTROL_CONTROL_STATE_ORDERED,
    );
    refused(
        pin(&|c| c.state.last_allocated.principal = 4),
        &l::CONTROL_CONTROL_STATE_ALLOCATED,
    );
    refused(
        pin(&|c| c.state.standby_assignments[0].value.principal_id = LEADER),
        &l::CONTROL_CONTROL_STATE_STANDBY_NOT_LEADER,
    );
    refused(
        pin(&|c| c.state.root_signing.value.threshold = 0),
        &l::CONTROL_ROOT_SIGNING_REACHABLE,
    );
    refused(
        pin(&|c| c.history.seen_member_keys.swap(0, 1)),
        &l::CONTROL_CONTROL_HISTORY_ORDERED,
    );
    refused(
        pin(&|c| c.history.retired_member_keys.push(ed(12))),
        &l::CONTROL_CONTROL_HISTORY_RETIRED_WERE_SEEN,
    );
    refused(
        pin(&|c| {
            c.history.seen_member_keys.pop();
        }),
        &l::CONTROL_HISTORY_MEMBER_KEYS_SEEN,
    );
    refused(
        pin(&|c| c.history.retired_member_keys.push(ed(10))),
        &l::CONTROL_HISTORY_RETIRED_MEMBER_KEY,
    );
    refused(
        pin(&|c| c.history.retired_root_signers.push(ed(2))),
        &l::CONTROL_HISTORY_RETIRED_ROOT_KEY,
    );
    refused(
        pin(&|c| c.history.retired_tls_fingerprints.push([10; 32])),
        &l::CONTROL_HISTORY_RETIRED_TLS,
    );
}

#[test]
fn a_decision_signed_on_an_old_head_is_stale() {
    let founded = start();
    let late = changes(&founded, |d| {
        d.create_distributor(STANDBY);
    });
    let signed = signatures(&founded, &late, &ROOT);
    let first = root(&founded, |d| d.set_leader_transport([8; 32])).unwrap();

    assert_eq!(
        accept(&first, 2, &late, &signed, check).unwrap_err(),
        Error::Stale
    );
    assert_eq!(
        accept(&first, 4, &late, &signed, check).unwrap_err(),
        Error::Stale
    );
    assert_eq!(
        accept(&founded, 1, &late, &signed, check).unwrap_err(),
        Error::Stale
    );
    denied(
        accept(&first, 3, &late, &signed, check),
        &law::CONTROL_WRITE_VALID_SIGNATURES,
    );
    assert!(accept(&founded, 2, &late, &signed, check).is_ok());
    assert!(decide(&first, &late, &ROOT).is_ok());
}
