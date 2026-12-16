/// One completed upload, registered by the primary after durable storage.
/// The storage key is fresh within the tenant even for identical bytes.
/// Only the primary changes these records. Local file presence is per machine.
type AssetContent@R36 {
    id@1: u64 [key]
    storage_key@2: NonEmptyString [redact]
    sha256@3: [32]u8
    size_bytes@4: u64
    /// A confirmed bucket copy. The pinned settings locate the copy and
    /// give the local retention policy. Local presence is a machine fact.
    archive@5: ?type AssetArchive {
        settings_version@1: PositiveU32
    } [redact]
    /// Only Unclaimed -> Attached is implemented. Deleting is reserved.
    state@6: oneof {
        type Unclaimed {
            /// A binding, not a live reference. Session expiry or removal can
            /// leave an unclaimed upload behind.
            session_kind@1: enum UploadSessionKind { User@1 | Agent@2 | Instance@3 }
            session_id@2: u64
            /// Unix milliseconds, the earlier of session expiry and 24 hours
            /// after registration. Expiry prevents attachment and retains bytes.
            expires_at@3: i64
        }@1
        type Attached {
        }@2
        type Deleting {
        }@3
    }
    laws instance {
        fixed_content@1 on update {
            immutable (storage_key, sha256, size_bytes)
        }
        lifecycle@2 {
            prose "Only the uploading session can claim content before expiry, once, with permission to write the destination asset. Its first attachment and the asset write commit in one block. Deletion requires expiry of an unclaimed upload or pruning of the last referring asset version. A deleting key cannot be reused."
        }
    }
    laws entity {
        distinct_objects@3 {
            unique (storage_key)
        }
    }
}
