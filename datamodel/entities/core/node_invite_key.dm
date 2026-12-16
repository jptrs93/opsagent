/// One copy of a NodeInvite link. The issuer signs the create with
/// ID zero at copy time. Registration assigns the ID independently of
/// redemption. Both operations require a live issuer and an open parent.
type NodeInviteKey@R49 {
    id@1: u64 [key]
    invite_id@2: NodeInvite.id
    issuer_signing_key_id@3: UserSigningKey.id
    public_key@4: [32]u8
    /// SHA-256 digest of the cluster CA public key in the install URL.
    ca_fingerprint@5: [32]u8
    laws access {
        issuer@3 {
            prose "Only a live UserSigningKey belonging to a user with node.enrol can sign this create. Each use must recheck that authority and the parent policy."
        }
    }
    laws global {
        unique_copy@4 {
            prose "The public key must be unique across UserInviteKey, UserRecoveryKey and NodeInviteKey records, including spent and expired copies."
        }
    }
    laws instance {
        immutable_key@1 on update { forbid true }
        permanent@2 on delete { forbid true }
    }
}
