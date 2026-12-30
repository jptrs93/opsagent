import "control"

/// The public keys of the root before the cluster exists: what `root
/// create` writes and the installer reads. It is an installation file and
/// no part of the log. The installer creates the signers, RootSigning with
/// the threshold, the two wrapping recipients and RecoveryPolicy from it in
/// the founding decision, and control holds those entities from then on.
/// No private key of the root reaches the cluster.
type RootBundle@C71 {
    signers@1: []control.ControlPrincipal
    /// The number of different signers a root decision needs.
    threshold@2: u64
    /// Opens the recovery copies of scope keys.
    custody@3: control.WrappingRecipient
    /// Opens the recovery copies of the guard key.
    guard@4: control.WrappingRecipient
    laws value {
        reachable@1 {
            assert threshold >= 1 && threshold <= signers.len()
        }
        distinct_signers@2 {
            assert all p in signers : (count q in signers where q.keys.signing_key == p.keys.signing_key) == 1
        }
        recipient_schemes@3 {
            assert custody.wrapping_key.scheme == HpkeX25519
            assert guard.wrapping_key.scheme == MlKem768X25519
        }
        founding_ids@4 {
            prose "The signers state the IDs 1 to the number of signers in order, custody states ID 1 and guard states ID 2. These are the IDs that the founding decision allocates."
        }
    }
}

/// The bundle with a signature of every signer over its digest: the
/// SHA-256 of OpenDeploy/root-bundle/v2 and the canonical bundle. A
/// signature proves that the private key of its signer exists.
type RootBundleFile@C73 {
    bundle@1: RootBundle
    signatures@2: []RootWriteProof.RootSignature
    laws value {
        proof_of_signing_keys@1 {
            assert signatures.len() == bundle.signers.len()
            assert all p in bundle.signers : (count s in signatures where s.signer_id == p.id) == 1
        }
    }
}

/// Stored in WriteEvent.signature for AdmitAdmin, RecoverRootAdmin,
/// RewrapRecovery and RetireRecoveryCopies. Each signer approves the
/// proposal for this cluster and control head. The author ID is the
/// current control_seq. Control decisions carry their own signatures
/// inside ControlWrite.
type RootWriteProof@C74 {
    /// Distinct signers must meet the current RootSigning threshold.
    signatures@1: []type RootSignature {
        signer_id@1: control.ControlPrincipal.id
        signature@2: [64]u8
    }
    laws value {
        ordered_signers@1 {
            prose "The signatures are in strictly increasing order of signer_id."
        }
    }
}

/// One copy of key material for one wrapping recipient. The sender
/// encapsulates to the public key and encrypts the material with the shared
/// secret. Authenticate the cluster, the recipient and its version, the
/// key it holds and the additional context that the enclosing record
/// states.
type SealedCopy {
    encapsulation@1: NonEmptyBytes
    nonce@2: NonEmptyBytes
    ciphertext@3: NonEmptyBytes
}

/// One version of one wrapping recipient of the control state: the
/// destination of a recovery copy. The version is the version of the
/// WrappingRecipient entity, which advances when its key is replaced.
type WrappingKeyRef {
    recipient_id@1: control.WrappingRecipient.id
    version@2: control.EntityVersion
}
