import "wire"

protocol Client@1 {
    reserve @33, @34
    /// Return the complete visible state at one committed head.
    operation StateSnapshot@31 {
        messages {
            Request@1: Empty
            Result@2: wire.ViewerMessage
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            scope@2 {
                prose "Each leaf is shown as the access laws of its root require for viewing. Viewing the counts, the backup status and the size of the log requires cluster.view. The counts are totals of the cluster and are not limited to what the author views. The secrets status is shown to every author."
            }
        }
    }

    /// Expose only the current viewer scope. Sidecars precede the snapshot.
    /// Follow it in order with changes, sidecars or heartbeats. Refuse if
    /// Subscribe or SubscribeState is opening, following or stopping on this
    /// connection. Leave that exchange running.
    /// After Stop, accept updates already in flight until Stopped.
    /// A Stop crossing Stopped has no further effect.
    operation SubscribeState@32 {
        messages {
            Request@1: Empty
            Sidecars@2: wire.ViewerMessage
            Snapshot@3: wire.BlockFrame
            Update@4: wire.ViewerMessage
            Stopped@5: Empty
            Refused@6: Failure
            Stop@7: Empty
        }

        transitions {
            start on client.Request -> Opening
            Opening on server.Sidecars -> Opening
            Opening on server.Snapshot -> Following
            Opening on server.Refused -> end
            Following on server.Update -> Following
            Following on client.Stop -> Stopping
            Following on server.Stopped -> end
            Stopping on server.Update -> Stopping
            Stopping on server.Stopped -> end
        }

        laws access {
            scope@2 {
                prose "Each leaf is shown as the access laws of its root require for viewing, as the grants of the author stand at each block. Viewing the counts, the backup status and the size of the log requires cluster.view. The counts are totals of the cluster and are not limited to what the author views. The secrets status is shown to every author."
            }
        }
    }
}
