import "control"

/// Absent before the first commit.
type CommittedHead {
    seq@1: ?u64
}

type Credential {
    secret@1: bytes
}

type SessionInfo {
    kind@1: enum SessionKind { User@1 | Agent@2 | Instance@3 | ClusterInstance@4 }
    session_id@2: u64
    expires_at@3: i64
    /// User for User and Agent sessions, space account for Instance and cluster account for ClusterInstance.
    principal_id@4: u64
    /// Use the cluster ID and the observed block for session releases.
    /// Advance the observation as newer blocks arrive.
    cluster@5: [32]u8
    write_trust@6: control.VerificationPolicy.WriteTrust
    observed_block@7: u64
}

/// Omit series to follow every commit.
type Follow {
    series@1: ?u32
}

protocol Client@1 {
    /// Read the current committed sequence.
    operation Head@1 {
        messages {
            Request@1: Empty
            Result@2: CommittedHead
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    /// Bind an existing session to an unauthenticated connection. Refuse a
    /// second sign-in while any operation that binds a session is pending,
    /// including root administrator creation and recovery.
    operation ResumeSession@2 {
        messages {
            Request@1: Credential
            Authenticated@2: SessionInfo
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Authenticated -> end
            Processing on server.Refused -> end
        }
    }

    /// Clear the binding and subscription. The session remains valid for
    /// resumption on another connection.
    operation Logout@3 {
        messages {
            Request@1: Empty
            LoggedOut@2: Empty
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.LoggedOut -> end
            Processing on server.Refused -> end
        }
    }

    /// Refuse if Subscribe or SubscribeState is opening, following or stopping
    /// on this connection. Leave that exchange running. On success send the head
    /// first, then matching sequences strictly above it in commit order.
    /// After Stop, accept commits already in flight until Stopped. Logout
    /// also ends the stream. A Stop crossing Stopped has no further effect.
    operation Subscribe@4 {
        messages {
            Request@1: Follow
            Subscribed@2: CommittedHead
            Committed@3: u64
            Stop@4: Empty
            Stopped@5: Empty
            Refused@6: Failure
        }

        transitions {
            start on client.Request -> Opening
            Opening on server.Subscribed -> Following
            Opening on server.Refused -> end
            Following on server.Committed -> Following
            Following on client.Stop -> Stopping
            Following on server.Stopped -> end
            Stopping on server.Committed -> Stopping
            Stopping on server.Stopped -> end
        }
    }
}
