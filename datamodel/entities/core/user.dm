/// An invite or recovery sets credentials before the user awaits approval.
/// Only Active users can sign in, use sessions or manage their account.
/// UnapprovedLocked and RecoveringLocked users have no access until a cluster
/// admin approves them. Recovery preserves grants and ends existing sessions.
/// Every user has a UserProfile keyed by the same ID. Rejecting a user
/// releases the profile's name and email. Both records remain in history.
/// See docs/engineering/auth.md.
/// A passkey of the user is a UserKey record. This record holds the
/// WebAuthn user handle, which every passkey of the user is registered under.
type User@R9 {
    id@1: u64 [key]
    web_authn_id@3: bytes [redact]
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
    }
    laws instance {
        not_unapproved_again@3 on update {
            forbid before.status != UnapprovedLocked && after.status == UnapprovedLocked
        }
        fixed_after_creation@4 on update {
            immutable (invite, web_authn_id)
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
    laws access {
        view@2 {
            prose "A User views itself. Viewing another User requires user.view. Viewing another User that is not Active requires a cluster admin as well. Only the owner in person and cluster administrators in person see the WebAuthn handle in the viewer. A validated recovery link separately grants access to the target User, including the handle."
        }
    }
}
