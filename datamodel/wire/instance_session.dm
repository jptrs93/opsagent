import "entities/core"

/// What a container and the core of its node exchange for a session of the
/// service account its deployment runs as. See docs/engineering/auth.md,
/// Service accounts.
///
/// - The request is the body of one HTTP POST over the Unix socket of the
/// instance, and the reply the body of its response. A connection carries
/// one request. Both are encoded as the bodies of the API are.
/// - The request names no instance and no account: the listener that takes
/// the connection is the instance, and the state names its account.
/// - The core holds nothing for a container between two requests.
type InstanceSessionRequest@M {
    /// the SHA-256 of a secret the container made
    secret_sha256@1: [32]u8
    /// A fresh Ed25519 key per session.
    signing_public_key@2: [32]u8
}

type InstanceSessionReply@M {
    result@1: oneof {
        type InstanceSessionGranted {
            /// the bearer token is "s_<session_id>.<secret>"
            session_id@1: u64
            /// how long the container waits before it asks for the next session
            renew_after_seconds@2: u32
            /// "https://host:port"
            api_origin@3: string
            /// the CA of the certificate of that origin as PEM, when the primary
            /// signs it with a CA of its own
            api_ca_pem@4: string
            /// The cluster ID, for signing workload writes.
            tenant@5: [32]u8
            service_account@6: core.ServiceAccountRef
        }@1
        type InstanceSessionError {
            kind@1: oneof {
                type InstanceSessionTemporary {
                    retry_after_seconds@1: u32
                }@1
                type InstanceSessionRefused {
                }@2
            }
            /// for a log
            message@2: string
        }@2
    }
}

/// Where a workload reaches the API of the primary, as the primary states it
/// to a node at the head of a session.
type ApiEndpoint {
    /// "https" or "http"
    scheme@1: string
    /// the first hostname of the public listener, and the underlay address
    /// of the primary when the settings state none
    host@2: string
    port@3: u32
    ca_pem@4: string
}
