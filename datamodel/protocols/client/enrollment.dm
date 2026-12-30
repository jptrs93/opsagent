import "wire"

/// The common name of the signed request is the lowercase hexadecimal form
/// of the proposed node's reported.tls_key_fingerprint, the SHA-256 digest
/// of its ECDSA P-256 public key encoded as DER SubjectPublicKeyInfo. The
/// node proves its signing key by Node.enrollment_signature, which enters
/// the log with the request.
type Enrollment {
    write@2: ProposedWrite
    certificate_request@3: bytes
    cluster_protocol_version@4: u32
}

type CertificateRequest {
    certificate_request@1: bytes
    cluster_protocol_version@2: u32
    software_version@3: string
    /// The control checkpoint the node starts from in place of genesis.
    checkpoint@4: ?wire.CheckpointPin
}

/// The enrollee verifies control against its installed anchor before dialling.
type EnrollmentAccepted {
    node_id@1: u64
    control@2: wire.ControlSequence
    node_name@3: string
    connectivity@4: wire.ClusterConnectivity
}

protocol Client@1 {
    /// Verify the invite and signed CSR against the proposed TLS key fingerprint.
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
                prose "The author is a node invite. The TLS key fingerprint of the node is that of the key in the certificate request."
            }
            signing_identity@2 {
                prose "Verify the NodeInviteKey signature over the proposal and Node.enrollment_signature under the proposed signing key. Admission approves that exact key."
            }
        }
    }

    /// Poll with proof of the existing TLS key. Acceptance returns the
    /// assigned identity, routes and signed control history.
    operation EnrollmentStatus@49 {
        messages {
            Request@1: CertificateRequest
            Unknown@2: Empty
            Pending@3: Empty
            Rejected@4: Empty
            Accepted@5: EnrollmentAccepted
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
                prose "Verify the CSR signature under the requested public key and check current membership before returning an accepted result."
            }
        }
    }
}
