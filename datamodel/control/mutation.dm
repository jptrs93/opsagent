scalar EntityVersion@S2 = u32 {
    laws value {
        positive@1 {
            assert self >= 1
        }
    }
}

/// The number of each control entity type: the number of its root tag.
/// Control numbers its types from 1001, apart from the types of
/// entities/core and entities/reported.
enum ControlEntityType {
    Principal@1001
    Recipient@1003
    Grant@1004
    Leader@1005
    Standby@1006
    Distributor@1007
    Entitlement@1008
    Signing@1009
    Recovery@1010
    Verification@1011
    Identity@1012
}

type ControlMutationHeader@C9 {
    entity_type@1: ControlEntityType
    kind@2: enum ControlMutationKind { Create@1 | Update@2 | Delete@3 }
    entity_id@3: u32
    /// The version that results.
    version@4: EntityVersion
    laws value {
        identity@1 {
            assert entity_id >= 1
        }
        initial_version@2 {
            assert (kind == Create) == (version == 1)
        }
        singleton@3 where entity_type in [Leader, Signing, Recovery, Verification, Identity] {
            assert entity_id == 1
        }
        appointment@4 where entity_type in [Standby, Distributor] {
            forbid kind == Update
        }
        singleton_retained@5 where entity_type in [Leader, Signing, Recovery, Verification, Identity] {
            forbid kind == Delete
        }
    }
}

type ControlMutation@C10 {
    header@1: ControlMutationHeader
    /// The complete entity that results. A delete has none.
    body@2: ?oneof {
        ControlPrincipal@1001
        WrappingRecipient@1003
        ControlGrant@1004
        LeaderAssignment@1005
        StandbyAssignment@1006
        DistributorAssignment@1007
        CustodyEntitlement@1008
        RootSigning@1009
        RecoveryPolicy@1010
        VerificationPolicy@1011
        ClusterIdentity@1012
    }
    laws value {
        payload@1 {
            assert (header.kind == Delete) == (body is absent)
        }
        match_header@2 where body is present {
            assert (header.entity_type == Principal) == (body is ControlPrincipal)
            assert (header.entity_type == Recipient) == (body is WrappingRecipient)
            assert (header.entity_type == Grant) == (body is ControlGrant)
            assert (header.entity_type == Leader) == (body is LeaderAssignment)
            assert (header.entity_type == Standby) == (body is StandbyAssignment)
            assert (header.entity_type == Distributor) == (body is DistributorAssignment)
            assert (header.entity_type == Entitlement) == (body is CustodyEntitlement)
            assert (header.entity_type == Signing) == (body is RootSigning)
            assert (header.entity_type == Recovery) == (body is RecoveryPolicy)
            assert (header.entity_type == Verification) == (body is VerificationPolicy)
            assert (header.entity_type == Identity) == (body is ClusterIdentity)
        }
        match_key@3 where body is present {
            prose "The key of the body of an allocated entity equals header.entity_id."
        }
    }
}

/// How the mutations of a decision apply, in order, to the control state
/// that precedes the decision.
laws global application@G1 {
    create_needs_next_id@1 {
        prose "Creating an allocated entity requires the ID that follows the last allocated ID of its type. The last allocated ID of a type starts at zero, becomes each created ID in mutation order and never wraps. No deleted ID is allocated again."
    }
    change_needs_live_entity@2 {
        prose "An update or delete requires its entity to be live in the preceding state."
    }
    change_needs_next_version@3 {
        prose "An update or delete requires the version of its entity plus one. No version wraps."
    }
    update_needs_change@4 {
        prose "Updating an entity requires a body that differs from the entity."
    }
    founding@5 {
        prose "The first decision applies to a state with no entity and every last allocated ID at zero. The state that results holds LeaderAssignment, RootSigning, RecoveryPolicy, VerificationPolicy and ClusterIdentity."
    }
    create_needs_absent_singleton@6 {
        prose "Creating a singleton requires that the preceding state does not hold it."
    }
}
