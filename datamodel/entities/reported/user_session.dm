import "entities/core"

/// Read authentication lives in reported. A signed core write carries
/// its own authority and never needs this record for replay.
type UserSession@R18 {
    id@1: u64 [key]
    session_id@2: core.NonEmptyString
    user_id@3: core.User.id
    expires_at@4: i64
    revoked_at@5: ?i64
    requesting_address@6: string [redact]
    user_agent@7: string [redact]
    token_hash@8: ?core.NonEmptyBytes [redact]
    /// The passkey of the sign-in. A password sign-in names none.
    user_key_id@9: ?core.UserKey.id
    laws instance {
        revoked_once@1 on update {
            assert before.revoked_at is absent || before.revoked_at == after.revoked_at
        }
        never_deleted@2 on delete {
            forbid true
        }
        fixed_after_creation@3 on update {
            immutable (session_id, user_id, expires_at, requesting_address, user_agent, token_hash, user_key_id)
        }
    }
    laws entity {
        user_session_id@4 {
            unique (session_id)
        }
    }
    laws global {
        user_active_at_creation@5 on create {
            prose "Creating a UserSession requires its user to be Active."
        }
    }
    laws access {
        owner@1 {
            prose "A UserSession is owned by its user. Only that user (themselves and not their agent) views or revokes it."
        }
    }
}
