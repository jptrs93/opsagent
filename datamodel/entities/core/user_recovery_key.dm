/// One copy of a UserRecovery link. The issuer signs the create with
/// ID zero at copy time. Registration assigns the ID independently of
/// redemption. Both operations require a live issuer and an open parent.
type UserRecoveryKey@R48 {
    id@1: u64 [key]
    recovery_id@2: UserRecovery.id
    issuer_signing_key_id@3: UserSigningKey.id
    public_key@4: [32]u8
    target_user_id@5: User.id
    laws access {
        issuer@3 {
            prose "Only a live cluster administrator's own UserSigningKey can sign this create. Each use must recheck that authority and the parent policy."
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
