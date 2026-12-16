import "entities/core"

type UserLink {
    token@1: string
}

type LinkDetails {
    user_name@1: ?string
}

/// A credential choice must satisfy the cluster sign-in policy.
type NewCredentials {
    password@1: ?string
    register_passkey@2: bool
}

type InviteAcceptance {
    link@1: UserLink
    name@2: string
    credentials@3: NewCredentials
}

type RecoveryRedemption {
    link@1: UserLink
    credentials@2: NewCredentials
}

type Invitation {
    label@1: ?core.Label
    max_uses@2: u32
    expires_in_days@3: ?u32
    grants@4: []oneof { core.AuthzRules@1 | core.AuthzGrant.AuthzTemplateGrant@2 }
}

type CreatedLink {
    token@1: string
    id@2: u64
    expires_at@3: i64
}

type RedemptionContext {
    tenant@1: [32]u8
    issuer_key@2: [32]u8
    issued_at@3: i64
    relying_party_id@4: string
    recovery@5: ?type RecoveryPlan {
        record@1: core.UserRecovery
        user_version@2: u32
        invite@3: ?u64
        credentials@4: []core.UserKey
    }
}

protocol Client@1 {
    /// Check the signed key create and return only public inputs for redemption.
    operation CheckSignedLink@65 {
        messages {
            Request@1: AuthoredWrite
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
            Request@1: AuthoredWrite
            Result@2: u64
            Refused@3: Failure
        }
        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    /// Submit a UserInviteKey, UserRecoveryKey or NodeInviteKey in the
    /// issuer's signed EntityWrites create with ID zero. Return
    /// its committed ID, reusing the same record for the same copy. This
    /// neither consumes a use nor changes credentials.
    operation RegisterLinkKey@68 {
        messages {
            Request@1: AuthoredWrite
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
            Request@1: AuthoredWrite
            Result@2: u64
            Refused@3: Failure
        }
        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }


    /// Return public details of a live invite or recovery link.
    operation LinkInfo@19 {
        messages {
            Request@1: UserLink
            Result@2: LinkDetails
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            link@1 {
                prose "The author is a user invite that is not revoked, expired or used up, or a user recovery that is not revoked, redeemed or expired."
            }
        }
    }

    /// Consume one invite use with user creation. If a passkey is requested,
    /// require its proof before acceptance. Return the locked user ID. Approval
    /// and sign-in are separate operations.
    operation AcceptInvite@20 {
        messages {
            Begin@1: InviteAcceptance
            Challenge@2: RegistrationOptions
            Proof@3: PasskeyRegistration
            PendingApproval@4: u64
            Refused@5: Failure
        }

        transitions {
            start on client.Begin -> Checking
            Checking on server.Challenge -> Registering
            Checking on server.PendingApproval -> end
            Checking on server.Refused -> end
            Registering on client.Proof -> Verifying
            Verifying on server.PendingApproval -> end
            Verifying on server.Refused -> end
        }

        laws access {
            link@1 {
                prose "The author is a user invite."
            }
        }
    }

    /// Consume the recovery link, replace credentials and revoke existing
    /// sessions. If a passkey is requested, require its proof before
    /// acceptance. Return the locked user ID. Approval and sign-in are separate
    /// operations.
    operation RedeemRecovery@21 {
        messages {
            Begin@1: RecoveryRedemption
            Challenge@2: RegistrationOptions
            Proof@3: PasskeyRegistration
            PendingApproval@4: u64
            Refused@5: Failure
        }

        transitions {
            start on client.Begin -> Checking
            Checking on server.Challenge -> Registering
            Checking on server.PendingApproval -> end
            Checking on server.Refused -> end
            Registering on client.Proof -> Verifying
            Verifying on server.PendingApproval -> end
            Verifying on server.Refused -> end
        }

        laws access {
            link@1 {
                prose "The author is a user recovery that is not revoked, redeemed or expired. Its user is an approved user."
            }
        }
    }

    /// The proposed grants take effect only through approval.
    operation CreateInvite@22 {
        messages {
            Request@1: Invitation
            Result@2: CreatedLink
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            cluster_admin@1 {
                prose "The author is a cluster admin."
            }
        }
    }

    /// Create a recovery link for the requested user ID.
    operation CreateRecovery@23 {
        messages {
            Request@1: u64
            Result@2: CreatedLink
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            cluster_admin@1 {
                prose "The author is a cluster admin."
            }
        }
    }
}
