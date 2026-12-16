import "entities/core"

/// Evidence of root authority bound to this cluster, operation, request
/// and fresh exchange. The recovery code and private key stay on the
/// customer's device. The proof mechanism is still under review.
type RootProof {
    root_key_id@1: core.RootKey.id
    proof@2: core.NonEmptyBytes
}

/// The customer derives the replacement key pair locally and chooses the
/// new root's SMK recovery strategy independently of the previous root.
type RootReplacement {
    kdf_salt@1: core.NonEmptyBytes
    recovery_public_key@2: core.WrapKey
    smk_recovery@3: core.RootKey.SmkRecovery
}

/// For a symmetric replacement the customer opens the current recovery
/// copies locally and returns one SymmetricWrap per slot in the same order.
/// Each new wrap binds the replacement root, cluster, purpose and version.
/// If the old code is lost, the customer needs independent access to every
/// required key from its surviving holder. The recovery code and plaintext
/// SMKs stay out of this exchange.
type RootSlotRequest@C2 {
    current@1: core.RootKey
    replacement@2: core.RootKey
    slots@3: []core.SecretKeyslot
    laws value {
        recovery_only@1 {
            assert current.revoked_at is absent && replacement.revoked_at is absent
            assert replacement.smk_recovery == Symmetric
            assert all s in slots : s.recipient is Recovery r && r.root_key_id == current.id
        }
    }
}

/// Staged records for the proposed root. The customer validates these
/// against the authenticated key inventory before confirming the exchange.
/// The proposed IDs must still be available at commit.
type PreparedRoot@C1 {
    root@1: core.RootKey
    slots@2: []core.SecretKeyslot
    custody@3: []core.CustodialKeyRecovery
    laws value {
        replacement_only@1 {
            assert root.revoked_at is absent
            assert all s in slots : s.recipient is Recovery r && r.root_key_id == root.id
            assert all c in custody : c.root_key_id == root.id
        }
        matching_wraps@2 {
            assert all s in slots where s.recipient is Recovery r : (root.smk_recovery == Symmetric) == (r.wrap is SymmetricWrap)
        }
    }
}

type RootAdmin {
    user_id@1: u64
    name@2: string
    status@3: core.User.UserStatus
}

type NewAdmin {
    proof@1: RootProof
    name@2: string
    password@3: ?string
}

type AdminRecovery {
    proof@1: RootProof
    user_id@2: u64
    password@3: ?string
}

protocol Client@1 {
    /// List accounts eligible for root recovery.
    operation RootAdmins@15 {
        messages {
            Request@1: RootProof
            Result@2: []RootAdmin
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            root_key@1 {
                prose "The author is a root key that is not revoked."
            }
        }
    }

    /// Create the user and grant and authenticate this connection.
    operation CreateRootAdmin@16 {
        messages {
            Request@1: NewAdmin
            Authenticated@2: SignedIn
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Authenticated -> end
            Processing on server.Refused -> end
        }

        laws access {
            root_key@1 {
                prose "The author is a root key that is not revoked."
            }
        }
    }

    /// Replace credentials, invalidate existing sessions and authenticate this
    /// connection.
    operation RecoverRootAdmin@17 {
        messages {
            Request@1: AdminRecovery
            Authenticated@2: SignedIn
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Authenticated -> end
            Processing on server.Refused -> end
        }

        laws access {
            root_key@1 {
                prose "The author is a root key that is not revoked. The user to recover is an approved user who is a cluster admin."
            }
        }
    }

    /// Authenticate the administrator's choice of key and strategy before
    /// preparing recovery. Only Symmetric takes the Slots and Wrapped steps.
    /// For Asymmetric the holders wrap their SMKs to the new public key.
    /// The customer checks the proposed root and each recovery path
    /// locally. Confirmation binds the exact prepared set to the
    /// replacement root. Recheck the administrator, previous root
    /// and coverage at commit. Cancellation leaves the active root unchanged
    /// but cannot retract recovery material already delivered.
    operation RotateRootKey@18 {
        messages {
            Request@1: RootReplacement
            Prepared@2: PreparedRoot
            Confirm@3: RootProof
            Result@4: core.RootKey.id
            Refused@5: Failure
            Slots@6: RootSlotRequest
            Wrapped@7: []core.SymmetricWrap
        }

        transitions {
            start on client.Request -> Preparing
            Preparing on server.Slots -> Wrapping
            Wrapping on client.Wrapped -> Staging
            Staging on server.Prepared -> Checking
            Staging on server.Refused -> end
            Preparing on server.Prepared -> Checking
            Preparing on server.Refused -> end
            Checking on client.Confirm -> Committing
            Committing on server.Result -> end
            Committing on server.Refused -> end
        }

        laws access {
            cluster_admin@1 {
                prose "The author is a cluster admin acting in person. An agent session cannot rotate the root key."
            }
        }
    }
}
