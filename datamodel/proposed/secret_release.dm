import "entities/reported"
import "entities/core"
import "protocols"

/// Earlier design retained for the independent custody review. The live
/// format for both suites is protocols.ReleaseRequest in client/secrets.dm.
/// Proposed signed TDH2a payloads for client reveal and node runtime inputs. A reveal and
/// its private calls are transient. They create no event or audit entity.
/// GenerateSecret has no successor. A client can generate a value locally.
type SecretRevealRequest@C1 {
    cluster_id@1: [32]u8
    requester@2: oneof {
        reported.UserSession.id@1
        reported.AgentSession.id@2
        core.InstanceSession.id@3
        core.Node.id@4
    }
    secret@3: core.SecretRef
    /// Commitment to the exact signed content including key ID and wrap hash.
    content_hash@4: [32]u8
    recipient@5: ReleaseKey
    request_id@6: core.NonEmptyBytes
    expires_at@7: i64
    observed_core_head@8: [32]u8
    purpose@9: enum ReleasePurpose {
        SessionReveal@1
        RuntimeInput@2
        IngressCertificate@3
    }
    signature@10: core.NonEmptyBytes
    laws value {
        signed_request@1 {
            prose "Sign all preceding fields. SessionReveal requires a session. RuntimeInput and IngressCertificate require a node. Use a fresh recipient key per request. The session or node signing key must be independently authenticated."
        }
    }
}

/// A private call within the same exchange. The primary may try multiple
/// pairs. The secret guard opens the outer seal only. The receiving custodian
/// checks this wrap and its proof against verified state before applying a share.
type ContributionRequest {
    request@1: SecretRevealRequest
    pair_id@2: core.CustodianPair.id
    wrap@3: protocols.DataKeyWrap
}

/// Each party encrypts its own partial point to the signed recipient.
/// Authenticate the role, pair, request digest and encrypted result.
type EncryptedContribution {
    request_hash@1: [32]u8
    pair_id@2: core.CustodianPair.id
    role@3: enum Role { Primary@1 | Custodian@2 }
    ciphertext@4: core.NonEmptyBytes
    signature@5: core.NonEmptyBytes
}

/// The requester opens both contributions locally, derives the wrapping
/// key, opens the DEK and decrypts the verified value. No plaintext reply.
type SecretRevealResult@C2 {
    encrypted_value@1: core.NonEmptyBytes
    wrap@2: protocols.DataKeyWrap
    primary@3: EncryptedContribution
    custodian@4: EncryptedContribution
    laws value {
        matching_pair@1 {
            assert primary.pair_id == custodian.pair_id
            assert primary.request_hash == custodian.request_hash
            assert primary.role == Primary && custodian.role == Custodian
        }
        exact_release@2 {
            prose "Check both signatures against the selected pair for the requested key epoch, the request digest and the value and wrap commitments. Never combine contributions from different replies unless all bindings match."
        }
    }
}

/// Replaces the issued payload in core.AcmeIssuanceAttempt. The initiator
/// submits this and the encrypted private key in one signed operation.
type AcmeIssuedCertificate@C3 {
    certificate_chain@1: core.NonEmptyBytes
    private_key@2: core.SecretRef
    not_before@3: i64
    not_after@4: i64
    laws global {
        issued_key@1 {
            prose "The initiator generates the private key locally and encrypts it with a fresh DEK wrapped using the system custodial public key. The reference pins the internal secret version written with this issuance. The public chain covers the attempt hostname and stated interval. A publisher checks the recovered key matches the certificate before serving it."
        }
    }
}
