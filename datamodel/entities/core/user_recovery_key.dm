/// One copy of a UserRecovery link. The issuer registers the public key before sharing the URL.
/// Expiry or revocation of the temporary signing key leaves copies valid.
/// Each use requires the active permanent credential, active user and open parent.
type UserRecoveryKey@R48 {
    id@1: u64 [key]
    recovery_id@2: UserRecovery.id
    issuer_signing_key_id@3: UserSigningKey.id
    public_key@4: [32]u8
    target_user_id@5: User.id
    laws access {
        issuer@3 {
            prose "Only a live cluster administrator's own UserSigningKey can sign this create. Each use rechecks the user’s current authority and the parent policy."
        }
    }
    laws global {
        unique_copy@4 {
            prose "The public key must be unique across UserInviteKey, UserRecoveryKey, NodeInviteKey and AgentSessionInviteKey records, including spent and expired copies."
        }
    }
    laws instance {
        immutable_key@1 on update { forbid true }
        permanent@2 on delete { forbid true }
    }
}
