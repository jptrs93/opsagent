// A user comes into existence by following an invite and is locked until a
// cluster admin approves it or rejects it. A recovery sets new credentials
// and locks the user until a cluster admin approves it. A locked user signs
// in and reaches its own record and credentials, and its grants do not
// apply. A rejected user stays as it is: it does not sign in, its sessions
// are of no use, and its name and its email are free for another user. No
// user is deleted. See docs/engineering/auth.md.
//
// With keys, locked means the user has no approved key. The key of a user is
// not a field yet.

type User@R9 {
    reserve @6
    id@1: u64 [key]
    name@2: ?NonEmptyString
    authentication@3: type UserAuthentication@C37 {
        web_authn_id@1: bytes
        credentials@2: []type WebAuthnCredential@C38 {
            id@1: NonEmptyBytes
            data@2: NonEmptyBytes
            label@3: string
            created_at@4: i64
            last_used_at@5: ?i64
            laws instance {
                fixed_after_creation@1 on update {
                    immutable (created_at)
                }
            }
        }
        laws instance {
            fixed_after_creation@1 on update {
                immutable (web_authn_id)
            }
        }
    }
    email@4: ?NonEmptyString
    password_hash@5: ?NonEmptyString
    status@7: enum UserStatus {
        Active@1
        UnapprovedLocked@2
        RecoveringLocked@3
        Rejected@4
    }
    // the invite the user followed
    invite@8: ?UserInvite.id
    laws value {
        unapproved_followed_an_invite@1 {
            forbid status == UnapprovedLocked && invite is absent
        }
        credential_ids_distinct@2 {
            assert all c in authentication.credentials : (count d in authentication.credentials where d.id == c.id) == 1
        }
    }
    laws instance {
        not_unapproved_again@3 on update {
            forbid before.status != UnapprovedLocked && after.status == UnapprovedLocked
        }
        fixed_after_creation@4 on update {
            immutable (invite)
        }
        rejected_from_unapproved@8 on update {
            forbid after.status == Rejected && before.status != UnapprovedLocked
        }
        rejected_is_final@9 on update {
            forbid before.status == Rejected
        }
        never_deleted@10 on delete {
            forbid true
        }
    }
    laws entity {
        user_name@5 where name is present && status != Rejected {
            unique (name)
        }
        user_email@6 where email is present && status != Rejected {
            unique (email)
        }
        credential_ids_unique@7 [scan = true] {
            forbid any x in authentication.credentials : any b in User where b.id != id : any y in b.authentication.credentials : x.id == y.id
        }
    }
}
