import "control"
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
/// Its ciphertext holds the encrypted DEK. The secret guard seals the whole
/// encoded record before storage and opens that seal for a release.
type DataKeyWrap {
    point@1: [32]u8
    ciphertext@2: bytes
    challenge@3: [32]u8
    response@4: [32]u8
    /// A second ephemeral point under the independent base for TDH2a.
    second@5: ?[32]u8
    /// The proposed header and first mutation before assignment and sealing.
    /// Include the initial placement mutation for a user-managed create or clone.
    origin@6: [32]u8
}

/// Once the scope has a public key, writing needs no custodian online.
/// The author signs the complete proposal, including the initial placement
/// on creation or cloning and every change to a referring pin.
/// For the first Secret, omit sealed from the proposal and
/// commit to H(varint(key_id)), H(encrypted_value) and H(canonical DataKeyWrap).
/// For the accepted mutation, derive the body commitment using the
/// digest of the redacted partition followed by these three digests.
/// Only the redacted core frame carries this list.
/// The secret guard seals the wrap against the resolved ID and content hash.
type CustodialWriteParts {
    custody@1: CustodyKeyContext
    encrypted_value@2: core.NonEmptyBytes
    wrap@3: DataKeyWrap
}

type SecretWrite {
    write@1: ProposedWrite
    parts@2: CustodialWriteParts
}

type ReleaseContext@C10 {
    cluster@1: [32]u8
    requester@2: enum Requester {
        InstanceSession@3
        Node@4
        UserSigningKey@5
        AgentSigningKey@6
    }
    requester_id@3: u64
    reference@4: core.SecretRef
    expires_at@6: i64
    observed_block@7: u64
    control_head@9: [32]u8
    purpose@8: enum ReleasePurpose { SessionReveal@1 | RuntimeInput@2 | SourceFetch@3 }
    /// Present exactly for SourceFetch. The assignment identifies the
    /// pinned deployment version, its source and its consuming space.
    instance_id@10: ?core.Instance.id
    laws value {
        requester_for_purpose@1 {
            prose "SourceFetch requires a Node and one instance ID. RuntimeInput requires a Node and no instance ID. SessionReveal requires a non-node requester and no instance ID. The purpose must match the exchange."
        }
    }
}

type ReleaseRecipient {
    public_key@1: [32]u8
}

type ReleaseRequest {
    context@1: ReleaseContext
    recipient@2: ReleaseRecipient
    signature@3: [64]u8
}

/// One side's part of a release, sealed to the recipient key of the
/// request. The author is the principal that contributes, and the source
/// says which key or pair it serves. The author signs the contribution with
/// its Ed25519 key: the signature covers the request hash, the source, the
/// role, the author and the sealed result. The requester checks these
/// bindings before it decrypts.
type ReleaseContribution@C8 {
    request_hash@1: [32]u8
    /// Standard identifies the holder's entitlement, or the leader and the
    /// standbys for a key of the leader scope. Both threshold contributions
    /// name the same committed pair.
    source@2: CustodySource
    role@3: enum ShareRole { Leader@1 | Custodian@2 }
    ephemeral@4: [32]u8
    ciphertext@5: bytes
    /// The public verification point for this holder.
    verification@6: [32]u8
    author@7: control.ControlPrincipal.id
    signature@8: [64]u8
    laws value {
        authority@1 {
            prose "The signature verifies under the Ed25519 key of author. A Leader contribution is by the principal of the LeaderAssignment. A Custodian contribution is by the principal of the entitlement that the source names, directly or as the holder of its pair, and by the principal of the LeaderAssignment for a key of the leader scope."
        }
    }
}

type ReleasedValue {
    content@1: type CustodialRelease {
        parts@1: CustodialWriteParts
        /// Standard custody returns only a recipient-encrypted value.
        /// TDH2a returns two proof-bearing partials.
        leader@2: ?ReleaseContribution
        custodian@3: ReleaseContribution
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

type CustodialKeyRequest {
    scope@1: control.CustodyScopeId
}

protocol Client@1 {
    /// Return the established write key of a scope. A pending latest epoch
    /// returns Unavailable until the custodian completes its exchange.
    operation CustodialKey@58 {
        messages {
            Request@1: CustodialKeyRequest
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
                prose "An authenticated session can request the public encryption key of any scope. The write checks access."
            }
        }
    }

    /// Transient. Verify the exact version, requester, single-use recipient
    /// key, observed block and expiry before forwarding the same request.
    /// The end requester signs the release digest in both trust modes.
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
                prose "The request states SessionReveal. Revealing a Secret requires secret.reveal on it. Revealing a system secret that is not internal requires cluster.configure. An internal secret is revealed to no author."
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
}
