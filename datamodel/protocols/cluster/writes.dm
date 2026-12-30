import "wire"

/// Assigned IDs in mutation order.
type NodeReceipt {
    entity_ids@1: []u64
}

type CertificateWrite {
    write@1: ProposedWrite
    parts@2: CustodialWriteParts
}

protocol Cluster@2 {
    /// Submit one ordered batch of instance status versions.
    /// A create uses the existing instance ID.
    operation InstanceStatuses@10 {
        messages {
            Request@1: ProposedWrite
            Written@2: NodeReceipt
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            own_instances@1 {
                prose "The author is a member node. Each instance is assigned to the node and is not Pending or Finalized."
            }
        }
    }

    /// Record a failed issuance attempt from the leader.
    operation AcmeAttemptFailure@15 {
        messages {
            Request@1: ProposedWrite
            Written@2: NodeReceipt
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            primary_node@1 {
                prose "The author is the leader principal."
            }
        }
    }

    /// Report the node’s part of an issuance attempt.
    operation AcmeAttemptReport@16 {
        messages {
            Request@1: ProposedWrite
            Written@2: NodeReceipt
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            answering_node@1 {
                prose "The author is a member node among the answering nodes of the attempt. A node other than the initiator adds its own ready report alone, while the challenge is posted."
            }
        }
    }

    /// Submit an issued certificate and complete the issuance attempt.
    /// Sign the secret and attempt update together using the ordinary write proof.
    /// Pin a new secret by mutation 0 at version 1.
    operation AcmeAttemptCertificate@17 {
        messages {
            Request@1: CertificateWrite
            Written@2: NodeReceipt
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            initiator@1 {
                prose "The author is the member node that is the initiator of the attempt."
            }
        }
    }

    /// Update the node’s self-reported configuration.
    operation NodeReport@18 {
        messages {
            Request@1: ProposedWrite
            Written@2: NodeReceipt
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            own_node@1 {
                prose "The author is a member node and writes about itself."
            }
        }
    }

    /// Publish or withdraw the participant's own routes.
    operation PublishConnectivity@30 {
        messages {
            Request@1: ProposedWrite
            Written@2: NodeReceipt
            Refused@3: wire.OperationError
        }
        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }
        laws access {
            own_principal@1 {
                prose "Only the appointed leader, a standby or a distributor may sign one create or update of its own ParticipantConnectivity. An address grants no authority."
            }
        }
    }

    /// Report the material held by a participating principal.
    operation ReportInventory@28 {
        messages {
            Request@1: ProposedWrite
            Written@2: NodeReceipt
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            own_principal@1 {
                prose "The principal signs its own inventory and holds a current leadership, standby or custody role."
            }
        }
    }

    /// Record a version of the node’s reconciliation status.
    /// A create uses the existing node ID.
    operation NodeStatus@19 {
        messages {
            Request@1: ProposedWrite
            Written@2: NodeReceipt
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            own_node@1 {
                prose "The author is a member node and writes about itself."
            }
        }
    }

    /// Create a service-account session for an instance on this node.
    operation InstanceSession@20 {
        messages {
            Request@1: ProposedWrite
            Written@2: NodeReceipt
            Refused@3: wire.OperationError
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Written -> end
            Processing on server.Refused -> end
        }

        laws access {
            own_instance@1 {
                prose "The author is a member node. The instance is assigned to the node and wants to run. The pinned version of its deployment names the service account of the session."
            }
        }
    }
}
