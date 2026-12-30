use super::*;
use crate::{
    Record,
    entities::{core::*, reported::*},
    operations::EntityType,
};

fn vector(ty: EntityType, previous: &[u8], result: &[u8], delta: &[u8]) {
    let ty = ty as u32;
    assert_eq!(diff(ty, previous, result).unwrap(), delta);
    assert_eq!(apply(ty, previous, delta).unwrap(), result);
}

#[test]
fn instance_status_vector() {
    vector(
        EntityType::InstanceStatus,
        &[
            0x12, 4, 0x22, 2, 8, 42, 0x1a, 8, 8, 9, 0x10, 20, 0x22, 2, 0x18, 2,
        ],
        &[0x12, 2, 0x22, 0, 0x1a, 8, 8, 9, 0x10, 22, 0x22, 2, 0x18, 3],
        &[0x12, 3, 0x26, 1, 0x0c, 0x1a, 6, 0x10, 22, 0x26, 2, 0x18, 3],
    );
}

#[test]
fn a_changed_arm_or_scalar_arm_replaces_the_union() {
    let proof = || ShareProof {
        challenge: [1; 32],
        response: [2; 32],
        second_response: None,
    };
    let pair = |holder| {
        CustodianPair {
            id: 1,
            key_id: 2,
            holder,
            custodian_point: [3; 32],
            leader_point: [4; 32],
            custodian_proof: proof(),
            leader_proof: proof(),
        }
        .encoded()
    };
    let a = pair(CustodianPairHolder::CustodyEntitlementId(5));
    let b = pair(CustodianPairHolder::CustodyEntitlementId(6));
    let c = pair(CustodianPairHolder::LeaderAndStandbys(LeaderAndStandbys {}));
    let ty = EntityType::CustodianPair;
    vector(ty, &a, &b, &[0x1a, 2, 8, 6]);
    vector(ty, &b, &c, &[0x1a, 2, 0x12, 0]);
    assert_eq!(
        apply(ty as u32, &b, &[0x1e, 3, 0x0c, 0x12, 0]),
        Err(Malformed)
    );

    let grant = |users| {
        ClusterGrant {
            id: 1,
            name: None,
            disabled: false,
            builtin: ClusterGrantBuiltin::None,
            subjects: users,
            terms: ClusterGrantTerms {
                grant: ClusterGrantTermsGrant::ClusterGrantTemplateId(1),
            },
        }
        .encoded()
    };
    let exact = |id| ClusterGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: vec![1, id] });
    let all = grant(ClusterGrantSubjects::AuthzAllUsers(AuthzAllUsers {
        excluding: vec![],
    }));
    let d = grant(exact(2));
    let e = grant(exact(3));
    let ty = EntityType::ClusterGrant;
    vector(ty, &all, &d, &[0x2a, 6, 0x0a, 4, 0x0a, 2, 1, 2]);
    // The same record arm merges both the union and its selected record.
    // The nested list replaces as a whole, including its unchanged first item.
    vector(ty, &d, &e, &[0x2e, 6, 0x0e, 4, 0x0a, 2, 1, 3]);
    assert_eq!(
        apply(ty as u32, &d, &[0x2a, 6, 0x0a, 4, 0x0a, 2, 1, 3]),
        Err(Malformed)
    );
}

#[test]
fn clear_is_distinct_from_setting_an_optional_default() {
    let plain = |directory_id| {
        PlainValuePlacement::from(LogicalPlainValuePlacement {
            plain_value_id: 1,
            key: FileName("k".into()),
            space_id: SpaceNumber(1),
            directory_id,
        })
        .encoded()
    };
    let none = plain(None);
    let some = plain(Some(0));
    let ty = EntityType::PlainValuePlacement;
    vector(ty, &none, &none, &[0x12, 0, 0x1a, 0]);
    vector(ty, &none, &some, &[0x12, 0, 0x1a, 2, 0x20, 0]);
    vector(ty, &some, &none, &[0x12, 0, 0x1a, 1, 0x24]);
    // A split patch has two ordered, present wrappers even when unchanged.
    for bad in [
        &[][..],
        &[0x12, 0],
        &[0x1a, 0],
        &[0x1a, 0, 0x12, 0],
        &[0x12, 0, 0x1a, 0, 0x22, 0],
    ] {
        assert_eq!(apply(ty as u32, &none, bad), Err(Malformed));
    }
}

#[test]
fn optional_runner_presence_must_agree_in_both_partitions() {
    let ty = EntityType::InstanceStatus;
    let absent = [0x12, 0, 0x1a, 2, 8, 1];
    let present = [0x12, 2, 0x22, 0, 0x1a, 6, 8, 1, 0x22, 2, 0x18, 2];
    vector(
        ty,
        &absent,
        &present,
        &[0x12, 2, 0x22, 0, 0x1a, 4, 0x22, 2, 0x18, 2],
    );
    vector(ty, &present, &absent, &[0x12, 1, 0x24, 0x1a, 1, 0x24]);
    for broken in [
        &[0x12, 1, 0x24, 0x1a, 0][..],          // Clear the hidden half alone.
        &[0x12, 0, 0x1a, 4, 0x26, 2, 0x18, 99], // Unknown RunningStatus.
        &[0x12, 0, 0x1a, 4, 0x22, 2, 0x18, 3],  // Replace an existing nested record.
        &[0x12, 0, 0x1a, 2, 0x26, 0],           // Empty merge.
    ] {
        assert_eq!(apply(ty as u32, &present, broken), Err(Malformed));
    }
}

#[test]
fn repeated_and_optional_values_round_trip_at_length_boundaries() {
    let mut states = Vec::new();
    for n in [0, 1, 2, 3, 123, 127, 128, 129, 255, 16383, 16384] {
        for active in [false, true] {
            states.push(
                InstanceStatus::from(LogicalInstanceStatus {
                    instance_id: 17,
                    updated_at: n,
                    preparer: None,
                    runner: active.then(|| RunnerStatus {
                        running_pid: (n > 0).then_some(PositiveU32(n as u32)),
                        running_artifact: None,
                        status: RunningStatus::Running,
                        number_of_restarts: n as u32,
                        last_restart_at: Some(-n),
                        exit_code: (n % 2 == 0).then_some(0),
                        crash_reason: None,
                        devices: vec![DeviceId("d".repeat(n as usize))],
                    }),
                })
                .encoded(),
            );
        }
    }
    let ty = EntityType::InstanceStatus as u32;
    for source in &states {
        for target in &states {
            let delta = diff(ty, source, target).unwrap();
            let result = apply(ty, source, &delta).unwrap();
            assert_eq!(&result, target);
            assert_eq!(diff(ty, source, &result).unwrap(), delta);
        }
    }
}

#[test]
fn malformed_values_and_noncanonical_edits_are_rejected() {
    let ty = EntityType::Space as u32;
    let space = [8, 1, 0x12, 1, b'a'];
    vector(EntityType::Space, &space, &[8, 1], &[0x14]);
    vector(EntityType::Space, &space, &space, &[]);
    for bytes in [
        &[8, 0][..],            // Explicit ordinary default.
        &[0x12, 1, 0xff],       // Invalid UTF-8.
        &[0x18, 1],             // Unknown tag.
        &[8, 1, 8, 1],          // Duplicate.
        &[0x12, 1, b'a', 8, 1], // Out of order.
        &[8, 0x81, 0],          // Non-minimal varint.
        &[0x12, 3, b'a'],       // Truncated.
        &[0x14],                // A patch key in a complete value.
    ] {
        assert_eq!(diff(ty, &space, bytes), Err(Malformed));
        assert_eq!(diff(ty, bytes, &space), Err(Malformed));
        assert_eq!(apply(ty, bytes, &[]), Err(Malformed));
    }
    for delta in [
        &[0x12, 1, b'a'][..], // Unchanged field.
        &[0x14, 0x14],        // Duplicate clear.
        &[0x1c],              // Clear absent.
        &[0x16, 1, 0x0c],     // Merge inside a string.
        &[0x12, 0],           // Noncanonical reset.
        &[0x12, 1, 0xff],     // Invalid result.
        &[0x18, 1],           // Unknown tag.
    ] {
        assert_eq!(apply(ty, &space, delta), Err(Malformed));
    }
    assert_eq!(diff(0, &[], &[]), Err(Malformed));
}
