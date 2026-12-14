import "entities/core"

type RepositoryCredential {
    token@1: string
    changed_at@2: i64
}

type SecretValue {
    reference@1: core.SecretRef
    value@2: bytes
}

type PlainValue {
    reference@1: core.PlainValueRef
    value@2: string
}

type RuntimeInputRefs {
    secrets@1: []core.SecretRef
    plain_values@2: []core.PlainValueRef
}

type RuntimeInputValues {
    secrets@1: []SecretValue
    plain_values@2: []PlainValue
}

type IssuedTls {
    certificate_pem@1: bytes
    key_pem@2: bytes
    ca_pem@3: bytes
    issued_at@4: i64
    not_after@5: i64
}

type RenewedCertificate {
    certificate_pem@1: bytes
    ca_pem@2: bytes
    not_after@3: i64
}

protocol Cluster@2 {
    reserve @4
    /// Only an entitled node can obtain the repository credential. Absent if
    /// none is configured.
    operation GithubCredentials@1 {
        messages {
            Request@1: Empty
            Result@2: ?RepositoryCredential
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    /// Deliver the version the node is entitled to read.
    operation Asset@2 {
        messages {
            Request@1: core.AssetRef
            Ready@2: TransferTicket
            Finished@3: Empty
            Failed@4: Failure
        }

        transitions {
            start on client.Request -> Opening
            Opening on server.Ready -> Streaming
            Opening on server.Failed -> end
            Streaming on server.Finished -> end
            Streaming on server.Failed -> end
        }
    }

    /// Resolve the batch at one committed head. Refuse the entire batch
    /// if any requested version is outside the node's current inputs.
    operation RuntimeInputs@3 {
        messages {
            Request@1: RuntimeInputRefs
            Result@2: RuntimeInputValues
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    /// Return issued material for a deployment served by the node.
    operation IssuedTls@5 {
        messages {
            Request@1: DeploymentVersion
            Result@2: IssuedTls
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    /// Renew for the authenticated secondary's own key. Apply the same
    /// membership and issuance rules as Client.EnrollmentStatus.
    operation RenewCertificate@6 {
        messages {
            Request@1: Empty
            Result@2: RenewedCertificate
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }
}
