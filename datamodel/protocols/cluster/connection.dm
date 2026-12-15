import "wire"

type NodeHello {
    software_version@1: string
    cluster_protocol_version@2: u32
}

type NodeWelcome {
    cluster_protocol_version@1: u32
    api@2: wire.ApiEndpoint
    opening@3: wire.WriteStreamOpening
}

type StoreReset {
    repo@1: string
    requested_at@2: i64
    /// The latest committed reset version for this repository. Requests in
    /// one block share a timestamp and can advance the version more than once.
    version@3: u32
}

type NetworkProgress {
    persisted_seq@1: u64
    applied_seq@2: u64
    reconciliation_error@3: ?string
}

protocol Cluster@2 {
    /// The node is the client. After Welcome, writes and reverse queries
    /// advance independently. Resets replaces the outstanding set. Eviction
    /// ends the node session.
    operation Connect@10 {
        messages {
            Hello@1: NodeHello
            Welcome@2: NodeWelcome
            Resets@3: []StoreReset
            Evicted@4: Empty
            Closed@5: Empty
            Refused@6: Failure
        }

        transitions {
            start on client.Hello -> Opening
            Opening on server.Welcome -> Connected
            Opening on server.Refused -> end
            Connected on server.Resets -> Connected
            Connected on server.Evicted -> end
            Connected on server.Closed -> end
        }

        laws access {
            member@1 {
                prose "The author is a member node. An evicted node is told that it is evicted."
            }
        }
    }

    /// Follow the node projection from its distributor. Snapshot sets the
    /// snapshot flag. Each Update clears it.
    /// After Stop, accept updates already in flight until Stopped.
    /// A Stop crossing Stopped has no further effect.
    operation FollowProjection@11 {
        messages {
            Request@1: Empty
            Snapshot@2: wire.ProjectionFrame
            Update@3: wire.ProjectionFrame
            Stopped@4: Empty
            Refused@5: Failure
            Stop@6: Empty
        }

        transitions {
            start on client.Request -> Opening
            Opening on server.Snapshot -> Following
            Opening on server.Refused -> end
            Following on server.Update -> Following
            Following on client.Stop -> Stopping
            Following on server.Stopped -> end
            Stopping on server.Update -> Stopping
            Stopping on server.Stopped -> end
        }

        laws access {
            member@1 {
                prose "The author is a member node."
            }
        }
    }

    /// Report reconciliation progress to the primary.
    operation NetworkStatus@13 {
        messages {
            Request@1: NetworkProgress
            Result@2: Empty
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            member@1 {
                prose "The author is a member node."
            }
        }
    }

    /// The primary requests logs from this node.
    operation QueryLogs@14 {
        messages {
            Request@1: LogQuery
            Result@2: LogResults
            Refused@3: Failure
        }

        transitions {
            start on server.Request -> Processing
            Processing on client.Result -> end
            Processing on client.Refused -> end
        }
    }

    /// The primary requests workload or node metrics from this node.
    operation QueryMetrics@15 {
        messages {
            Request@1: MetricsQuery
            Result@2: MetricResults
            Refused@3: Failure
        }

        transitions {
            start on server.Request -> Processing
            Processing on client.Result -> end
            Processing on client.Refused -> end
        }
    }

    /// The primary requests the preparation output from this node.
    operation PrepareOutput@16 {
        messages {
            Request@1: DeploymentVersion
            Chunk@2: bytes
            Finished@3: Empty
            Failed@4: Failure
        }

        transitions {
            start on server.Request -> Streaming
            Streaming on client.Chunk -> Streaming
            Streaming on client.Finished -> end
            Streaming on client.Failed -> end
        }
    }
}
