/// One offline recovery path per root and established epoch. All copies
/// use the root public key regardless of the SMK recovery strategy. A new
/// assignment or operational pair needs no additional recovery copy.
type CustodialKeyRecovery@R38 {
    id@1: u64 [key]
    key_id@2: CustodialKey.id
    root_key_id@3: RootKey.id
    material@4: oneof {
        type Standard {
            wrapped_private_key@1: AsymmetricWrap [redact]
        }@1
        type Threshold {
            /// These commitments survive retirement of the original pair.
            custodian_point@1: [32]u8
            primary_point@2: [32]u8
            /// Each contributor independently wraps its part of one matched
            /// pair to the same root.
            /// Tdh2a wraps both coordinates of each contributor together.
            wrapped_custodian_share@3: AsymmetricWrap [redact]
            wrapped_primary_share@4: AsymmetricWrap [redact]
        }@2
    }
    laws instance {
        never_updated@1 on update {
            forbid true
        }
    }
    laws entity {
        one_per_root@2 {
            unique (key_id, root_key_id)
        }
    }
    laws global {
        active_recipient@3 on create {
            assert after.root_key_id->revoked_at is absent
            assert after.key_id->state is Established
        }
        suite@4 [scan = true] {
            assert any config in SystemConfig : (config.custody_suite == Standard) == (material is Standard)
        }
        binding@5 {
            prose "Each wrap authenticates the cluster, root, custodial key ID, scope, epoch, suite and contributor role. Threshold wraps also bind both original verification points. Their sum must equal the custodial public key."
        }
        original_wrap@7 on create {
            prose "At establishment the root and custodian wrap hash must match the immediately preceding CustodianContribution. Standard commits to wrapped_private_key. TDH2a commits to wrapped_custodian_share and the recovery points must match the first pair. Check a replacement root's new wraps through root rotation."
        }
        recovery@6 {
            prose "Verify the recovered private key against the public key, or each share against its point and the pair against the public key. Test a retained value when available. Restore threshold service with fresh pairs. Never reinstall a retired pair or its shares."
        }
    }
}
