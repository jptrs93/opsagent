/// The copy of one established scope key for one version of one custody
/// wrapping recipient. A new entitlement or operational pair needs no
/// additional recovery copy. A change of the recipient or of its key takes
/// effect with its decision and leaves every existing copy in place: the
/// holders seal new copies for the current reference, and the root removes
/// the old ones once those exist.
type CustodialKeyRecovery@R38 {
    id@1: u64 [key]
    key_id@2: CustodialKey.id
    /// A custody recipient of the control state and the version of its key
    /// that the copy is sealed to.
    recipient@3: WrappingKeyRef
    material@4: oneof {
        type Standard {
            wrapped_private_key@1: SealedCopy [redact]
        }@1
        type Threshold {
            /// These commitments survive retirement of the original pair.
            custodian_point@1: [32]u8
            leader_point@2: [32]u8
            /// Each contributor independently wraps its part of one matched
            /// pair to the same recipient version.
            /// Tdh2a wraps both coordinates of each contributor together.
            wrapped_custodian_share@3: SealedCopy [redact]
            wrapped_leader_share@4: SealedCopy [redact]
        }@2
    }
    laws instance {
        never_updated@1 on update {
            forbid true
        }
    }
    laws entity {
        one_per_key@2 {
            unique (key_id, recipient.recipient_id, recipient.version)
        }
    }
    laws global {
        reserve @8, @9
        active_recipient@3 on create {
            assert after.key_id->state is Established
        }
        suite@4 [scan = true] {
            assert any config in SystemConfig : (config.custody_suite == Standard) == (material is Standard)
        }
        binding@5 {
            prose "Each wrap authenticates the cluster, the custody recipient and its version, the custodial key ID, scope, epoch, suite and contributor role. Threshold wraps also bind both original verification points. Their sum must equal the custodial public key."
        }
        original_wrap@7 on create {
            prose "At establishment the recipient reference and the custodian wrap hash must match the immediately preceding CustodianContribution. Standard commits to wrapped_private_key. TDH2a commits to wrapped_custodian_share and the recovery points must match the first pair."
        }
        recovery@6 {
            prose "Verify the recovered private key against the public key, or each share against its point and the pair against the public key. Test a retained value when available. Restore threshold service with fresh pairs. Never reinstall a retired pair or its shares."
        }
        rewrap_pair@10 on create {
            prose "Creating a Threshold copy through Cluster.RewrapCustody requires its two points to be those of a live CustodianPair of the key that the author holds."
        }
        delete_needs_current_copy@11 on delete {
            prose "A CustodialKeyRecovery cannot be deleted while it names the custody recipient of RecoveryPolicy at its current version, or while no other copy of the same key names that reference."
        }
    }
    laws access {
        copy@1 on create {
            prose "Creating a CustodialKeyRecovery requires System.AcquireCustody in the establishment of its key, Cluster.RewrapCustody or Client.RewrapRecovery."
        }
        retire@2 on delete {
            prose "Deleting a CustodialKeyRecovery requires Client.RetireRecoveryCopies."
        }
    }
}

/// What holds of a new recovery copy of either kind against the recovery
/// policy of the control state. Coverage of the current recipients is the
/// target of the key reconciler and no law: a change of the policy is
/// accepted while copies for the new reference are still missing. The
/// delete laws of both kinds of copy keep at least one copy of every
/// established key.
laws global recovery_coverage@G7 {
    current_recipient@1 {
        prose "Creating a recovery copy requires its recipient to name the recipient of RecoveryPolicy for its purpose at the current version of that recipient: the custody recipient for a CustodialKeyRecovery, the guard recipient for a GuardKeyRecovery."
    }
}
