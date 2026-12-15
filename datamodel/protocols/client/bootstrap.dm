import "entities/core"

type RootProof {
    root_key@1: string
}

type RootAdmin {
    user_id@1: u64
    name@2: string
    status@3: core.User.UserStatus
}

type NewAdmin {
    proof@1: RootProof
    name@2: string
    password@3: ?string
}

type AdminRecovery {
    proof@1: RootProof
    user_id@2: u64
    password@3: ?string
}

protocol Client@1 {
    /// List accounts eligible for root recovery.
    operation RootAdmins@17 {
        messages {
            Request@1: RootProof
            Result@2: []RootAdmin
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            root_key@1 {
                prose "The author is a root key that is not revoked."
            }
        }
    }

    /// Create the user and grant and authenticate this connection.
    operation CreateRootAdmin@18 {
        messages {
            Request@1: NewAdmin
            Authenticated@2: SignedIn
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Authenticated -> end
            Processing on server.Refused -> end
        }

        laws access {
            root_key@1 {
                prose "The author is a root key that is not revoked."
            }
        }
    }

    /// Replace credentials, invalidate existing sessions and authenticate this
    /// connection.
    operation RecoverRootAdmin@19 {
        messages {
            Request@1: AdminRecovery
            Authenticated@2: SignedIn
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Authenticated -> end
            Processing on server.Refused -> end
        }

        laws access {
            root_key@1 {
                prose "The author is a root key that is not revoked. The user to recover is an approved user who is a cluster admin."
            }
        }
    }

    /// Return the replacement key only to the authorized caller.
    operation RotateRootKey@20 {
        messages {
            Request@1: Empty
            Result@2: RootProof
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            cluster_admin@1 {
                prose "The author is a cluster admin acting in person. An agent session cannot rotate the root key."
            }
        }
    }
}
