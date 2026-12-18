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

type PasskeyRegistration {
    credential_id@1: bytes
    client_data_json@2: bytes
    attestation_object@3: bytes
    transports@4: []string
}

/// Only fresh sign-ins issue a credential. ResumeSession never echoes it.
type SignedIn {
    session@1: SessionInfo
    credential@2: Credential
}

/// Public parameters of the founding administrative key. No root
/// recovery envelopes or private browser credential are sent.
type AdminContext {
    tenant@1: [32]u8
    salt@2: bytes
    public_key@3: [32]u8
    relying_party_id@4: string
    issued_at@5: i64
}

type LoginMethods {
    passkey_enabled@1: bool
    passkey_required@2: bool
    local_ca_available@3: bool
    admin@4: ?AdminContext
}

type PasswordCredentials {
    username@1: string
    password@2: string
}

/// Fresh, connection-bound WebAuthn challenge material. Only the
/// authenticated owner receives this context. Signing keys are public.
type SigningContext {
    tenant@1: [32]u8
    nonce@2: [32]u8
    relying_party_id@3: string
    credentials@4: []core.UserKey
    signing_keys@5: []core.UserSigningKey
    issued_at@6: i64
    agent_keys@7: []core.AgentSigningKey
    /// Only cluster administrators receive candidate public credentials.
    pending_keys@8: []core.UserKey
    /// The owner signs profile edits over the exact resulting body.
    /// Other account fields come from AccountView.
    user_version@9: u32
    invite@10: ?u64
    user_handle@11: bytes
    write_trust@12: core.ControlPolicy.WriteTrust
}

type AccountView {
    user_id@1: u64
    name@2: ?string
    email@3: ?string
    has_password@4: bool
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

type PasswordChange {
    current@1: ?string
    next@2: string
}

protocol Client@1 {
    /// The founding administrative key signs a new user, its cluster
    /// administrator grant and one permanent ES256 credential. No login.
    operation AdmitAdmin@64 {
        messages {
            Request@1: AuthoredWrite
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

    /// Authenticate this connection after session creation commits.
    /// Refuse while another operation that binds a session is pending.
    operation PasswordLogin@8 {
        messages {
            Request@1: PasswordCredentials
            Authenticated@2: SignedIn
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Authenticated -> end
            Processing on server.Refused -> end
        }
    }

    /// Revoke the named user session and terminate its connections.
    operation RevokeSession@9 {
        messages {
            Request@1: u64
            Result@2: Empty
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            own_session@1 {
                prose "A user (themselves and not their agent) revokes a session of their own that is not yet revoked."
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

    /// Set the name of the bound user.
    operation RenameAccount@11 {
        messages {
            Request@1: string
            Result@2: wire.BlockFrame
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            own_account@1 {
                prose "A user (themselves and not their agent) renames their own account."
            }
        }
    }

    /// Set the password of the bound user.
    operation ChangePassword@12 {
        messages {
            Request@1: PasswordChange
            Result@2: Empty
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            own_account@1 {
                prose "A user (themselves and not their agent) who is Active changes the credentials of their own account."
            }
        }
    }

    /// Bind the registration challenge to the signed-in user. Create the
    /// UserKey of the passkey and return the updated account.
    operation PasskeyRegister@13 {
        messages {
            Begin@1: Empty
            Challenge@2: RegistrationOptions
            Proof@3: PasskeyRegistration
            Registered@4: AccountView
            Refused@5: Failure
        }

        transitions {
            start on client.Begin -> Starting
            Starting on server.Challenge -> AwaitingProof
            Starting on server.Refused -> end
            AwaitingProof on client.Proof -> Verifying
            Verifying on server.Registered -> end
            Verifying on server.Refused -> end
        }

        laws access {
            own_account@1 {
                prose "A user (themselves and not their agent) who is Active changes the credentials of their own account."
            }
        }
    }

    /// Revoke the UserKey of the WebAuthn credential ID, subject to the
    /// active sign-in policy.
    operation DeletePasskey@14 {
        messages {
            Request@1: bytes
            Result@2: Empty
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            own_account@1 {
                prose "A user (themselves and not their agent) removes a passkey of their own account."
            }
        }
    }
}
