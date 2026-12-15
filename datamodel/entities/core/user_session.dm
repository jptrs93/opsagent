/// Only an Active user can open or use a session. Following an invite or
/// a recovery link never opens one. Approval enables a fresh sign-in.
///
/// A session is an entity of core: a holder of core has the sessions, so a
/// write made in a session is checked against the session it names and
/// carries no certificate.
///
/// Agreed on 2026-12-03 as the final form, and not written in the types
/// below, which state the session of 2026-12-02: a sign-in creates a read
/// session, which is outside core and holds the token hash, the address and
/// the user agent. The first write steps up and creates a write session,
/// which is the session of core. It holds a public key, its window and the
/// certificate the user key signed, and no token. The fields are proposed in
/// docs/future-work/user-signed-mutations-and-two-key-secrets.md, under
/// "Read sessions and write sessions".
///
/// A session has no kind. A link is not a session: an invite and a recovery
/// are entities of their own (UserInvite, UserRecovery). A request made with
/// a root key has no session (see RootKey). The session that names no user is
/// gone with the master password. What a session may reach follows from the
/// status of its user.
type UserSession@R19 {
    reserve @4, @10, @11, @12
    id@1: u64 [key]
    session_id@2: NonEmptyString
    user_id@3: User.id
    expires_at@5: i64
    revoked_at@6: ?i64
    requesting_address@7: string
    user_agent@8: string
    token_hash@9: ?NonEmptyBytes
    laws instance {
        revoked_once@1 on update {
            assert before.revoked_at is absent || before.revoked_at == after.revoked_at
        }
        never_deleted@2 on delete {
            forbid true
        }
        fixed_after_creation@3 on update {
            immutable (session_id, user_id, expires_at, requesting_address, user_agent, token_hash)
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
