/// A completed two-party establishment for TDH2a. Both parties
/// store their private shares locally by pair ID. Each standby acquires
/// a copy of the existing primary share. Adding a replica creates no new
/// pair. Only the points and proofs enter this record. Standard uses no
/// operational pair.
type CustodianPair@R40 {
    id@1: u64 [key]
    key_id@2: CustodialKey.id
    assignment_id@3: CustodyAssignment.id
    custodian_point@4: [32]u8
    primary_point@5: [32]u8
    custodian_proof@6: type ShareProof {
        challenge@1: [32]u8
        response@2: [32]u8
        /// Required for both shares. Standard mints and joins use one response.
        second_response@3: ?[32]u8
    }
    primary_proof@7: ShareProof
    laws value {
        two_coordinates@8 {
            assert custodian_proof.second_response is present && primary_proof.second_response is present
        }
    }
    laws instance {
        never_updated@1 on update {
            forbid true
        }
    }
    laws entity {
        one_pair@2 {
            unique (key_id, assignment_id)
        }
    }
    laws global {
        assigned_space@3 where key_id->space_id is present && assignment_id->spaces is ExactSpaces s {
            assert any space in s.ids : space == key_id->space_id
        }
        established_key@10 on create {
            assert after.key_id->state is Established
        }
        verified_pair@4 on create {
            prose "Verify both proofs of possession for this cluster, suite, key, assignment and establishment exchange. The points sum to the custodial public key. Commit the first pair with the key and its recovery record."
        }
        authenticated_join@5 on create {
            prose "An additional pair requires a fresh authenticated join. Only the joining holder receives the masked share from an existing holder. Erase the offsets after establishment."
        }
        retirement@6 on delete {
            prose "Stop serving this pair, including pending releases. Erase the primary share on all replicas. A later admission establishes a fresh pair under a new ID. Retirement preserves the epoch's independent recovery path."
        }
        assigned_system@7 where key_id->space_id is absent {
            assert assignment_id->system
        }
        threshold_suite@9 [scan = true] {
            assert any config in SystemConfig : config.custody_suite == Tdh2a
        }
    }
}
