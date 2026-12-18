import "entities/core"

/// The exchange carries one established epoch with its cluster and suite.
/// MintOffer identifies a pending epoch separately.
/// For a write the key must match the current record in that scope.
/// For a release it is the record named by the stored key_id.
type CustodyKeyContext {
    cluster@1: [32]u8
    suite@2: core.CustodySuite
    key@3: core.CustodialKey
}

/// The writer creates this inner wrap using the scope's public key.
/// Its ciphertext holds the encrypted DEK. The keeper seals the whole
/// encoded record before storage and opens that seal for a release.
type DataKeyWrap {
    point@1: [32]u8
    ciphertext@2: bytes
    challenge@3: [32]u8
    response@4: [32]u8
    /// A second ephemeral point under the independent base for TDH2a.
    second@5: ?[32]u8
    /// The original author and first mutation before assignment and sealing.
    origin@6: [32]u8
}

/// Once the scope has a public key, writing needs no custodian online.
/// The custodial digest is SHA-256 of "OpenDeploy/custodial-write/v1",
/// the event header hash and the ordered authored mutation hashes.
/// For the first Secret, omit value and sealed from the proposal and
/// commit to H(varint(key_id)), H(encrypted_value) and H(canonical DataKeyWrap).
/// Acceptance prepends the digest of the redacted partition to these
/// three commitments.
/// The keeper seals the wrap against the resolved ID and content hash.
type CustodialWriteParts {
    custody@1: CustodyKeyContext
    encrypted_value@2: core.NonEmptyBytes
    wrap@3: DataKeyWrap
}

type SecretWrite {
    write@1: AuthoredWrite
    parts@2: ?CustodialWriteParts
}

type ReleaseContext {
    cluster@1: [32]u8
    requester@2: enum Requester {
        UserSession@1
        AgentSession@2
        InstanceSession@3
        Node@4
    }
    requester_id@3: u64
    reference@4: core.SecretRef
    content_hash@5: [32]u8
    expires_at@6: i64
    observed_core_head@7: [32]u8
    purpose@8: enum ReleasePurpose {
        SessionReveal@1
        RuntimeInput@2
        IngressCertificate@3
    }
    custodial@9: bool
    issued_at@10: i64
}

type ReleaseRecipient {
    public_key@1: [32]u8
    request_id@2: [32]u8
}

type ReleaseRequest {
    context@1: ReleaseContext
    recipient@2: ReleaseRecipient
    signature@3: ?bytes
}

type EncryptedContribution {
    request_hash@1: [32]u8
    /// Standard identifies the holder's assignment. Both threshold
    /// contributions name the same committed pair.
    source@2: oneof { core.CustodyAssignment.id@1 | core.CustodianPair.id@2 }
    role@3: enum ShareRole { Primary@1 | Custodian@2 }
    ephemeral@4: [32]u8
    ciphertext@5: bytes
    signature@6: ?bytes
    /// The public verification point for this holder.
    verification@7: [32]u8
}

type ReleasedValue {
    content@1: oneof {
        type PrimaryValue {
            data@1: bytes
        }@1
        type CustodialRelease {
            parts@1: CustodialWriteParts
            /// Standard custody returns only a recipient-encrypted value.
            /// TDH2a returns two proof-bearing partials.
            primary@2: ?EncryptedContribution
            custodian@3: EncryptedContribution
        }@2
    }
}

type GeneratePassword {
    key@1: string
    /// SystemSpace: a system secret, which has no space
    space@2: oneof {
        type SystemSpace {
        }@1
        type NamedSpace {
            id@1: u64
        }@2
    }
    directory_id@3: ?u64
    length@4: u32
    include_symbols@5: bool
}

type CertificateQuery {
    secret@1: core.SecretRef
    hostname@2: string
}

type CertificateCheck {
    result@1: enum Result {
        Ok@1
        InvalidCertificateOrKey@2
        HostnameNotCovered@3
        Expired@4
    }
    not_after@2: ?i64
}

type SecretsStatus {
    unlocked@1: bool
    root_key_configured@2: bool
    root_key_rotation_due@3: bool
}

protocol Client@1 {
    /// Return the established write key. A pending latest epoch returns
    /// Unavailable until the custodian completes its exchange.
    operation CustodialKey@58 {
        messages {
            Request@1: u64
            Result@2: CustodyKeyContext
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            session@1 {
                prose "An authenticated session can request a public space encryption key. The write checks access."
            }
        }
    }

    /// Return the release context of a reveal of this version, which the
    /// requester binds its ReleaseRequest to.
    operation PrepareReveal@59 {
        messages {
            Request@1: core.SecretRef
            Result@2: ReleaseContext
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            session@1 {
                prose "Preparing a release requires the same authority as revealing the exact version."
            }
        }
    }

    /// Recheck the binding and reveal authorization for this exact version.
    operation RevealSecret@44 {
        messages {
            Request@1: ReleaseRequest
            Result@2: ReleasedValue
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            reveal@1 {
                prose "Revealing a Secret requires secret.reveal on it. Revealing a system secret that is not internal requires cluster.configure. An internal secret is revealed to no author."
            }
        }
    }

    /// Primary credentials only. For a custodial certificate the authorized
    /// client opens the release and checks the key locally.
    operation CheckCertificate@45 {
        messages {
            Request@1: CertificateQuery
            Result@2: CertificateCheck
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            reveal@1 {
                prose "Checking the certificate in a Secret requires secret.reveal on it. Checking that of a system secret that is not internal requires cluster.configure. An internal secret is read for no author."
            }
        }
    }

    /// A root proof authorizes opening the local machine slots. If the
    /// machine key is lost, the customer must restore the slots offline.
    operation UnlockSecrets@46 {
        messages {
            Request@1: RootProof
            Result@2: SecretsStatus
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
}
