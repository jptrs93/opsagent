import "wire"

/// The proposed secondary's immutable reported.identifier and the signed
/// request's common name are the lowercase hexadecimal SHA-256 digest of
/// the Ed25519 public key encoded as DER SubjectPublicKeyInfo.
type Enrollment {
    /// Empty when the write is signed by a registered NodeInviteKey.
    invite@1: string
    write@2: AuthoredWrite
    certificate_request@3: bytes
    cluster_protocol_version@4: u32
    /// For signed invites the worker also proves possession of its
    /// permanent Ed25519 signing key over the ASCII bytes of
    /// "OpenDeploy worker enrollment v1" followed by the 32-byte
    /// WriteProof challenge. Only the invite signature enters the log.
    worker_signature@5: ?bytes
}

type CertificateRequest {
    certificate_request@1: bytes
    cluster_protocol_version@2: u32
    software_version@3: string
}

type NodeCertificate {
    node_id@1: u64
    node_name@2: string
    ca_certificate@3: bytes
    node_certificate@4: bytes
}

protocol Client@1 {
    /// A caller allowed to create nodes can obtain the SHA-256 digest of the
    /// cluster CA public key encoded as DER SubjectPublicKeyInfo.
    operation ClusterCaFingerprint@47 {
        messages {
            Request@1: Empty
            Result@2: [32]u8
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            may_enrol@1 {
                prose "Reading the fingerprint of the cluster authority requires node.enrol."
            }
        }
    }

    /// Verify the invite and signed CSR against the proposed node identifier.
    /// The committed receipt contains only the requested node.
    operation EnrollmentRequest@48 {
        messages {
            Request@1: Enrollment
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            link@1 {
                prose "The author is a node invite. The identifier of the node is that of the key in the certificate request."
            }
            signing_identity@2 {
                prose "For a signed invitation, verify the NodeInviteKey signature over the proposal and a separate proof from the proposed signing key. The signed CSR binds Node.signing_public_key through its organizational unit. Admission approves that exact key."
            }
        }
    }

    /// Poll with a signed CSR for the same key, including after restart or
    /// expiry. A current secondary member receives a freshly issued certificate.
    operation EnrollmentStatus@49 {
        messages {
            Request@1: CertificateRequest
            Unknown@2: Empty
            Pending@3: Empty
            Rejected@4: Empty
            Accepted@5: NodeCertificate
            Refused@6: Failure
        }

        transitions {
            start on client.Request -> Checking
            Checking on server.Unknown -> end
            Checking on server.Pending -> end
            Checking on server.Rejected -> end
            Checking on server.Accepted -> end
            Checking on server.Refused -> end
        }

        laws access {
            key@1 {
                prose "The author is the machine of the node asked about."
            }
        }
    }
}
