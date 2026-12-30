import "control"

/// A completed two-party establishment for TDH2a. Both parties
/// store their private shares locally by pair ID. Each standby acquires
/// a copy of the existing leader share. Adding a standby creates no new
/// pair. Only the points and proofs enter this record. Standard uses no
/// operational pair.
///
/// The holder of the custodian share is a custody entitlement, and the
/// principal of that entitlement serves it. The leader scope has one pair
/// for each epoch, held by the leader and the standbys. Each of them holds
/// both halves of it.
type CustodianPair@R40 {
    id@1: u64 [key]
    key_id@2: CustodialKey.id
    holder@3: oneof { control.CustodyEntitlement.id@1 | LeaderAndStandbys@2 }
    custodian_point@4: [32]u8
    leader_point@5: [32]u8
    custodian_proof@6: type ShareProof {
        challenge@1: [32]u8
        response@2: [32]u8
        /// Required for both shares. Standard mints and joins use one response.
        second_response@3: ?[32]u8
    }
    leader_proof@7: ShareProof
    laws value {
        two_coordinates@8 {
            assert custodian_proof.second_response is present && leader_proof.second_response is present
        }
    }
    laws instance {
        never_updated@1 on update {
            forbid true
        }
    }
    laws entity {
        reserve @2
        one_per_entitlement@11 where holder is control.CustodyEntitlement.id e {
            unique (key_id, e)
        }
        one_leader_pair@12 where holder is LeaderAndStandbys {
            unique (key_id)
        }
    }
    laws global {
        live_holder@3 where holder is control.CustodyEntitlement.id {
            prose "The entitlement that the pair names is live and covers the scope of the key of the pair."
        }
        leader_scope@13 {
            assert (holder is LeaderAndStandbys) == (key_id->scope.kind is control.CustodyScopeId.LeaderScope)
        }
        established_key@10 on create {
            assert after.key_id->state is Established
        }
        verified_pair@4 on create {
            prose "Verify both proofs of possession for this cluster, suite, key, holder and control head: the head current for the write, or for the pairs of a leader replacement the head before the decision. The points sum to the custodial public key. For each key a custodian point may appear in only one pair throughout history, including retired pairs. Commit the first pair with the key and its recovery copy."
        }
        authenticated_join@5 on create {
            prose "An additional pair requires a fresh authenticated join. Only the joining holder receives the masked share, from an existing holder or from the root that opened a recovery copy. Erase the offsets after establishment."
        }
        retirement@6 on delete {
            prose "Stop serving this pair, including pending releases. The leader and every standby erase the leader share. A later entitlement establishes a fresh pair under a new ID. Retirement preserves the epoch's independent recovery path."
        }
        threshold_suite@9 [scan = true] {
            assert any config in SystemConfig : config.custody_suite == Tdh2a
        }
    }
}

/// The leader and the standbys as one holder, by role. They hold the keys
/// of the leader scope, every guard version and the leader share of every
/// live pair. No entitlement states it.
type LeaderAndStandbys {
}
