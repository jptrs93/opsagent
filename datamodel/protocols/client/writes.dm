import "wire"

/// Return the scoped receipt only after commit.
/// Cross-space moves are single writes authored by a cluster admin.
/// The client previews locally. State a clone with ID zero, exact updates
/// of all referring deployments and policies, then delete the source.
/// Refer to the clone by 2^52 + its zero-based mutation position. Pins
/// must be current and become version 1. The engine assigns the real ID.
/// A deployment move may start with updates or deletes of grants and
/// grant templates naming the source. No such reference may remain.
protocol Client@1 {
    /// Create, update or delete eligible entities in one write.
    operation EntityWrites@30 {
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
            mutations@2 {
                prose "Each mutation passes the access laws of its root."
            }
        }
    }

    /// Move a deployment and update its references.
    operation DeploymentMove@55 {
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
    operation PlainValueMove@56 {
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
    operation AssetMove@57 {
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

    /// Seal a new secret value and optionally update pinned deployments.
    operation SecretValue@58 {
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
            mutations@2 {
                prose "The secret and each deployment updated with it pass the access laws of their roots."
            }
        }
    }

    /// Change a secret’s key or directory while retaining its value.
    operation SecretPlacement@59 {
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
            mutations@2 {
                prose "Each secret passes what the access laws of Secret require for updating."
            }
        }
    }

    /// Omit value and sealed. The primary reseals for the clone ID.
    operation SecretMove@60 {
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
                prose "The author is a cluster admin. A system secret does not move, and no secret becomes one."
            }
        }
    }

    /// Update viewer-visible fields while preserving hidden state.
    operation ViewedUpdates@61 {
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
            mutations@2 {
                prose "Each update passes what the access laws of its root require for it: the revocation of a link or of a session, the decision on an agent session, or the rename of the author's own user."
            }
        }
    }

    /// Approve a user with grants or reject the pending account.
    operation UserApproval@62 {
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
