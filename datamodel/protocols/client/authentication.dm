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

type LoginMethods {
    reserve @4
    passkey_enabled@1: bool
    passkey_required@2: bool
    local_ca_available@3: bool
}

type PasswordCredentials {
    username@1: string
    password@2: string
}

type AccountView {
    user_id@1: u64
    name@2: ?string
    email@3: ?string
    has_password@4: bool
    passkeys@5: []type AccountPasskey {
        id@1: bytes
        label@2: string
        created_at@3: i64
        last_used_at@4: ?i64
    }
    status@6: core.User.UserStatus
    cluster_admin@7: bool
}

type PasswordChange {
    current@1: ?string
    next@2: string
}

protocol Client@1 {
    reserve @10
    /// Begin unauthenticated. Accept a proof once for this unexpired challenge.
    /// Refuse concurrent login attempts, including while waiting for Proof.
    /// Bind the connection after session creation commits. A refusal leaves
    /// the connection unauthenticated.
    operation PasskeyLogin@6 {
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
    operation AuthMethods@8 {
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
    operation PasswordLogin@9 {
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
    operation RevokeSession@11 {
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

    operation Account@12 {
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
    operation RenameAccount@13 {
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

    operation ChangePassword@14 {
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

    /// Bind the registration challenge to the signed-in user. Return the
    /// updated account after adding the credential.
    operation PasskeyRegister@15 {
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

    /// Remove the credential by its WebAuthn ID subject to the active sign-in
    /// policy.
    operation DeletePasskey@16 {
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
