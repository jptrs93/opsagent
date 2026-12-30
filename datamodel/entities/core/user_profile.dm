/// A user's name and email have their own version, independent of account
/// status and credentials. A rejected user's profile remains readable under
/// the same access rules as the account.
type UserProfile@R66 {
    user_id@1: User.id [key]
    name@2: ?NonEmptyString [redact]
    email@4: ?NonEmptyString [redact]
    laws instance {
        fixed_after_creation@1 on update {
            immutable (email)
        }
        never_deleted@2 on delete {
            forbid true
        }
    }
    laws global {
        paired@3 {
            prose "Create exactly one UserProfile immediately after its User in the same write, using the assigned user ID. Both records start at version 1 and then advance independently."
        }
        user_name@4 {
            prose "A name, when present, is unique among profiles of users whose status is not Rejected."
        }
        user_email@5 {
            prose "An email, when present, is unique among profiles of users whose status is not Rejected."
        }
    }
    laws access {
        rename@1 on update {
            prose "Only an active user acting in person may update their own UserProfile through EntityWrites. A rename changes only the name and supplies a nonempty, trimmed name."
        }
        view@2 {
            prose "A viewer receives a UserProfile exactly when it may view the corresponding User."
        }
    }
}
