import "control"

/// The last complete inventory reported under this participant key.
type PrincipalInventory@R54 {
    id@1: u64 [key]
    principal_id@2: control.ControlPrincipal.id
    signing_key@3: control.SigningKey
    material@4: KeyMaterialStatus [redact]
    laws instance {
        identity@1 on update {
            immutable (principal_id)
        }
    }
    laws entity {
        one_per_principal@2 {
            unique (principal_id)
        }
    }
}

type KeyMaterialStatus@C57 {
    /// The guard versions this principal holds in its local store.
    guard_keys@1: []GuardKey.id
    /// Standard custody. Each ID names an established key held locally.
    private_keys@2: []CustodialKey.id
    /// The leader and each standby need the leader share of every
    /// live TDH2a pair. A custodian share requires an entitlement.
    leader_shares@3: []CustodianPair.id
    custodian_shares@4: []CustodianPair.id
    laws value {
        sorted_unique@1 {
            prose "Each list holds its IDs in strictly increasing order."
        }
    }
}
