// A user comes into existence by following an invite and is locked until a
// cluster admin approves it. A recovery sets new credentials and locks the
// user until a cluster admin approves it. A locked user signs in and reaches
// its own record and credentials, and its grants do not apply. See
// docs/future-work/user-invites-approval-and-recovery.md.
//
// With keys, locked means the user has no approved key. The key of a user is
// not a field yet.

type User@9 root {
    reserve @6
    id@1: u64 [key]
    name@2: ?string [min_length = 1]
    authentication@3: type UserAuthentication {
        web_authn_id@1: bytes [mutable = false]
        credentials@2: []type WebAuthnCredential {
            id@1: bytes [min_length = 1]
            data@2: bytes [min_length = 1]
            label@3: string
            created_at@4: i64 [mutable = false]
            last_used_at@5: ?i64
        }
    }
    email@4: ?string [min_length = 1]
    password_hash@5: ?string [min_length = 1]
    status@7: enum UserStatus {
        Active@1
        UnapprovedLocked@2
        RecoveringLocked@3
    }
    // the invite the user followed
    invite@8: ?UserInvite.id [mutable = false]
    laws {
        user_name where name is present {
            unique (name)
        }
        user_email where email is present {
            unique (email)
        }
        unapproved_followed_an_invite {
            forbid status == UnapprovedLocked && invite is absent
        }
        not_unapproved_again on update {
            forbid before.status != UnapprovedLocked && after.status == UnapprovedLocked
        }
        credential_ids_distinct {
            assert all c in authentication.credentials : (count d in authentication.credentials where d.id == c.id) == 1
        }
        credential_ids_unique [scan = true] {
            forbid any x in authentication.credentials : any b in User where b.id != id : any y in b.authentication.credentials : x.id == y.id
        }
    }
}
