import "wire"

/// Return the scoped receipt only after commit.
/// Cross-space moves are single writes authored by a cluster admin.
/// The client previews locally. State a clone with ID zero, exact updates
/// of all referring deployments, ingress certificate pins and policies,
/// then delete the source.
/// Use the clone's ProposedWrite placeholder. Pins must be current
/// and become version 1.
/// A deployment move may start with updates or deletes of grants and
/// grant templates naming the source. No such reference may remain.
protocol Client@1 {
    /// Endorse a new permanent key with an existing credential of its owner.
    operation RegisterUserKey@63 {
        messages {
            Request@1: ProposedWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }
    }

    /// Revoke one permanent key of the caller. Keep a usable login method.
    /// In both modes a live permanent key of the owner signs and another
    /// permanent key must remain. Both native keys and passkeys qualify.
    operation RevokeUserKey@62 {
        messages {
            Request@1: ProposedWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }
    }

    /// Revoke one temporary signing key of the authenticated user.
    operation RevokeUserSigningKey@61 {
        messages {
            Request@1: ProposedWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }
    }

    /// Authorise one temporary public key using an existing permanent credential.
    operation EnableWrites@60 {
        messages {
            Request@1: ProposedWrite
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
    /// A user may rename their own account with a complete User update.
    /// A Node update states reported.key_material and principal_id as the
    /// state holds them. The leader sets principal_id in the stored mutation
    /// where the write makes the node a member or evicts it.
    /// In both modes the author's permanent UserKey must sign the
    /// entire write if it creates a service account, changes a grant or
    /// grant template, changes the public origin, or accepts a worker's enrolment (EnrollmentRequested
    /// to MemberActive).
    /// An Ingress targets existing deployments. Its edit writes no
    /// deployment version and requires no replacement instance.
    operation EntityWrites@28 {
        messages {
            Request@1: ProposedWrite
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
    /// In both modes a move that changes a grant or grant template
    /// requires the author's permanent UserKey to sign the entire write.
    operation DeploymentMove@50 {
        messages {
            Request@1: ProposedWrite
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
            Request@1: ProposedWrite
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
            Request@1: ProposedWrite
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
    /// deployments and ingress certificates. The client encrypts the value
    /// to the key of the scope of the secret: its space, or the leader
    /// scope for a secret of the cluster. Sign the placement and encrypted
    /// parts as specified by CustodialWriteParts.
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
            Request@1: ProposedWrite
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

    /// Reserve the next custodial key epoch of one scope: a space, ingress
    /// or the leader scope. Existing ciphertext retains its original key.
    /// The receipt confirms reservation. The custodians establish the key
    /// of a space or of ingress through AcquireCustody. The leader
    /// establishes the key of the leader scope alone.
    operation RotateCustodialKeys@76 {
        messages {
            Request@1: ProposedWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            rotate@1 {
                prose "The author holds custody.rotate for the target space or, for the ingress scope and the leader scope, across the cluster. The ordinary author proof covers exactly one CustodialKey create with zero ID, the same scope as the latest established key, the next epoch and Pending state. A pending epoch precludes another reservation."
            }
        }
    }

    /// Reserve the next version of the guard key. Existing values keep the
    /// version that sealed them. The receipt confirms the reservation. The
    /// leader establishes the version through EstablishGuardKey.
    operation RotateGuardKey@81 {
        messages {
            Request@1: ProposedWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            rotate@1 {
                prose "The author holds custody.rotate across the cluster. The ordinary author proof covers exactly one GuardKey create with zero ID, the version after the highest one and no commitment. A pending version precludes another reservation."
            }
        }
    }

    /// The authorized client opens the pinned source and supplies fresh
    /// encrypted parts for the destination. Omit sealed in the clone.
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

    /// Revoke an invitation or recovery link. Include both partitions.
    operation RevokeLink@71 {
        messages {
            Request@1: ProposedWrite
            Written@2: wire.BlockFrame
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            revoke@1 {
                prose "Submit one complete update at the next version of UserInvite, UserRecovery, NodeInvite or AgentSessionInvite. Change only status from Active to Revoked. Apply the entity's revocation permissions."
            }
        }
    }

    /// Approve a user with grants or reject the pending account.
    /// The approver signs the decision and all grant creates together.
    /// In both modes activation after invitation or recovery requires
    /// the approver's permanent UserKey. Rejection uses a UserSigningKey.
    /// Both bind the pending user's unrevoked credentials by admission digest.
    /// Submit the complete User and change only its status.
    operation UserApproval@57 {
        messages {
            Request@1: ProposedWrite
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
