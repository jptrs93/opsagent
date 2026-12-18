import "wire"

/// Return the scoped receipt only after commit.
/// Cross-space moves are single writes authored by a cluster admin.
/// The client previews locally. State a clone with ID zero, exact updates
/// of all referring deployments, ingress certificate pins and policies,
/// then delete the source.
/// Use the clone's AuthoredWrite placeholder. Pins must be current
/// and become version 1.
/// A deployment move may start with updates or deletes of grants and
/// grant templates naming the source. No such reference may remain.
protocol Client@1 {
    /// Endorse a new permanent key with an existing credential of its owner.
    operation RegisterUserKey@63 {
        messages {
            Request@1: AuthoredWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }
        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }
    }

    /// Revoke one permanent key using a live permanent credential of its owner.
    operation RevokeUserKey@62 {
        messages {
            Request@1: AuthoredWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }
        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }
    }

    /// Sign all live key revocations of one session. Also close the reported bearer.
    operation RevokeSigningSession@61 {
        messages {
            Request@1: AuthoredWrite
            Result@2: Empty
            Refused@3: Failure
        }
        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    /// Authorise one temporary public key using an existing permanent credential.
    operation EnableWrites@60 {
        messages {
            Request@1: AuthoredWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }
        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }
    }

    /// Create, update or delete eligible entities in one write.
    /// Reference only entities live before this write. A pin may use a
    /// version updated here. Neither placeholders nor guessed IDs may
    /// refer to a create in this write.
    /// On a Node update, retain reported.key_material if omitted.
    /// In VerifiedWrites the author's permanent UserKey must sign the
    /// entire write if it creates a service account, changes a grant or
    /// grant template, or accepts a worker's enrolment (EnrollmentRequested
    /// to MemberActive).
    /// An Ingress targets existing deployments. Its edit writes no
    /// deployment version and requires no replacement instance.
    operation EntityWrites@28 {
        messages {
            Request@1: AuthoredWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            mutations@1 {
                prose "Each mutation passes the access laws of its root."
            }
        }
    }

    /// Move a deployment and update its references. Delete or retarget
    /// every Ingress naming the deployment before moving it across spaces.
    /// In VerifiedWrites a move that changes a grant or grant template
    /// requires the author's permanent UserKey to sign the entire write.
    operation DeploymentMove@50 {
        messages {
            Request@1: AuthoredWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            cluster_admin@1 {
                prose "The author is a cluster admin."
            }
        }
    }

    /// Move a plain value and update its references.
    operation PlainValueMove@51 {
        messages {
            Request@1: AuthoredWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            cluster_admin@1 {
                prose "The author is a cluster admin."
            }
        }
    }

    /// Move an asset and update its references.
    operation AssetMove@52 {
        messages {
            Request@1: AuthoredWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            cluster_admin@1 {
                prose "The author is a cluster admin."
            }
        }
    }

    /// Create one secret or update its value and optionally repin
    /// deployments and ingress certificates. For custody, sign the
    /// placement and encrypted parts as specified by CustodialWriteParts.
    /// For primary credentials the leader replaces value with PrimarySealed.
    operation SecretValue@53 {
        messages {
            Request@1: SecretWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            mutations@1 {
                prose "The secret and each Deployment or Ingress updated with it pass the access laws of their roots."
            }
        }
    }

    /// Sign the new placement with value and sealed absent. Copy the
    /// entire seal from the preceding version, even after key rotation.
    operation SecretPlacement@54 {
        messages {
            Request@1: AuthoredWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            mutations@1 {
                prose "Each secret passes what the access laws of Secret require for updating."
            }
        }
    }

    /// The authorized client opens the pinned source and supplies fresh
    /// encrypted parts for the destination. Omit value and sealed in the clone.
    /// Use the custodial digest and seal the wrap against the clone's new ID.
    /// Include each referring Ingress with only its certificate pin
    /// changed to the clone and version 1.
    operation SecretMove@55 {
        messages {
            Request@1: SecretWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            cluster_admin@1 {
                prose "The author is a cluster admin. A system secret does not move, and no secret becomes one. Each certificate pin update also requires ingress management on the target deployment and secret.view in the destination space."
            }
        }
    }

    /// Sign the visible update. Restore omitted credentials, token hashes
    /// and link keys from the preceding version.
    operation ViewedUpdates@56 {
        messages {
            Request@1: AuthoredWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            mutations@1 {
                prose "Each update passes what the access laws of its root require for it: the revocation of a link or of a session, the decision on an agent session, or the rename of the author's own user."
            }
        }
    }

    /// Approve a user with grants or reject the pending account.
    /// The approver signs the decision and all grant creates together.
    /// In VerifiedWrites activation after invitation or recovery requires
    /// the approver's permanent UserKey. Rejection uses a UserSigningKey.
    /// Both bind the pending user's unrevoked credentials by admission digest.
    /// Retain the user's preceding authentication data and password hash.
    operation UserApproval@57 {
        messages {
            Request@1: AuthoredWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            cluster_admin@1 {
                prose "The author is a cluster admin."
            }
        }
    }
}
