/// The copy of one guard version for one version of one guard wrapping
/// recipient. The leader seals one at establishment for the current
/// reference, and one more for each later reference of the recovery
/// policy. An earlier copy stays until the root removes it.
type GuardKeyRecovery@R52 {
    id@1: u64 [key]
    guard_key_id@2: GuardKey.id
    /// A guard recipient of the control state and the version of its key
    /// that the copy is sealed to.
    recipient@3: WrappingKeyRef
    wrap@4: SealedCopy [redact]
    laws instance {
        never_updated@1 on update {
            forbid true
        }
    }
    laws entity {
        one_per_key@2 {
            unique (guard_key_id, recipient.recipient_id, recipient.version)
        }
    }
    laws global {
        reserve @4
        established_version@3 on create {
            assert after.guard_key_id->commitment is present
        }
        binding@5 {
            prose "The copy authenticates the cluster, the guard recipient and its version and the guard version. Verify the recovered key against GuardKey.commitment."
        }
        delete_needs_current_copy@6 on delete {
            prose "A GuardKeyRecovery cannot be deleted while it names the guard recipient of RecoveryPolicy at its current version, or while no other copy of the same guard version names that reference."
        }
    }
    laws access {
        copy@1 on create {
            prose "Creating a GuardKeyRecovery requires System.BootstrapAccess at genesis, System.EstablishGuardKey in the establishment of its version, System.RewrapGuardKey or Client.RewrapRecovery."
        }
        retire@2 on delete {
            prose "Deleting a GuardKeyRecovery requires Client.RetireRecoveryCopies."
        }
    }
}
