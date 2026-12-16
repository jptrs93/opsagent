/// An invite or recovery sets credentials before the user awaits approval.
/// Only Active users can sign in, use sessions or manage their account.
/// UnapprovedLocked and RecoveringLocked users have no access until a cluster
/// admin approves them. Recovery preserves grants and ends existing sessions.
/// A rejected user releases its name and email. No user is deleted.
/// See docs/engineering/auth.md.
/// Authenticated writes use separate UserKey records. Pending keys have no
/// authority until approval binds the exact live set. Legacy accounts
/// continue to use the credentials on this record for login.
type User@R9 {
    id@1: u64 [key]
    name@2: ?NonEmptyString [redact]
    authentication@3: type UserAuthentication@C22 {
        web_authn_id@1: bytes
        credentials@2: []type WebAuthnCredential@C23 {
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
    } [redact]
    email@4: ?NonEmptyString [redact]
    password_hash@5: ?NonEmptyString [redact]
    status@6: enum UserStatus {
        Active@1
        UnapprovedLocked@2
        RecoveringLocked@3
        Rejected@4
    }
    /// the invite the user followed
    invite@7: ?UserInvite.id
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
        rejected_from_unapproved@5 on update {
            forbid after.status == Rejected && before.status != UnapprovedLocked
        }
        rejected_is_final@6 on update {
            forbid before.status == Rejected
        }
        never_deleted@7 on delete {
            forbid true
        }
    }
    laws entity {
        user_name@8 where name is present && status != Rejected {
            unique (name)
        }
        user_email@9 where email is present && status != Rejected {
            unique (email)
        }
        credential_ids_unique@10 [scan = true] {
            forbid any x in authentication.credentials : any b in User where b.id != id : any y in b.authentication.credentials : x.id == y.id
        }
    }
    laws access {
        rename@1 on update {
            prose "Only the user (themselves and not their agent) renames a User, and not while the user is Rejected. Every other change of a User is made by the UserApproval operation or an account operation, which state their own access."
        }
        view@2 {
            prose "A User views itself. Viewing another User requires user.view. Viewing another User that is not Active requires a cluster admin as well."
        }
    }
}
