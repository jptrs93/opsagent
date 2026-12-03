// A session of a user. Every session names its user.
//
// A session is an entity of core: a holder of core has the sessions, so a
// write made in a session is checked against the session it names and
// carries no certificate.
//
// Agreed on 2026-12-03 as the final form, and not written in the types
// below, which state the session of 2026-12-02: a sign-in creates a read
// session, which is outside core and holds the token hash, the address and
// the user agent. The first write steps up and creates a write session,
// which is the session of core. It holds a public key, its window and the
// certificate the user key signed, and no token. The fields are proposed in
// docs/future-work/user-signed-mutations-and-two-key-secrets.md, under
// "Read sessions and write sessions".
//
// A session has no kind. A link is not a session: an invite and a recovery
// are entities of their own (UserInvite, UserRecovery). A request made with
// a root key has no session (see RootKey). The session that names no user is
// gone with the master password. What a session may reach follows from the
// status of its user.

type UserSession@19 root {
    reserve @4, @10, @11, @12
    id@1: u64 [key]
    session_id@2: string [min_length = 1, mutable = false]
    user_id@3: User.id [mutable = false]
    expires_at@5: i64 [mutable = false]
    revoked_at@6: ?i64
    requesting_address@7: string [mutable = false]
    user_agent@8: string [mutable = false]
    token_hash@9: ?bytes [min_length = 1, mutable = false]
    laws {
        user_session_id {
            unique (session_id)
        }
        revoked_once on update {
            assert before.revoked_at is absent || before.revoked_at == after.revoked_at
        }
        never_deleted on delete {
            forbid true
        }
    }
}
