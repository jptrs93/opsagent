import "control"
import "entities/core"
import "wire"

/// Each fresh challenge belongs to this invocation alone.
type PasskeyOptions {
    challenge@1: [32]u8
    relying_party_id@2: string
    require_user_verification@3: bool
}

type RegistrationOptions {
    options@1: PasskeyOptions
    relying_party_name@2: string
    user_handle@3: bytes
    user_name@4: string
    display_name@5: string
    algorithms@6: []i32
    excluded_credential_ids@7: []bytes
    require_resident_key@8: bool
}

/// Preserve the signed client data exactly as supplied by the authenticator API.
type PasskeyAssertion {
    credential_id@1: bytes
    client_data_json@2: bytes
    authenticator_data@3: bytes
    signature@4: bytes
    user_handle@5: ?bytes
}

/// Only fresh sign-ins issue a credential. ResumeSession never echoes it.
type SignedIn {
    session@1: SessionInfo
    credential@2: Credential
}

/// The current signing policy, signer keys and control reference a
/// root signer needs to prepare an administrative or recovery write.
/// No recovery copy or private browser credential is sent.
type AdminContext {
    tenant@1: [32]u8
    signing@2: control.RootSigning
    relying_party_id@4: string
    issued_at@5: i64
    /// The author ID for a root write.
    control_seq@6: control.EntityVersion
    /// The root write digest binds the proposal to this control head.
    control_head@7: [32]u8
    /// The principal of each signer of signing, in the same order.
    signers@8: []control.ControlPrincipal
}

type LoginMethods {
    passkey_enabled@1: bool
    local_ca_available@3: bool
    admin@4: ?AdminContext
}

/// An ephemeral challenge scoped to a connection and operation.
type KeyChallenge {
    tenant@1: [32]u8
    challenge@2: [32]u8
}

type KeyAssertion {
    username@1: string
    /// Ed25519 or an uncompressed P-256 point.
    public_key@2: bytes
    signature@3: bytes
}

/// Fresh, connection-bound WebAuthn challenge material. Only the
/// authenticated owner receives this context. Signing keys are public.
type SigningContext {
    tenant@1: [32]u8
    nonce@2: [16]u8
    relying_party_id@3: string
    credentials@4: []core.UserKey
    signing_keys@5: []core.UserSigningKey
    issued_at@6: i64
    agent_keys@7: []core.AgentSigningKey
    /// Only cluster administrators receive candidate public credentials.
    pending_keys@8: []core.UserKey
    user_handle@11: bytes
    write_trust@12: control.VerificationPolicy.WriteTrust
    /// Acceptance time of each signing_keys version, in the same order.
    signing_key_times@13: []i64
    /// Acceptance time of each agent_keys version, in the same order.
    agent_key_times@14: []i64
    /// Scope zero denotes cluster authorisation. Other IDs name visible spaces.
    authorisation@15: []type AuthorisationHead {
        scope@1: u64
        seq@2: u64
        history@3: [32]u8
        state@4: [32]u8
    }
    anchor@16: AuthorisationAnchor
}

/// Commitments are ordered by scope. No other scope's grants are included.
type AuthorisationAnchor {
    core_history@1: [32]u8
    retained@2: [32]u8
    directory@3: [][32]u8
    block_seq@4: u64
}

type AccountView {
    user_id@1: u64
    name@2: ?string
    email@3: ?string
    /// One for each live WebAuthn UserKey of the user.
    passkeys@5: []type AccountPasskey {
        /// The WebAuthn credential ID.
        id@1: bytes
        label@2: string
        /// The time of the block that created the key.
        created_at@3: i64
        /// The time of the newest UserSession that names the key.
        last_used_at@4: ?i64
    }
    status@6: core.User.UserStatus
    cluster_admin@7: bool
    signing@8: ?SigningContext
}

protocol Client@1 {
    /// The root signs a new user, its profile, its cluster administrator grant and one
    /// permanent credential. No login.
    operation AdmitAdmin@64 {
        messages {
            Request@1: ProposedWrite
            Result@2: Empty
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    /// Begin unauthenticated. Accept a proof once for this unexpired challenge.
    /// Refuse concurrent login attempts, including while waiting for Proof.
    /// Bind the connection after session creation commits. A refusal leaves
    /// the connection unauthenticated.
    operation PasskeyLogin@5 {
        messages {
            Begin@1: Empty
            Challenge@2: PasskeyOptions
            Proof@3: PasskeyAssertion
            Authenticated@4: SignedIn
            Refused@5: Failure
        }

        transitions {
            start on client.Begin -> Starting
            Starting on server.Challenge -> AwaitingProof
            Starting on server.Refused -> end
            AwaitingProof on client.Proof -> Verifying
            Verifying on server.Authenticated -> end
            Verifying on server.Refused -> end
        }
    }

    /// Public sign-in policy for this cluster.
    operation AuthMethods@7 {
        messages {
            Request@1: Empty
            Result@2: LoginMethods
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            anyone@1 {
                prose "No author is asked."
            }
        }
    }

    /// Prove possession of a live Ed25519 or P-256 key. Consume the
    /// challenge once. Only the resulting read session enters the log.
    operation KeyLogin@72 {
        messages {
            Begin@1: Empty
            Challenge@2: KeyChallenge
            Proof@3: KeyAssertion
            Authenticated@4: SignedIn
            Refused@5: Failure
        }

        transitions {
            start on client.Begin -> Starting
            Starting on server.Challenge -> AwaitingProof
            Starting on server.Refused -> end
            AwaitingProof on client.Proof -> Verifying
            Verifying on server.Authenticated -> end
            Verifying on server.Refused -> end
        }
    }

    /// Close a read session using the authenticated connection in either
    /// trust mode. Supply a nonce. A write proof is optional.
    operation RevokeSession@9 {
        messages {
            Request@1: ProposedWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            own_session@1 {
                prose "The caller is the owning user in person. Submit exactly one complete UserSession update at the next version. Change only status from Active to Revoked."
            }
        }
    }

    /// Return the account of the bound user: its name, its sign-in methods,
    /// its passkeys and its signing context.
    operation Account@10 {
        messages {
            Request@1: Empty
            Result@2: AccountView
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            own_account@1 {
                prose "A user (themselves and not their agent) reads their own account."
            }
        }
    }
}
