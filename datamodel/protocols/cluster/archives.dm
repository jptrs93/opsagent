import "entities/reported"

type ChunkInventory {
    from_day@1: u32
    to_day@2: u32
    logs@3: ?[]reported.LogChunk
    deployment_metrics@4: ?[]reported.DeploymentMetricsChunk
    node_metrics@5: ?[]reported.NodeMetricsChunk
}

type SyncCounts {
    created@1: u32
    released@2: u32
    conflicts@3: u32
}

type ChunkRef {
    kind@1: enum Kind { Log@1 | DeploymentMetrics@2 | NodeMetrics@3 }
    id@2: u64
}

type WorkRequest {
    limit@1: u32
    exclude@2: []ChunkRef
}

type UploadWork {
    uploads@1: []type Upload {
        chunk@1: oneof {
            reported.LogChunk@1
            reported.DeploymentMetricsChunk@2
            reported.NodeMetricsChunk@3
        }
        url@2: string
        headers@3: map<string, string>
    }
    archived@2: u32
}

protocol Cluster@2 {
    /// Reconcile the supplied inventories in the day range. An omitted kind is
    /// unchanged. A present empty list states the node holds none.
    operation ChunksSync@5 {
        messages {
            Request@1: ChunkInventory
            Result@2: SyncCounts
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            member@1 {
                prose "The author is a member node and states its own chunks."
            }
        }
    }

    /// Assign uploads for eligible chunks excluding work already in progress.
    operation ChunksUploadWork@6 {
        messages {
            Request@1: WorkRequest
            Result@2: UploadWork
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            member@1 {
                prose "The author is a member node and asks for its own chunks."
            }
        }
    }

    /// Record completed uploads and return the number archived.
    operation ChunksUploaded@7 {
        messages {
            Request@1: []ChunkRef
            Result@2: u32
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            member@1 {
                prose "The author is a member node and states its own chunks."
            }
        }
    }
}
