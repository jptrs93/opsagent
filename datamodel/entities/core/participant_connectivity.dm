import "control"

/// The principal publishes its own addresses through an ordinary signed write.
/// Empty lists withdraw the routes while retaining the version.
type ParticipantConnectivity@R55 {
    id@1: u64 [key]
    principal_id@2: control.ControlPrincipal.id
    public@3: []PublicEndpoint
    member@4: []string
    laws instance {
        identity@1 on update {
            immutable (principal_id)
        }
        never_deleted@2 on delete {
            forbid true
        }
    }
    laws entity {
        one_per_principal@3 {
            unique (principal_id)
        }
    }
}
