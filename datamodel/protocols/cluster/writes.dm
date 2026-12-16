import "wire"

/// Assigned IDs in mutation order.
type NodeReceipt {
    entity_ids@1: []u64
}

type CertificateWrite {
    write@1: AuthoredWrite
    parts@2: CustodialWriteParts
}

protocol Cluster@2 {
    /// Submit one ordered batch of instance status versions.
    /// A create uses the existing instance ID.
    operation InstanceStatuses@10 {
        messages {
            Request@1: AuthoredWrite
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

    /// Record a failed issuance attempt from the primary node.
    operation AcmeAttemptFailure@15 {
        messages {
            Request@1: AuthoredWrite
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
                prose "The author is the node of the primary."
            }
        }
    }

    /// Report the node’s part of an issuance attempt.
    operation AcmeAttemptReport@16 {
        messages {
            Request@1: AuthoredWrite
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
    /// Use the custodial digest for the private key and attempt update.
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
            Request@1: AuthoredWrite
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

    /// Record a version of the node’s reconciliation status.
    /// A create uses the existing node ID.
    operation NodeStatus@19 {
        messages {
            Request@1: AuthoredWrite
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
            Request@1: AuthoredWrite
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
