import "entities/core"

type InputRequest {
    refs@1: RuntimeInputRefs
    /// One independently signed request per secret, in refs order.
    requests@2: []ReleaseRequest
}

type InputRelease {
    context@1: ReleaseContext
    /// A joined recipient already holds the customer key or share. Only
    /// the leader contribution crosses the wire for a local threshold
    /// release. Otherwise an entitled custodian serves the pinned epoch.
    released@2: oneof { LocalInput@1 | ReleasedValue.CustodialRelease@2 }
    certificate_chain@3: ?bytes
}

/// The parts of a value that the receiving node opens with its own key or
/// share. Under TDH2a the leader contributes its side of the same pair.
type LocalInput@C9 {
    parts@1: CustodialWriteParts
    leader@2: ?ReleaseContribution
    source@3: CustodySource
    laws value {
        local_share@1 {
            assert (parts.custody.suite == Tdh2a) == (leader is present)
        }
        same_pair@2 where leader is present {
            assert leader?.role == Leader
            assert source.holder is core.CustodianPair.id
            assert leader?.source == source
        }
    }
}

type InputReleases {
    secrets@1: []InputRelease
    plain_values@2: []PlainValue
}

type SecretValue {
    reference@1: core.SecretRef
    value@2: bytes
    certificate_chain@3: ?bytes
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

protocol Cluster@2 {
    /// Request one exact source credential using the secret release exchange.
    operation SourceCredential@32 {
        messages {
            Request@1: ReleaseRequest
            Result@2: InputRelease
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            authorised_fetch@1 {
                prose "A member node signs a SourceFetch request naming its own serving, standby or draining assignment. The pinned deployment identifies the source. The leader and contributors require current availability to that space and the exact current credential pin for that origin. Refuse anonymous sources, mismatches and unrelated system secrets. The worker uses the credential only for this origin."
            }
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

        laws access {
            pinned@1 {
                prose "The author is a member node. The deployment version of an instance on the node that wants to run pins the asset version."
            }
        }
    }

    /// Resolve the batch at one committed head. Refuse the entire batch
    /// if any requested version is outside the node's current inputs.
    operation RuntimeInputs@3 {
        messages {
            Request@1: InputRequest
            Result@2: InputReleases
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            pinned@1 {
                prose "The author is a member node. Each release request states RuntimeInput. Refuse leader-scope secrets. Each requested version is pinned by the deployment version of an instance on the node that wants to run, or is the exact certificate secret for a hostname the node currently publishes. The current Ingress pins a custom certificate directly. For ACME the issued attempt pins the certificate."
            }
        }
    }
}

protocol Cluster@2 {
    /// The latest epoch of the ingress scope must be established. Return
    /// Unavailable while a custodian is minting it.
    operation IngressKey@25 {
        messages {
            Request@1: Empty
            Result@2: CustodyKeyContext
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            member@1 {
                prose "Only members request the public key of the ingress scope."
            }
        }
    }
}
