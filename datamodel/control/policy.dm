/// The signers of the root and how many of them authorise a decision.
type RootSigning@R1009 [singleton] {
    signers@1: []ControlPrincipal.id
    threshold@2: u64
    laws value {
        reachable@1 {
            assert threshold >= 1 && threshold <= signers.len()
        }
        distinct_signers@2 {
            assert signers.distinct().len() == signers.len()
        }
    }
}

enum ControlPermission {
    Promote@1
    ManageStandbys@2
    ManageCustodyEntitlements@3
    ManageDistributors@4
}

/// The control decisions that one principal authorises alone.
type ControlGrant@R1004 {
    id@1: u32 [key]
    principal_id@2: ControlPrincipal.id
    permissions@3: []ControlPermission
    laws value {
        distinct_permissions@1 {
            assert permissions.distinct().len() == permissions.len()
        }
        some_permission@4 {
            assert permissions.len() >= 1
        }
    }
    laws instance {
        fixed_principal@2 on update {
            immutable (principal_id)
        }
    }
    laws entity {
        one_per_principal@3 {
            unique (principal_id)
        }
    }
}

/// The principal that leads the cluster. Its version is the leadership
/// epoch.
type LeaderAssignment@R1005 [singleton] {
    principal_id@1: ControlPrincipal.id
    /// The last block of the preceding leadership epoch, with its final
    /// write and both branch heads. The first epoch has none.
    resume_from@2: ?BlockReference
    laws instance {
        first_epoch@3 on create {
            assert after.resume_from is absent
        }
        later_epoch@4 on update {
            assert after.resume_from is present
        }
    }
    laws global {
        update_needs_leader_change@1 on update {
            prose "Updating LeaderAssignment requires a change of leader: the update names another principal, or the same decision updates the principal it names."
        }
        leader_rekey_needs_update@2 {
            prose "Replacing the signing key of the principal that LeaderAssignment names requires an update of LeaderAssignment in the same decision."
        }
    }
}

type StandbyAssignment@R1006 {
    id@1: u32 [key]
    principal_id@2: ControlPrincipal.id
    laws instance {
        fixed_principal@1 on update {
            immutable (principal_id)
        }
    }
    laws entity {
        one_per_principal@2 {
            unique (principal_id)
        }
    }
}

type DistributorAssignment@R1007 {
    id@1: u32 [key]
    principal_id@2: ControlPrincipal.id
    laws instance {
        fixed_principal@1 on update {
            immutable (principal_id)
        }
    }
    laws entity {
        one_per_principal@2 {
            unique (principal_id)
        }
    }
}

/// The scopes whose keys a principal may hold, in every retained epoch.
type CustodyEntitlement@R1008 {
    id@1: u32 [key]
    principal_id@2: ControlPrincipal.id
    selectors@3: []oneof {
        type AllSpaces {
        }@1
        type ExactScope {
            scope@1: CustodyScopeId
        }@2
    }
    laws value {
        selection@1 {
            assert selectors.len() >= 1
        }
        leader_by_role@2 {
            assert none s in selectors : s is ExactScope e && e.scope.kind is CustodyScopeId.LeaderScope
        }
        no_overlap@3 where any s in selectors : s is AllSpaces {
            assert none s in selectors : s is ExactScope e && e.scope.kind is CustodyScopeId.SpaceScope
        }
        distinct_selectors@6 {
            assert selectors.distinct().len() == selectors.len()
        }
    }
    laws instance {
        fixed_principal@4 on update {
            immutable (principal_id)
        }
    }
    laws entity {
        one_per_principal@5 {
            unique (principal_id)
        }
    }
}

enum VerificationLevel { Projection@1 | Redacted@2 | Entities@3 | AuthenticatedReplay@4 }

type VerificationPolicy@R1011 [singleton] {
    write_trust@1: enum WriteTrust { TrustedLeader@1 | VerifiedWrites@2 }
    worker_minimum@2: VerificationLevel
    custodian_minimum@3: VerificationLevel
}

/// The nonce of the founding and the pin of the internal cluster CA.
type ClusterIdentity@R1012 [singleton] {
    /// The SHA-256 digest of the public key of the internal cluster CA as
    /// DER SubjectPublicKeyInfo.
    cluster_ca_fingerprint@1: [32]u8
    /// Random bytes that make the cluster ID unique.
    nonce@2: [32]u8
    laws instance {
        fixed_nonce@1 on update {
            immutable (nonce)
        }
    }
}
