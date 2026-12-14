import "wire"

/// Assigned IDs in mutation order.
type NodeReceipt {
    entity_ids@1: []u64
}

protocol Cluster@2 {
    /// Submit one ordered batch of instance status versions.
    operation InstanceStatuses@12 {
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
    }

    /// Record a failed issuance attempt from the primary node.
    operation AcmeAttemptFailure@17 {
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
    }

    /// Report the node’s part of an issuance attempt.
    operation AcmeAttemptReport@18 {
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
    }

    /// Submit an issued certificate and complete the issuance attempt.
    operation AcmeAttemptCertificate@19 {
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
    }

    /// Update the node’s self-reported configuration.
    operation NodeReport@20 {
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
    }

    /// Record a version of the node’s reconciliation status.
    operation NodeStatus@21 {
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
    }

    /// Create a service-account session for an instance on this node.
    operation InstanceSession@22 {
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
    }
}
