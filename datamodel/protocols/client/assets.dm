import "entities/core"

/// Single-use agreement for an out-of-band transfer. The token is opaque.
type TransferTicket {
    token@1: string
    size_bytes@2: u64
}

type StoredContent {
    sha256@1: [32]u8
    size_bytes@2: u64
    content_id@3: u64
    expires_at@4: i64
}

protocol Client@1 {
    /// Deliver a pinned version in order. Only Finished completes the download.
    operation DownloadAsset@41 {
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
            view@1 {
                prose "Downloading an Asset requires asset.view on it."
            }
        }
    }

    /// Begin declares the exact byte count. Stored acknowledges
    /// committed registration. Claim content_id in a separate asset write
    /// by the same session before expires_at (Unix milliseconds).
    operation UploadAsset@42 {
        messages {
            Begin@1: u64
            Ready@2: TransferTicket
            Stored@3: StoredContent
            Refused@4: Failure
        }

        transitions {
            start on client.Begin -> Opening
            Opening on server.Ready -> Storing
            Opening on server.Refused -> end
            Storing on server.Stored -> end
            Storing on server.Refused -> end
        }

        laws access {
            may_write_assets@1 {
                prose "Uploading content requires asset.write in at least one live space. The leader registers the content under System.RegisterAssetContent. Only the session that prepared the upload can claim it before expiry."
            }
        }
    }
}
