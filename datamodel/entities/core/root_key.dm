/// The customer generates a random 32-byte recovery code offline. The
/// customer's device derives a recovery key pair from the code and salt.
/// Every root uses its public key for custodial recovery. Symmetric SMK
/// recovery also derives separate wrapping keys for PrimaryMaster and
/// Keeper. All private derivations stay on the customer's device.
/// Authenticate the public key and strategy before preparing recovery
/// copies. No viewer receives a RootKey.
///
/// The genesis author uses root ID 0 before the first root exists.
/// Later root-authored operations name an active RootKey by ID.
/// Revocation stops new use. It cannot retract copies of old wraps.
/// At genesis the founder derives a separate control signing key.
/// Replacing recovery credentials does not change the control policy.
/// A change of control root requires the preceding control root's signature.
type RootKey@R34 {
    id@1: u64 [key]
    kdf_salt@2: NonEmptyBytes
    recovery_public_key@3: WrapKey
    /// Symmetric is the initial strategy. Asymmetric is a future option.
    smk_recovery@4: enum SmkRecovery { Symmetric@1 | Asymmetric@2 }
    revoked_at@5: ?i64
    /// Ed25519 administrative authority, separate from control and recovery.
    signing_public_key@6: [32]u8
    laws value {
        post_quantum_smk_recovery@9 where smk_recovery == Asymmetric {
            assert recovery_public_key.scheme == MlKem768
        }
    }
    laws instance {
        revoked_once@1 on update {
            assert before.revoked_at is absent || before.revoked_at == after.revoked_at
        }
        never_deleted@2 on delete {
            forbid true
        }
        fixed_after_creation@3 on update {
            immutable (kdf_salt, recovery_public_key, smk_recovery, signing_public_key)
        }
        starts_active@5 on create {
            forbid after.revoked_at is present
        }
    }
    laws entity {
        one_active@4 [scan = true] {
            assert (count k in RootKey where k.revoked_at is absent) == 1
        }
        distinct_key@6 {
            unique (recovery_public_key.public_key)
        }
    }
    laws global {
        complete_recovery@7 {
            prose "The active root has a recovery slot for each current or retained PrimaryMaster and Keeper version and a CustodialKeyRecovery for each retained established CustodialKey. Pending epochs have no recovery copy. Establish each new key and its recovery together."
        }
        replacement@8 on create {
            prose "Before replacing a root, the customer checks the new recovery material against every required key. Recheck coverage at commit. Create the replacement, publish its recovery entries and revoke the old root in one operation. An incomplete replacement leaves the old root active."
        }
    }
    laws access {
        rotate@1 {
            prose "After bootstrap only a cluster administrator acting in person may replace the root, including after loss of the code. An agent session cannot rotate it."
        }
    }
}

/// The root's encryption scheme is independent of the custody suite.
/// HPKE with X25519 is the classical candidate for custodial recovery.
/// ML-KEM-768 is the proposed post-quantum option. The complete encryption
/// profiles and key derivations still require cryptographic review.
type WrapKey {
    scheme@1: enum RecoveryScheme { MlKem768@1 | HpkeX25519@2 }
    public_key@2: NonEmptyBytes
}

/// The recipient and key purpose determine the symmetric wrapping key.
type SymmetricWrap {
    nonce@1: NonEmptyBytes
    ciphertext@2: NonEmptyBytes
}

/// Each contributor encapsulates independently to the root public key.
/// The encapsulation establishes key material for authenticated encryption
/// of one key or share. Authenticate the cluster, root, purpose and version
/// and the additional context specified by the enclosing record.
type AsymmetricWrap {
    encapsulation@1: NonEmptyBytes
    nonce@2: NonEmptyBytes
    ciphertext@3: NonEmptyBytes
}
