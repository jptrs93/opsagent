import "entities/reported"
import "entities/core"
import "wire"

type AgentAccessIntent {
    invite@1: core.AgentSessionInvite.id
    /// The agent generates and retains this private key before requesting access.
    signing_key@2: [32]u8
    author_time@3: i64
    nonce@4: [8]u8
    key_id@5: core.AgentSessionInviteKey.id
}

type AgentAccessRequest {
    intent@1: AgentAccessIntent
    /// Ed25519 over "OpenDeploy/agent-request/v1", cluster ID and canonical intent.
    signature@2: [64]u8
}

type AgentCollection {
    pickup_secret@1: bytes
    /// Omit on the first poll. After approval, propose activation of
    /// the returned key. Sign with that key in either trust mode.
    activation@2: ?ProposedWrite
}

type AgentRequest {
    pickup_secret@1: bytes
    approval_code@2: string
    status@3: reported.AgentSession.AgentSessionStatus
    expires_at@4: i64
    /// Store privately on receipt. Invalid until collection succeeds.
    credential@5: Credential
}

/// Approved with pending_key asks the agent to propose activation.
/// Active confirms that the credential returned at request time is usable.
type AgentPickup {
    status@1: reported.AgentSession.AgentSessionStatus
    pending_key@3: ?core.AgentSigningKey
    issued_at@4: i64
    cluster@7: [32]u8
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
                prose "Verify the registered copy key belongs to this invitation and signed the intent. Enforce the request window and nonce. The request is for the user of the invite."
            }
        }
    }

    /// Present the pickup secret. Propose the key activation alone.
    /// The leader activates the session in the following write.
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
                prose "The author is the requester of the agent session. Reading the outcome requires that the session is not yet active, that a pending request has not expired, and that an approval is less than 15 minutes old. Activation requires, as well, the session to be Approved and its user to be Active."
            }
        }
    }

    /// Close a read session using the authenticated connection in either
    /// trust mode. Supply a nonce. A write proof is optional.
    operation RevokeAgentSession@27 {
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
            owner@1 {
                prose "The owner may reject a Pending request or revoke an Approved or Active session. An agent may revoke its own Active session. Submit exactly one complete AgentSession update at the next version and change only status."
            }
        }
    }

    /// Approve the requested key. The leader records the read session approval separately.
    operation ApproveAgentKey@69 {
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

    /// Revoke one agent signing key independently of the read session.
    operation RevokeAgentSigningKey@70 {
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
}
