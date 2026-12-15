import "entities/core"

type AgentRequest {
    pickup_secret@1: bytes
    approval_code@2: string
    status@3: core.AgentSession.AgentSessionStatus
    expires_at@4: i64
}

type AgentCredential {
    session_id@1: u64
    credential@2: Credential
    expires_at@3: i64
}

type AgentPickup {
    status@1: core.AgentSession.AgentSessionStatus
    issued@2: ?AgentCredential
}

protocol Client@1 {
    /// Consume an agent invite and start a pending request.
    operation RequestAgentSession@26 {
        messages {
            Request@1: string
            Result@2: AgentRequest
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            link@1 {
                prose "The author is an agent session invite. The request is for the user of the invite."
            }
        }
    }

    /// Present the opaque pickup secret returned by RequestAgentSession. Only
    /// the first successful collection may yield its credential.
    operation CollectAgentSession@27 {
        messages {
            Request@1: bytes
            Result@2: AgentPickup
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            pickup@1 {
                prose "The author is the requester of the agent session. Reading the outcome requires that the token is not yet collected, that a pending request has not expired, and that an approval is less than 15 minutes old. Collecting the token requires, as well, the session to be Approved and its user to be Active."
            }
        }
    }

    /// Create an immediately usable delegation for the bound user.
    operation CreateAgentSession@28 {
        messages {
            Request@1: Empty
            Result@2: AgentCredential
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            own_user@1 {
                prose "A user (themselves and not their agent) creates an agent session for themselves alone."
            }
        }
    }

    /// Reject a pending request or revoke an active delegation.
    operation RevokeAgentSession@29 {
        messages {
            Request@1: u64
            Result@2: Empty
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            owner@1 {
                prose "An agent session is revoked by its user (themselves and not their agent), or by the agent session itself."
            }
        }
    }
}
