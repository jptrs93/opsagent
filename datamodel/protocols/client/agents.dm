import "entities/reported"
import "entities/core"

type AgentAccessRequest {
    link@1: string
    /// The agent generates and retains the private key before requesting access.
    /// A primary that is trusted does not record the key: the request is
    /// approved by a plain update and collected without activation.
    signing_key@2: ?[32]u8
}

type AgentCollection {
    pickup_secret@1: bytes
    /// Omit on the first poll. After approval, sign the returned key's
    /// activation under the requested key and repeat with this proof.
    activation@2: ?AuthoredWrite
}

type AgentRequest {
    pickup_secret@1: bytes
    approval_code@2: string
    status@3: reported.AgentSession.AgentSessionStatus
    expires_at@4: i64
}

type AgentCredential {
    session_id@1: u64
    credential@2: Credential
    expires_at@3: i64
}

type AgentPickup {
    status@1: reported.AgentSession.AgentSessionStatus
    issued@2: ?AgentCredential
    pending_key@3: ?core.AgentSigningKey
    issued_at@4: i64
}

protocol Client@1 {
    /// Consume an agent invite and start a pending request.
    operation RequestAgentSession@24 {
        messages {
            Request@1: AgentAccessRequest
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
    operation CollectAgentSession@25 {
        messages {
            Request@1: AgentCollection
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
    operation CreateAgentSession@26 {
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
    operation RevokeAgentSession@27 {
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
