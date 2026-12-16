import "entities/core"
import "protocols"

/// Proposed secret commitments and release material. Signing credentials,
/// root recovery, assignments and operational pairs live in entities/core.
laws global secret_keys@G1 {
    part_hashed_apart@1 {
        prose "Hash each ciphertext part separately in the mutation commitment. A viewer receives the part hash. A rename or directory change preserves the content and all its commitments."
    }
    author_commitment@2 {
        prose "For a custodial write the signed operation commits to placement, key ID, value ciphertext hash and hash of the complete inner DataKeyWrap including its proof. The keeper adds its seal outside that signature. The block also commits to the actual seal."
    }
    local_material@3 {
        prose "Only SecretKeyslot and CustodialKeyRecovery carry encrypted copies of the operational keys they protect. Private shares, join offsets, unsealed wraps, plaintext values, data keys and release contributions never enter the log."
    }
}

/// Candidate transport for transient releases. The root recovery
/// scheme is selected independently in core.WrapKey.
enum ReleaseScheme { HpkeX25519@1 }

type ReleaseKey {
    scheme@1: ReleaseScheme
    public_key@2: core.NonEmptyBytes
}

/// The same placement, naming, retention and access laws as core.Secret.
/// The engine selects the required protection from the purpose of the secret.
type Secret@R1 {
    id@1: u64 [key]
    key@2: core.FileName
    space_id@3: ?core.Space.id
    directory_id@4: ?core.VaultDirectory.id
    content@5: oneof { core.Secret.PrimarySealed@1 | core.Secret.CustodialSealed@2 }
    laws global {
        protection@1 {
            prose "Each space secret uses CustodialSealed for its own space. An internal ingress ACME private key uses CustodialSealed for the system scope. System credentials consumed by the primary use PrimarySealed. The caller cannot downgrade protection."
        }
        key_epoch@2 {
            prose "A new custodial value uses the current authenticated key epoch of its scope. A retained value keeps its original key ID. Each value encryption uses a fresh data key."
        }
        signed_wrap@3 {
            prose "The primary verifies the writer's proof and signed commitments before admission. Every party applying a share checks the exact inner wrap against the signed commitment for the requested version."
        }
    }
    laws access {
        independently_checked@1 {
            prose "For a custodial release the primary and custodian independently check identity, signature, current entitlement, expiry, verified history extending the observed head, exact content and version. A custodian verifies redacted core including every required authority and entitlement dependency. Refuse missing evidence."
        }
        reveal@2 {
            prose "A session requires secret.reveal on the space secret. No session reveals an internal secret. PrimarySealed uses its separate primary access path."
        }
        runtime_input@3 {
            prose "A node requires a verified current runtime pin or publication entitlement for this version. An ingress TLS key requires the exact certificate reference of the issued attempt and current publication of that hostname."
        }
    }
}

/// One attachment per new custodial value, including ingress issuance.
/// The signed mutation commits to the key ID and hashes of both parts.
/// Retaining a version across a rename requires no attachment.
type CustodialWriteParts {
    mutation_position@1: u32
    key_id@2: core.CustodialKey.id
    encrypted_value@3: core.NonEmptyBytes
    wrap@4: protocols.DataKeyWrap
}
