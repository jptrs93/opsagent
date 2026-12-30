import "entities/core"

type LinkDetails {
    user_name@1: ?string
}

type Invitation {
    label@1: ?core.Label
    max_uses@2: u32
    expires_in_days@3: ?u32
    grants@4: []core.SuggestedGrant
}

type CreatedLink {
    token@1: string
    id@2: u64
    expires_at@3: i64
}

type RedemptionContext {
    tenant@1: [32]u8
    copy_key@2: oneof {
        core.UserInviteKey@1
        core.UserRecoveryKey@2
        core.NodeInviteKey@3
        core.AgentSessionInviteKey@4
    }
    issued_at@3: i64
    relying_party_id@4: string
    recovery@5: ?type RecoveryPlan {
        record@1: core.UserRecovery
        user_version@2: u32
        user@3: core.User
        credentials@4: []core.UserKey
        /// Current display name for the registration prompt.
        name@5: ?core.NonEmptyString
    }
}

/// The copy key signs the digest of the redemption operation and registered key ID.
/// Possession must be checked before returning the recovery target.
type SignedLinkCheck {
    operation_id@1: u32
    proof@2: [64]u8
    key_id@3: u64
}

protocol Client@1 {
    /// A validated recovery link discloses the target's complete User.
    operation CheckSignedLink@65 {
        messages {
            Request@1: SignedLinkCheck
            Result@2: RedemptionContext
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    /// Submit a signed CreateInvite or CreateRecovery and return its allocated parent ID.
    operation CreateSignedLink@66 {
        messages {
            Request@1: ProposedWrite
            Result@2: u64
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    /// Register a fresh copy of a user, node or agent invitation or recovery.
    /// The issuer signs a normal create with ID zero before sharing the URL.
    /// Return its committed ID. Registration consumes no use.
    operation RegisterLinkKey@68 {
        messages {
            Request@1: ProposedWrite
            Result@2: u64
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    /// Submit AcceptInvite or RedeemRecovery signed by the stored copy key.
    /// Return the locked user ID.
    operation SubmitSignedLink@67 {
        messages {
            Request@1: ProposedWrite
            Result@2: u64
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }
}
