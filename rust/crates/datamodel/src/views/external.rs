// @generated from datamodel by protocol/generate.py. Do not edit.
use super::*;
use crate::{block as b, protocols as p, wire as w};
fn independent<T>(_: &T) -> Result<(), Malformed> {
    Ok(())
}
scalar_view!(b::AuthorKind);
list_view!(Option<f64>);
list_view!(c::Node);
list_view!(p::ChunkRef);
list_view!(p::CustodyAnswer);
list_view!(p::FieldStats);
list_view!(p::Filter);
list_view!(p::LogRecord);
list_view!(p::ProposedMutation);
list_view!(p::ReleaseRequest);
list_view!(p::Sample);
list_view!(p::Series);
list_view!(p::Volume);
list_view!(r::DeploymentMetricsChunk);
list_view!(r::LogChunk);
list_view!(r::NodeMetricsChunk);
pub mod block {
    use super::*;
    union_view!(
        EventHeaderSessionView,
        b::EventHeaderSession,
        (UserSessionId, u64, 1),
        (AgentSessionId, u64, 2),
        (InstanceSessionId, u64, 3),
    );
    record_view!(
        MutationView,
        b::Mutation,
        2,
        independent,
        (header, b::MutationHeader, Field(1), 0),
        (body, b::MutationBody, Field(2), 1),
    );
    record_view!(
        MutationHeaderView,
        b::MutationHeader,
        5,
        independent,
        (entity_type, u32, Field(1), 0),
        (kind, b::MutationKind, Field(2), 1),
        (entity_id, u64, Field(3), 2),
        (version, u32, Field(4), 3),
        (source_id, u64, Field(5), 4),
    );
    record_view!(
        MutationBodyView,
        b::MutationBody,
        1,
        independent,
        (payload, Option<Vec<u8>>, Field(1), 0),
    );
}
pub mod wire {
    use super::*;
    record_view!(
        CheckpointPinView,
        w::CheckpointPin,
        2,
        independent,
        (control_seq, k::EntityVersion, Field(1), 0),
        (digest, [u8; 32], Field(2), 1),
    );
}
pub mod protocols {
    use super::*;
    scalar_view!(b::MutationKind);
    record_view!(
        AgentAccessIntentView,
        p::AgentAccessIntent,
        5,
        independent,
        (invite, u64, Field(1), 0),
        (signing_key, [u8; 32], Field(2), 1),
        (author_time, i64, Field(3), 2),
        (nonce, [u8; 8], Field(4), 3),
        (key_id, u64, Field(5), 4),
    );
    record_view!(
        AgentAccessRequestView,
        p::AgentAccessRequest,
        2,
        independent,
        (intent, p::AgentAccessIntent, Field(1), 0),
        (signature, [u8; 64], Field(2), 1),
    );
    record_view!(
        AgentCollectionView,
        p::AgentCollection,
        2,
        independent,
        (pickup_secret, Vec<u8>, Field(1), 0),
        (activation, Option<p::ProposedWrite>, Field(2), 1),
    );
    record_view!(
        PasskeyAssertionView,
        p::PasskeyAssertion,
        5,
        independent,
        (credential_id, Vec<u8>, Field(1), 0),
        (client_data_json, Vec<u8>, Field(2), 1),
        (authenticator_data, Vec<u8>, Field(3), 2),
        (signature, Vec<u8>, Field(4), 3),
        (user_handle, Option<Vec<u8>>, Field(5), 4),
    );
    record_view!(
        KeyAssertionView,
        p::KeyAssertion,
        3,
        independent,
        (username, String, Field(1), 0),
        (public_key, Vec<u8>, Field(2), 1),
        (signature, Vec<u8>, Field(3), 2),
    );
    record_view!(
        ControlPositionView,
        p::ControlPosition,
        2,
        independent,
        (control_seq, k::EntityVersion, Field(1), 0),
        (control_head, [u8; 32], Field(2), 1),
    );
    record_view!(
        ControlQueryView,
        p::ControlQuery,
        2,
        independent,
        (checkpoint, Option<w::CheckpointPin>, Field(1), 0),
        (after, Option<p::ControlPosition>, Field(2), 1),
    );
    record_view!(
        RootSignerAnswerView,
        p::RootSignerAnswer,
        3,
        independent,
        (signer_id, u32, Field(1), 0),
        (signature, [u8;64], Field(2), 1),
        (checkpoint, Option<w::CheckpointPin>, Field(3), 2),
    );
    record_view!(
        ControlSubmissionView,
        p::ControlSubmission,
        3,
        independent,
        (control_seq, k::EntityVersion, Field(1), 0),
        (write, c::ControlWrite, Field(2), 1),
        (nodes, Vec<c::Node>, Field(3), 2),
    );
    record_view!(
        CustodyRestoreRequestView,
        p::CustodyRestoreRequest,
        6,
        independent,
        (control_head, [u8;32], Field(1), 0),
        (principal_id, u32, Field(2), 1),
        (transfers, Vec<p::CustodyAnswer>, Field(3), 2),
        (nonce, [u8;32], Field(4), 3),
        (signer_id, u32, Field(5), 4),
        (signature, [u8;64], Field(6), 5),
    );
    record_view!(
        RecoveryCopiesRequestView,
        p::RecoveryCopiesRequest,
        4,
        independent,
        (proof, p::RootSignerAnswer, Field(1), 0),
        (recipient, c::WrappingKeyRef, Field(2), 1),
        (keys, Vec<u64>, Field(3), 2),
        (guard_keys, Vec<u64>, Field(4), 3),
    );
    record_view!(
        CustodyAnswerView,
        p::CustodyAnswer,
        2,
        independent,
        (join_id, [u8; 32], Field(1), 0),
        (transfer, p::CustodyTransfer, Field(2), 1),
    );
    record_view!(
        DeletedFilterView,
        p::DeletedFilter,
        3,
        independent,
        (limit, u32, Field(1), 0),
        (space_id, Option<u64>, Field(2), 1),
        (offset, u32, Field(3), 2),
    );
    record_view!(
        VersionQueryView,
        p::VersionQuery,
        2,
        independent,
        (deployment_id, u64, Field(1), 0),
        (selected_branch, Option<String>, Field(2), 1),
    );
    record_view!(
        EnrollmentView,
        p::Enrollment,
        3,
        independent,
        (write, p::ProposedWrite, Field(2), 0),
        (certificate_request, Vec<u8>, Field(3), 1),
        (cluster_protocol_version, u32, Field(4), 2),
    );
    record_view!(
        CertificateRequestView,
        p::CertificateRequest,
        4,
        independent,
        (certificate_request, Vec<u8>, Field(1), 0),
        (cluster_protocol_version, u32, Field(2), 1),
        (software_version, String, Field(3), 2),
        (checkpoint, Option<w::CheckpointPin>, Field(4), 3),
    );
    record_view!(
        SignedLinkCheckView,
        p::SignedLinkCheck,
        3,
        independent,
        (operation_id, u32, Field(1), 0),
        (proof, [u8; 64], Field(2), 1),
        (key_id, u64, Field(3), 2),
    );
    record_view!(
        RunView,
        p::Run,
        2,
        independent,
        (instance_id, u64, Field(1), 0),
        (run, u32, Field(2), 1),
    );
    record_view!(
        WorkloadFilterView,
        p::WorkloadFilter,
        6,
        independent,
        (deployment_id, Option<u64>, Field(1), 0),
        (node_id, Option<u64>, Field(2), 1),
        (version, Option<u32>, Field(3), 2),
        (instance_id, Option<u64>, Field(4), 3),
        (run, Option<u32>, Field(5), 4),
        (component, Option<p::NodeComponent>, Field(6), 5),
    );
    record_view!(
        TimeRangeView,
        p::TimeRange,
        2,
        independent,
        (start, Option<i64>, Field(1), 0),
        (end, Option<i64>, Field(2), 1),
    );
    record_view!(
        LogQueryView,
        p::LogQuery,
        8,
        independent,
        (scope, p::WorkloadFilter, Field(1), 0),
        (time, p::TimeRange, Field(2), 1),
        (filters, Vec<p::Filter>, Field(3), 2),
        (limit, u32, Field(4), 3),
        (histogram_buckets, u32, Field(5), 4),
        (include_raw, bool, Field(6), 5),
        (newest_first, bool, Field(7), 6),
        (accept_compression, Option<p::Compression>, Field(8), 7),
    );
    scalar_view!(p::Compression);
    record_view!(
        CompressedPayloadView,
        p::CompressedPayload,
        3,
        independent,
        (algorithm, p::Compression, Field(1), 0),
        (uncompressed_size, u32, Field(2), 1),
        (data, Vec<u8>, Field(3), 2),
    );
    record_view!(
        LogResultsView,
        p::LogResults,
        5,
        independent,
        (records, Vec<p::LogRecord>, Field(1), 0),
        (stats, p::Stats, Field(2), 1),
        (histogram, Option<p::Histogram>, Field(3), 2),
        (fields, Vec<p::FieldStats>, Field(4), 3),
        (warnings, Vec<String>, Field(5), 4),
    );
    union_view!(
        MetricsQueryScopeView,
        p::MetricsQueryScope,
        (WorkloadFilter, p::WorkloadFilter, 1),
        (Nodes, p::Nodes, 2),
    );
    union_view!(
        MetricsQueryModeView,
        p::MetricsQueryMode,
        (Latest, p::MetricsQueryLatest, 1),
        (Range, p::MetricsQueryRange, 2),
    );
    record_view!(
        MetricsQueryView,
        p::MetricsQuery,
        3,
        independent,
        (scope, p::MetricsQueryScope, Field(1), 0),
        (mode, p::MetricsQueryMode, Field(2), 1),
        (fields, Vec<String>, Field(3), 2),
    );
    record_view!(
        MetricSourceView,
        p::MetricSource,
        2,
        independent,
        (node_id, u64, Field(1), 0),
        (instance, Option<p::MetricSourceInstance>, Field(2), 1),
    );
    union_view!(
        MetricResultsDataView,
        p::MetricResultsData,
        (Latest, p::MetricResultsLatest, 1),
        (Range, p::MetricResultsRange, 2),
    );
    impl MetricResultsDataView<'_> {
        /// The items of every list and map of the value, at every depth.
        pub fn items(&self) -> usize {
            match self {
                Self::Latest(v) => v.items(),
                Self::Range(v) => v.items(),
            }
        }
    }
    record_view!(
        MetricResultsView,
        p::MetricResults,
        2,
        independent,
        (data, p::MetricResultsData, Field(1), 0),
        (warnings, Vec<String>, Field(2), 1),
    );
    scalar_view!(p::NodeComponent);
    record_view!(
        FilterView,
        p::Filter,
        4,
        independent,
        (field, String, Field(1), 0),
        (operator, String, Field(2), 1),
        (values, Vec<String>, Field(3), 2),
        (text, bool, Field(4), 3),
    );
    record_view!(
        LogRecordView,
        p::LogRecord,
        11,
        independent,
        (time, i64, Field(1), 0),
        (level, String, Field(2), 1),
        (message, String, Field(3), 2),
        (fields, BTreeMap<String,String>, Field(4), 3),
        (raw, Option<Vec<u8>>, Field(5), 4),
        (version, u32, Field(6), 5),
        (stream, i32, Field(7), 6),
        (ordinal, u32, Field(8), 7),
        (run, u32, Field(9), 8),
        (node_id, u64, Field(10), 9),
        (seq, u64, Field(11), 10),
    );
    record_view!(
        StatsView,
        p::Stats,
        7,
        independent,
        (start, i64, Field(1), 0),
        (end, i64, Field(2), 1),
        (scanned, u64, Field(3), 2),
        (matched, u64, Field(4), 3),
        (sampled, u64, Field(5), 4),
        (truncated, bool, Field(6), 5),
        (took_ms, u32, Field(7), 6),
    );
    record_view!(
        HistogramView,
        p::Histogram,
        3,
        independent,
        (start, i64, Field(1), 0),
        (bucket_ms, u64, Field(2), 1),
        (counts_by_level, BTreeMap<String,Vec<u64>>, Field(3), 2),
    );
    record_view!(
        FieldStatsView,
        p::FieldStats,
        5,
        independent,
        (name, String, Field(1), 0),
        (coverage, f64, Field(2), 1),
        (distinct, u64, Field(3), 2),
        (top, BTreeMap<String,u64>, Field(4), 3),
        (other, u64, Field(5), 4),
    );
    record_view!(
        NodesView,
        p::Nodes,
        1,
        independent,
        (node_id, Option<u64>, Field(1), 0),
    );
    record_view!(
        MetricsQueryLatestView,
        p::MetricsQueryLatest,
        0,
        independent,
    );
    record_view!(
        MetricsQueryRangeView,
        p::MetricsQueryRange,
        2,
        independent,
        (time, p::TimeRange, Field(1), 0),
        (step_ms, u64, Field(2), 1),
    );
    record_view!(
        MetricSourceInstanceView,
        p::MetricSourceInstance,
        4,
        independent,
        (deployment, p::DeploymentVersion, Field(1), 0),
        (id, u64, Field(2), 1),
        (ordinal, u32, Field(3), 2),
        (run, u32, Field(4), 3),
    );
    record_view!(
        SampleView,
        p::Sample,
        6,
        independent,
        (source, p::MetricSource, Field(1), 0),
        (time, i64, Field(2), 1),
        (terminal, bool, Field(3), 2),
        (counters, BTreeMap<String,i64>, Field(4), 3),
        (gauges, BTreeMap<String,f64>, Field(5), 4),
        (rates_per_second, BTreeMap<String,f64>, Field(6), 5),
    );
    record_view!(
        VolumeView,
        p::Volume,
        6,
        independent,
        (deployment_id, u64, Field(1), 0),
        (node_id, u64, Field(2), 1),
        (time, i64, Field(3), 2),
        (size_bytes, u64, Field(4), 3),
        (inodes, u64, Field(5), 4),
        (walk_ms, u32, Field(6), 5),
    );
    record_view!(
        MetricResultsLatestView,
        p::MetricResultsLatest,
        2,
        independent,
        (samples, Vec<p::Sample>, Field(1), 0),
        (volumes, Vec<p::Volume>, Field(2), 1),
    );
    record_view!(
        SeriesView,
        p::Series,
        4,
        independent,
        (source, p::MetricSource, Field(1), 0),
        (field, String, Field(2), 1),
        (kind, i32, Field(3), 2),
        (values, Vec<Option<f64>>, Field(4), 3),
    );
    record_view!(
        MetricResultsRangeView,
        p::MetricResultsRange,
        6,
        independent,
        (start, i64, Field(1), 0),
        (step_ms, u64, Field(2), 1),
        (buckets, u32, Field(3), 2),
        (series, Vec<p::Series>, Field(4), 3),
        (scanned_rows, u64, Field(5), 4),
        (took_ms, u32, Field(6), 5),
    );
    record_view!(
        CustodyKeyContextView,
        p::CustodyKeyContext,
        3,
        independent,
        (cluster, [u8; 32], Field(1), 0),
        (suite, c::CustodySuite, Field(2), 1),
        (key, c::CustodialKey, Field(3), 2),
    );
    record_view!(
        DataKeyWrapView,
        p::DataKeyWrap,
        6,
        independent,
        (point, [u8;32], Field(1), 0),
        (ciphertext, Vec<u8>, Field(2), 1),
        (challenge, [u8;32], Field(3), 2),
        (response, [u8;32], Field(4), 3),
        (second, Option<[u8;32]>, Field(5), 4),
        (origin, [u8;32], Field(6), 5),
    );
    record_view!(
        CustodialWritePartsView,
        p::CustodialWriteParts,
        3,
        independent,
        (custody, p::CustodyKeyContext, Field(1), 0),
        (encrypted_value, c::NonEmptyBytes, Field(2), 1),
        (wrap, p::DataKeyWrap, Field(3), 2),
    );
    record_view!(
        SecretWriteView,
        p::SecretWrite,
        2,
        independent,
        (write, p::ProposedWrite, Field(1), 0),
        (parts, p::CustodialWriteParts, Field(2), 1),
    );
    record_view!(
        ReleaseContextView,
        p::ReleaseContext,
        9,
        independent,
        (cluster, [u8;32], Field(1), 0),
        (requester, p::Requester, Field(2), 1),
        (requester_id, u64, Field(3), 2),
        (reference, c::SecretRef, Field(4), 3),
        (expires_at, i64, Field(6), 4),
        (observed_block, u64, Field(7), 5),
        (purpose, p::ReleasePurpose, Field(8), 6),
        (control_head, [u8;32], Field(9), 7),
        (instance_id, Option<u64>, Field(10), 8),
    );
    record_view!(
        ReleaseRecipientView,
        p::ReleaseRecipient,
        1,
        independent,
        (public_key, [u8; 32], Field(1), 0),
    );
    record_view!(
        ReleaseRequestView,
        p::ReleaseRequest,
        3,
        independent,
        (context, p::ReleaseContext, Field(1), 0),
        (recipient, p::ReleaseRecipient, Field(2), 1),
        (signature, [u8; 64], Field(3), 2),
    );
    record_view!(
        ReleaseContributionView,
        p::ReleaseContribution,
        8,
        independent,
        (request_hash, [u8;32], Field(1), 0),
        (source, p::CustodySource, Field(2), 1),
        (role, p::ShareRole, Field(3), 2),
        (ephemeral, [u8;32], Field(4), 3),
        (ciphertext, Vec<u8>, Field(5), 4),
        (verification, [u8;32], Field(6), 5),
        (author, u32, Field(7), 6),
        (signature, [u8;64], Field(8), 7),
    );
    record_view!(
        CertificateQueryView,
        p::CertificateQuery,
        2,
        independent,
        (secret, c::SecretRef, Field(1), 0),
        (hostname, String, Field(2), 1),
    );
    record_view!(
        CustodialKeyRequestView,
        p::CustodialKeyRequest,
        1,
        independent,
        (scope, k::CustodyScopeId, Field(1), 0),
    );
    scalar_view!(p::Requester);
    scalar_view!(p::ReleasePurpose);
    scalar_view!(p::ShareRole);
    union_view!(
        SourceCheckSourceView,
        p::SourceCheckSource,
        (Repository, p::Repository, 1),
        (Image, p::Image, 2),
    );
    record_view!(
        SourceCheckView,
        p::SourceCheck,
        3,
        independent,
        (source, p::SourceCheckSource, Field(1), 0),
        (space_id, c::SpaceNumber, Field(2), 1),
        (definition, c::SourceRef, Field(3), 2),
    );
    record_view!(
        RepositoryView,
        p::Repository,
        6,
        independent,
        (url, String, Field(1), 0),
        (branch, Option<String>, Field(2), 1),
        (commit, Option<String>, Field(3), 2),
        (flake_path, Option<String>, Field(4), 3),
        (list_branches, bool, Field(5), 4),
        (list_commits, bool, Field(6), 5),
    );
    record_view!(
        ImageView,
        p::Image,
        2,
        independent,
        (image, String, Field(1), 0),
        (list_tags, bool, Field(2), 1),
    );
    record_view!(
        CredentialView,
        p::Credential,
        1,
        independent,
        (secret, Vec<u8>, Field(1), 0),
    );
    record_view!(
        FollowView,
        p::Follow,
        1,
        independent,
        (series, Option<u32>, Field(1), 0),
    );
    record_view!(
        ChunkInventoryView,
        p::ChunkInventory,
        5,
        independent,
        (from_day, u32, Field(1), 0),
        (to_day, u32, Field(2), 1),
        (logs, Option<Vec<r::LogChunk>>, Field(3), 2),
        (deployment_metrics, Option<Vec<r::DeploymentMetricsChunk>>, Field(4), 3),
        (node_metrics, Option<Vec<r::NodeMetricsChunk>>, Field(5), 4),
    );
    record_view!(
        ChunkRefView,
        p::ChunkRef,
        2,
        independent,
        (kind, p::ChunkRefKind, Field(1), 0),
        (id, u64, Field(2), 1),
    );
    record_view!(
        WorkRequestView,
        p::WorkRequest,
        2,
        independent,
        (limit, u32, Field(1), 0),
        (exclude, Vec<p::ChunkRef>, Field(2), 1),
    );
    scalar_view!(p::ChunkRefKind);
    record_view!(
        MemberHelloView,
        p::MemberHello,
        2,
        independent,
        (cluster_protocol_version, u32, Field(1), 0),
        (control, p::ControlQuery, Field(2), 1),
    );
    record_view!(
        SubscriptionRequestView,
        p::SubscriptionRequest,
        6,
        independent,
        (software_version, String, Field(1), 0),
        (core_through, Option<p::CoreCursor>, Field(3), 1),
        (full_through, Option<k::BlockReference>, Field(4), 2),
        (entities, bool, Field(5), 3),
        (checkpoint, Option<w::CheckpointPin>, Field(6), 4),
        (delegated, bool, Field(7), 5),
    );
    record_view!(
        DistributionRequestView,
        p::DistributionRequest,
        3,
        independent,
        (cluster_protocol_version, u32, Field(1), 0),
        (control_head, [u8; 32], Field(2), 1),
        (minimum_block, u64, Field(3), 2),
    );
    record_view!(
        NetworkProgressView,
        p::NetworkProgress,
        3,
        independent,
        (persisted_seq, u64, Field(1), 0),
        (applied_seq, u64, Field(2), 1),
        (reconciliation_error, bool, Field(3), 2),
    );
    union_view!(
        KeyRequestMaterialView,
        p::KeyRequestMaterial,
        (ScopeShare, p::ScopeShare, 1),
        (GuardKeyId, u64, 2),
        (CustodianPairId, u64, 3),
        (LeaderScopeKey, p::LeaderScopeKey, 4),
    );
    record_view!(
        KeyRequestView,
        p::KeyRequest,
        6,
        independent,
        (control_head, [u8;32], Field(1), 0),
        (principal_id, u32, Field(2), 1),
        (material, p::KeyRequestMaterial, Field(3), 2),
        (standby_assignment_id, Option<u32>, Field(4), 3),
        (recipient, c::NonEmptyBytes, Field(5), 4),
        (signature, [u8;64], Field(6), 5),
    );
    union_view!(
        CustodySourceHolderView,
        p::CustodySourceHolder,
        (CustodyEntitlementId, u32, 1),
        (CustodianPairId, u64, 2),
        (LeaderAndStandbys, c::LeaderAndStandbys, 3),
    );
    record_view!(
        CustodySourceView,
        p::CustodySource,
        1,
        independent,
        (holder, p::CustodySourceHolder, Field(1), 0),
    );
    record_view!(
        KeyTransferView,
        p::KeyTransfer,
        5,
        independent,
        (request_hash, [u8;32], Field(1), 0),
        (sender, Option<u32>, Field(2), 1),
        (encapsulation, c::NonEmptyBytes, Field(3), 2),
        (ciphertext, c::NonEmptyBytes, Field(4), 3),
        (signature, Option<[u8;64]>, Field(5), 4),
    );
    record_view!(
        AcquireRequestView,
        p::AcquireRequest,
        2,
        independent,
        (request, p::KeyRequest, Field(1), 0),
        (offset_seed, Option<[u8;32]>, Field(2), 1),
    );
    record_view!(
        ShareProofView,
        p::ShareProof,
        2,
        independent,
        (point, [u8; 32], Field(1), 0),
        (proof, c::ShareProof, Field(2), 1),
    );
    record_view!(
        JoinConfirmationView,
        p::JoinConfirmation,
        2,
        independent,
        (join_id, [u8; 32], Field(1), 0),
        (custodian, p::ShareProof, Field(2), 1),
    );
    record_view!(
        MintConfirmationView,
        p::MintConfirmation,
        2,
        independent,
        (write, p::ProposedWrite, Field(1), 0),
        (recovery, c::SealedCopy, Field(2), 1),
    );
    record_view!(
        CustodyTransferView,
        p::CustodyTransfer,
        2,
        independent,
        (transfer, p::KeyTransfer, Field(1), 0),
        (mask, Option<Vec<u8>>, Field(2), 1),
    );
    record_view!(
        CoreCursorView,
        p::CoreCursor,
        2,
        independent,
        (block_seq, c::PositiveU64, Field(1), 0),
        (control_head, [u8; 32], Field(2), 1),
    );
    record_view!(
        ScopeShareView,
        p::ScopeShare,
        2,
        independent,
        (entitlement_id, u32, Field(1), 0),
        (key_id, u64, Field(2), 1),
    );
    record_view!(
        LeaderScopeKeyView,
        p::LeaderScopeKey,
        1,
        independent,
        (key_id, u64, Field(1), 0),
    );
    record_view!(
        InputRequestView,
        p::InputRequest,
        2,
        independent,
        (refs, p::RuntimeInputRefs, Field(1), 0),
        (requests, Vec<p::ReleaseRequest>, Field(2), 1),
    );
    record_view!(
        RuntimeInputRefsView,
        p::RuntimeInputRefs,
        2,
        independent,
        (secrets, Vec<c::SecretRef>, Field(1), 0),
        (plain_values, Vec<c::PlainValueRef>, Field(2), 1),
    );
    record_view!(
        CertificateWriteView,
        p::CertificateWrite,
        2,
        independent,
        (write, p::ProposedWrite, Field(1), 0),
        (parts, p::CustodialWriteParts, Field(2), 1),
    );
    record_view!(
        ProposedWriteView,
        p::ProposedWrite,
        4,
        independent,
        (header, p::ProposalHeader, Field(1), 0),
        (mutations, Vec<p::ProposedMutation>, Field(2), 1),
        (signature, Option<c::NonEmptyBytes>, Field(3), 2),
        (signing_context_hint, Option<[u8;32]>, Field(4), 3),
    );
    record_view!(
        ProposalHeaderView,
        p::ProposalHeader,
        6,
        independent,
        (author_kind, b::AuthorKind, Field(1), 0),
        (author, u64, Field(2), 1),
        (session, Option<b::EventHeaderSession>, Field(3), 2),
        (author_time, i64, Field(4), 3),
        (operation_id, u32, Field(5), 4),
        (nonce, [u8;8], Field(6), 5),
    );
    record_view!(EmptyView, p::Empty, 0, independent,);
    record_view!(
        FailureView,
        p::Failure,
        2,
        independent,
        (reason, p::Reason, Field(1), 0),
        (detail, String, Field(2), 1),
    );
    record_view!(
        DeploymentVersionView,
        p::DeploymentVersion,
        2,
        independent,
        (deployment_id, u64, Field(1), 0),
        (version, u32, Field(2), 1),
    );
    scalar_view!(p::Reason);
}
pub mod messages {
    use super::*;
    message_view!(HeadView, p::messages::Head, (Request, p::Empty, 1),);
    message_view!(
        ResumeSessionView,
        p::messages::ResumeSession,
        (Request, p::Credential, 1),
    );
    message_view!(LogoutView, p::messages::Logout, (Request, p::Empty, 1),);
    message_view!(
        SubscribeView,
        p::messages::Subscribe,
        (Request, p::Follow, 1),
        (Stop, p::Empty, 4),
    );
    message_view!(
        PasskeyLoginView,
        p::messages::PasskeyLogin,
        (Begin, p::Empty, 1),
        (Proof, p::PasskeyAssertion, 3),
    );
    message_view!(
        DeploymentHistoryView,
        p::messages::DeploymentHistory,
        (Request, u64, 1),
    );
    message_view!(
        AuthMethodsView,
        p::messages::AuthMethods,
        (Request, p::Empty, 1),
    );
    message_view!(
        RevokeSessionView,
        p::messages::RevokeSession,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(AccountView, p::messages::Account, (Request, p::Empty, 1),);
    message_view!(
        RootAdminsView,
        p::messages::RootAdmins,
        (Begin, p::Empty, 1),
        (Proof, p::RootSignerAnswer, 3),
    );
    message_view!(
        RecoverRootAdminView,
        p::messages::RecoverRootAdmin,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        RequestAgentSessionView,
        p::messages::RequestAgentSession,
        (Request, p::AgentAccessRequest, 1),
    );
    message_view!(
        CollectAgentSessionView,
        p::messages::CollectAgentSession,
        (Request, p::AgentCollection, 1),
    );
    message_view!(
        RevokeAgentSessionView,
        p::messages::RevokeAgentSession,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        EntityWritesView,
        p::messages::EntityWrites,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        StateSnapshotView,
        p::messages::StateSnapshot,
        (Request, p::Empty, 1),
    );
    message_view!(
        SubscribeStateView,
        p::messages::SubscribeState,
        (Request, p::Empty, 1),
        (Stop, p::Empty, 7),
    );
    message_view!(
        RecentlyDeletedView,
        p::messages::RecentlyDeleted,
        (Request, p::DeletedFilter, 1),
    );
    message_view!(
        DeploymentVersionsView,
        p::messages::DeploymentVersions,
        (Request, p::VersionQuery, 1),
    );
    message_view!(
        ResetNixStoreView,
        p::messages::ResetNixStore,
        (Request, String, 1),
    );
    message_view!(
        ValidateRepositoryView,
        p::messages::ValidateRepository,
        (Request, p::SourceCheck, 1),
    );
    message_view!(ReleasesView, p::messages::Releases, (Request, String, 1),);
    message_view!(
        ArchiveStatusView,
        p::messages::ArchiveStatus,
        (Request, p::Empty, 1),
    );
    message_view!(
        DeploymentLogsView,
        p::messages::DeploymentLogs,
        (Request, p::LogQuery, 1),
    );
    message_view!(RunReportView, p::messages::RunReport, (Request, p::Run, 1),);
    message_view!(
        PrepareOutputView,
        p::messages::PrepareOutput,
        (Request, p::DeploymentVersion, 1),
    );
    message_view!(
        MetricsView,
        p::messages::Metrics,
        (Request, p::MetricsQuery, 1),
    );
    message_view!(
        DownloadAssetView,
        p::messages::DownloadAsset,
        (Request, c::AssetRef, 1),
    );
    message_view!(UploadAssetView, p::messages::UploadAsset, (Begin, u64, 1),);
    message_view!(
        RevealSecretView,
        p::messages::RevealSecret,
        (Request, p::ReleaseRequest, 1),
    );
    message_view!(
        CheckCertificateView,
        p::messages::CheckCertificate,
        (Request, p::CertificateQuery, 1),
    );
    message_view!(
        EnrollmentRequestView,
        p::messages::EnrollmentRequest,
        (Request, p::Enrollment, 1),
    );
    message_view!(
        EnrollmentStatusView,
        p::messages::EnrollmentStatus,
        (Request, p::CertificateRequest, 1),
    );
    message_view!(
        DeploymentMoveView,
        p::messages::DeploymentMove,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        PlainValueMoveView,
        p::messages::PlainValueMove,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        AssetMoveView,
        p::messages::AssetMove,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        SecretValueView,
        p::messages::SecretValue,
        (Request, p::SecretWrite, 1),
    );
    message_view!(
        SecretMoveView,
        p::messages::SecretMove,
        (Request, p::SecretWrite, 1),
    );
    message_view!(
        UserApprovalView,
        p::messages::UserApproval,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        CustodialKeyView,
        p::messages::CustodialKey,
        (Request, p::CustodialKeyRequest, 1),
    );
    message_view!(
        EnableWritesView,
        p::messages::EnableWrites,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        RevokeUserSigningKeyView,
        p::messages::RevokeUserSigningKey,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        RevokeUserKeyView,
        p::messages::RevokeUserKey,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        RegisterUserKeyView,
        p::messages::RegisterUserKey,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        AdmitAdminView,
        p::messages::AdmitAdmin,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        CheckSignedLinkView,
        p::messages::CheckSignedLink,
        (Request, p::SignedLinkCheck, 1),
    );
    message_view!(
        CreateSignedLinkView,
        p::messages::CreateSignedLink,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        SubmitSignedLinkView,
        p::messages::SubmitSignedLink,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        RegisterLinkKeyView,
        p::messages::RegisterLinkKey,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        ApproveAgentKeyView,
        p::messages::ApproveAgentKey,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        RevokeAgentSigningKeyView,
        p::messages::RevokeAgentSigningKey,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        RevokeLinkView,
        p::messages::RevokeLink,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        KeyLoginView,
        p::messages::KeyLogin,
        (Begin, p::Empty, 1),
        (Proof, p::KeyAssertion, 3),
    );
    message_view!(
        RootRecoveryView,
        p::messages::RootRecovery,
        (Begin, p::Empty, 1),
        (Proof, p::RootSignerAnswer, 3),
    );
    message_view!(
        RotateCustodialKeysView,
        p::messages::RotateCustodialKeys,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        RestoreCustodyView,
        p::messages::RestoreCustody,
        (Request, p::CustodyRestoreRequest, 1),
    );
    message_view!(
        SubmitControlView,
        p::messages::SubmitControl,
        (Request, p::ControlSubmission, 1),
    );
    message_view!(
        RotateGuardKeyView,
        p::messages::RotateGuardKey,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        RecoveryCopiesView,
        p::messages::RecoveryCopies,
        (Begin, p::Empty, 1),
        (Proof, p::RecoveryCopiesRequest, 3),
    );
    message_view!(
        RewrapRecoveryView,
        p::messages::RewrapRecovery,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        RetireRecoveryCopiesView,
        p::messages::RetireRecoveryCopies,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        ControlStatusView,
        p::messages::ControlStatus,
        (Request, p::Empty, 1),
    );
    message_view!(
        ReadControlView,
        p::messages::ReadControl,
        (Request, p::ControlQuery, 1),
    );
    message_view!(AssetView, p::messages::Asset, (Request, c::AssetRef, 1),);
    message_view!(
        RuntimeInputsView,
        p::messages::RuntimeInputs,
        (Request, p::InputRequest, 1),
    );
    message_view!(
        ChunksSyncView,
        p::messages::ChunksSync,
        (Request, p::ChunkInventory, 1),
    );
    message_view!(
        ChunksUploadWorkView,
        p::messages::ChunksUploadWork,
        (Request, p::WorkRequest, 1),
    );
    message_view!(
        ChunksUploadedView,
        p::messages::ChunksUploaded,
        (Request, Vec<p::ChunkRef>, 1),
    );
    message_view!(
        ConnectView,
        p::messages::Connect,
        (Hello, p::MemberHello, 1),
    );
    message_view!(
        InstanceStatusesView,
        p::messages::InstanceStatuses,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        NetworkStatusView,
        p::messages::NetworkStatus,
        (Request, p::NetworkProgress, 1),
    );
    message_view!(
        QueryLogsView,
        p::messages::QueryLogs,
        (Result, p::LogResults, 2),
        (Refused, p::Failure, 3),
        (CompressedResult, p::CompressedPayload, 4),
    );
    message_view!(
        QueryMetricsView,
        p::messages::QueryMetrics,
        (Result, p::MetricResults, 2),
        (Refused, p::Failure, 3),
    );
    message_view!(
        ClusterPrepareOutputView,
        p::messages::ClusterPrepareOutput,
        (Chunk, Vec<u8>, 2),
        (Finished, p::Empty, 3),
        (Failed, p::Failure, 4),
    );
    message_view!(
        AcmeAttemptFailureView,
        p::messages::AcmeAttemptFailure,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        AcmeAttemptReportView,
        p::messages::AcmeAttemptReport,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        AcmeAttemptCertificateView,
        p::messages::AcmeAttemptCertificate,
        (Request, p::CertificateWrite, 1),
    );
    message_view!(
        NodeReportView,
        p::messages::NodeReport,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        NodeStatusView,
        p::messages::NodeStatus,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        InstanceSessionView,
        p::messages::InstanceSession,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        AcquireCustodyView,
        p::messages::AcquireCustody,
        (Request, p::AcquireRequest, 1),
        (ConfirmMint, p::MintConfirmation, 5),
        (ConfirmJoin, p::JoinConfirmation, 8),
    );
    message_view!(
        TransferCustodyView,
        p::messages::TransferCustody,
        (Result, p::CustodyTransfer, 2),
        (Refused, p::Failure, 3),
    );
    message_view!(
        ContributeView,
        p::messages::Contribute,
        (Result, p::ReleaseContribution, 2),
        (Refused, p::Failure, 3),
    );
    message_view!(
        IngressKeyView,
        p::messages::IngressKey,
        (Request, p::Empty, 1),
    );
    message_view!(
        AcquirePrimaryMaterialView,
        p::messages::AcquirePrimaryMaterial,
        (Request, p::KeyRequest, 1),
    );
    message_view!(
        RewrapCustodyView,
        p::messages::RewrapCustody,
        (Write, p::ProposedWrite, 2),
        (Declined, p::Failure, 3),
    );
    message_view!(
        ReportInventoryView,
        p::messages::ReportInventory,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        ClusterSubscribeView,
        p::messages::ClusterSubscribe,
        (Hello, p::SubscriptionRequest, 1),
    );
    message_view!(
        PublishConnectivityView,
        p::messages::PublishConnectivity,
        (Request, p::ProposedWrite, 1),
    );
    message_view!(
        DistributeView,
        p::messages::Distribute,
        (Request, p::DistributionRequest, 1),
    );
    message_view!(
        SourceCredentialView,
        p::messages::SourceCredential,
        (Request, p::ReleaseRequest, 1),
    );
}
impl Flat for b::Mutation {}
impl Flat for b::MutationBody {}
impl Flat for b::MutationHeader {}
impl Flat for c::AssetRef {}
impl Flat for c::AuthorizedKey {}
impl Flat for c::ContainerCapability {}
impl core::ControlWriteView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.changes().items() + self.signatures().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<c::ControlWrite> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for c::CustodialKey {}
impl Flat for c::Established {}
impl Flat for c::IPv4Address {}
impl Flat for c::IPv6Address {}
impl core::InlineNodeProfileView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.ssh().map_or(0, |v| v.items()) + self.sudo().map_or(0, |v| v.items())
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<c::InlineNodeProfile> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for c::LeaderAndStandbys {}
impl core::NodeView<&[u8]> {
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<c::Node> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for c::NodeCapabilities {}
impl core::NodeCapacityView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.devices().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<c::NodeCapacity> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for c::NodeDevice {}
impl Flat for c::NodeOperator {}
impl Flat for c::NodeProfileReference {}
impl Flat for c::NodeRelease {}
impl core::NodeReportedView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.host_addresses().count() + self.capacity().map_or(0, |v| v.items())
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<c::NodeReported> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for c::NodeSigningKey {}
impl Flat for c::Pending {}
impl Flat for c::PlainValueRef {}
impl Flat for c::ProxyRelease {}
impl Flat for c::RunningRelease {}
impl Flat for c::SealedCopy {}
impl Flat for c::SecretRef {}
impl Flat for c::ShareProof {}
impl Flat for c::SourceRef {}
impl core::SshAccessView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.users().count() + self.authorized_keys().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<c::SshAccess> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl core::SshServerView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.access().map(|v| 1 + v.items()).sum::<usize>()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<c::SshServer> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl core::SudoView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.passwordless_users().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<c::Sudo> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for c::WrappingKeyRef {}
impl Flat for k::AllSpaces {}
impl Flat for k::BlockReference {}
impl Flat for k::ClusterIdentity {}
impl control::ControlChangesView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.mutations().map(|v| 1 + v.items()).sum::<usize>()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<k::ControlChanges> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl control::ControlGrantView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.permissions().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<k::ControlGrant> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl control::ControlMutationBodyView<'_> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        match self {
            Self::ControlPrincipal(_) => 0,
            Self::WrappingRecipient(_) => 0,
            Self::ControlGrant(v) => v.items(),
            Self::LeaderAssignment(_) => 0,
            Self::StandbyAssignment(_) => 0,
            Self::DistributorAssignment(_) => 0,
            Self::CustodyEntitlement(v) => v.items(),
            Self::RootSigning(v) => v.items(),
            Self::RecoveryPolicy(_) => 0,
            Self::VerificationPolicy(_) => 0,
            Self::ClusterIdentity(_) => 0,
        }
    }
}
impl control::ControlMutationView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.body().map_or(0, |v| v.items())
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<k::ControlMutation> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for k::ControlMutationHeader {}
impl Flat for k::ControlPrincipal {}
impl Flat for k::ControlSignature {}
impl control::CustodyEntitlementView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.selectors().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<k::CustodyEntitlement> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for k::CustodyScopeId {}
impl Flat for k::DistributorAssignment {}
impl Flat for k::ExactScope {}
impl Flat for k::IngressScope {}
impl Flat for k::LeaderAssignment {}
impl Flat for k::LeaderScope {}
impl Flat for k::ParticipantKeys {}
impl Flat for k::RecoveryPolicy {}
impl control::RootSigningView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.signers().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<k::RootSigning> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for k::SigningKey {}
impl Flat for k::SpaceScope {}
impl Flat for k::StandbyAssignment {}
impl Flat for k::VerificationPolicy {}
impl Flat for k::WrappingKey {}
impl Flat for k::WrappingRecipient {}
impl Flat for p::AcquireRequest {}
impl Flat for p::AgentAccessIntent {}
impl Flat for p::AgentAccessRequest {}
impl protocols::AgentCollectionView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.activation().map_or(0, |v| v.items())
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::AgentCollection> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::CertificateQuery {}
impl Flat for p::CertificateRequest {}
impl protocols::CertificateWriteView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.write().items()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::CertificateWrite> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl protocols::ChunkInventoryView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.logs().map_or(0, |v| v.count())
            + self.deployment_metrics().map_or(0, |v| v.count())
            + self.node_metrics().map_or(0, |v| v.count())
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::ChunkInventory> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::ChunkRef {}
impl Flat for p::CompressedPayload {}
impl Flat for p::ControlPosition {}
impl Flat for p::ControlQuery {}
impl protocols::ControlSubmissionView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.write().items() + self.nodes().map(|v| 1 + v.items()).sum::<usize>()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::ControlSubmission> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::CoreCursor {}
impl Flat for p::Credential {}
impl Flat for p::CustodialKeyRequest {}
impl Flat for p::CustodialWriteParts {}
impl Flat for p::CustodyAnswer {}
impl Flat for p::CustodyKeyContext {}
impl protocols::CustodyRestoreRequestView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.transfers().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::CustodyRestoreRequest> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::CustodySource {}
impl Flat for p::CustodyTransfer {}
impl Flat for p::DataKeyWrap {}
impl Flat for p::DeletedFilter {}
impl Flat for p::DeploymentVersion {}
impl Flat for p::DistributionRequest {}
impl Flat for p::Empty {}
impl protocols::EnrollmentView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.write().items()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::Enrollment> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::Failure {}
impl protocols::FieldStatsView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.top().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::FieldStats> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl protocols::FilterView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.values().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::Filter> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::Follow {}
impl protocols::HistogramView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.counts_by_level()
            .map(|(_, v)| 1 + v.count())
            .sum::<usize>()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::Histogram> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::Image {}
impl protocols::InputRequestView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.refs().items() + self.requests().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::InputRequest> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::JoinConfirmation {}
impl Flat for p::KeyAssertion {}
impl Flat for p::KeyRequest {}
impl Flat for p::KeyTransfer {}
impl Flat for p::LeaderScopeKey {}
impl protocols::LogQueryView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.filters().map(|v| 1 + v.items()).sum::<usize>()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::LogQuery> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl protocols::LogRecordView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.fields().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::LogRecord> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl protocols::LogResultsView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.records().map(|v| 1 + v.items()).sum::<usize>()
            + self.histogram().map_or(0, |v| v.items())
            + self.fields().map(|v| 1 + v.items()).sum::<usize>()
            + self.warnings().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::LogResults> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::MemberHello {}
impl protocols::MetricResultsView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.data().items() + self.warnings().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::MetricResults> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl protocols::MetricResultsLatestView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.samples().map(|v| 1 + v.items()).sum::<usize>() + self.volumes().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::MetricResultsLatest> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl protocols::MetricResultsRangeView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.series().map(|v| 1 + v.items()).sum::<usize>()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::MetricResultsRange> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::MetricSource {}
impl Flat for p::MetricSourceInstance {}
impl protocols::MetricsQueryView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.fields().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::MetricsQuery> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::MetricsQueryLatest {}
impl Flat for p::MetricsQueryRange {}
impl protocols::MintConfirmationView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.write().items()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::MintConfirmation> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::NetworkProgress {}
impl Flat for p::Nodes {}
impl Flat for p::PasskeyAssertion {}
impl Flat for p::ProposalHeader {}
impl protocols::ProposedWriteView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.mutations().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::ProposedWrite> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl protocols::RecoveryCopiesRequestView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.keys().count() + self.guard_keys().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::RecoveryCopiesRequest> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::ReleaseContext {}
impl Flat for p::ReleaseContribution {}
impl Flat for p::ReleaseRecipient {}
impl Flat for p::ReleaseRequest {}
impl Flat for p::Repository {}
impl Flat for p::RootSignerAnswer {}
impl Flat for p::Run {}
impl protocols::RuntimeInputRefsView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.secrets().count() + self.plain_values().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::RuntimeInputRefs> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl protocols::SampleView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.counters().count() + self.gauges().count() + self.rates_per_second().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::Sample> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::ScopeShare {}
impl protocols::SecretWriteView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.write().items()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::SecretWrite> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl protocols::SeriesView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.values().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::Series> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::ShareProof {}
impl Flat for p::SignedLinkCheck {}
impl Flat for p::SourceCheck {}
impl Flat for p::Stats {}
impl Flat for p::SubscriptionRequest {}
impl Flat for p::TimeRange {}
impl Flat for p::VersionQuery {}
impl Flat for p::Volume {}
impl protocols::WorkRequestView<&[u8]> {
    /// The items of every list and map of the value, at every depth.
    pub fn items(&self) -> usize {
        self.exclude().count()
    }
    /// The owned record, where it holds no more items than a limit that the caller states.
    pub fn owned_within(&self, most: usize) -> Option<p::WorkRequest> {
        (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
    }
}
impl Flat for p::WorkloadFilter {}
impl Flat for r::ChunkArchive {}
impl Flat for r::ChunkLocation {}
impl Flat for r::DeploymentMetricsChunk {}
impl Flat for r::LogChunk {}
impl Flat for r::NodeMetricsChunk {}
impl Flat for w::CheckpointPin {}
impl Flat for c::AcmeChallengeAnswer {}
impl Flat for c::AcmeChallengeReadyReport {}
impl Flat for c::AcmeIssuanceFailure {}
impl Flat for c::AcmeIssuedCertificate {}
impl Flat for r::AgentSession {}
impl Flat for r::AgentToken {}
impl Flat for c::AgentSessionInvite {}
impl Flat for c::AgentSessionInviteKey {}
impl Flat for c::AgentSigningKey {}
impl Flat for k::AllocationCounters {}
impl Flat for c::Asset {}
impl Flat for c::AssetContent {}
impl Flat for c::AssetArchive {}
impl Flat for c::Attached {}
impl Flat for c::Deleting {}
impl Flat for c::Unclaimed {}
impl Flat for c::AssetDirectory {}
impl Flat for c::AssetPlacement {}
impl Flat for c::AuthzAllSpaces {}
impl Flat for c::AuthzAllow {}
impl Flat for c::AuthzDeny {}
impl Flat for c::BoolSetting {}
impl Flat for c::ClusterServiceAccount {}
impl Flat for k::DistributorEntry {}
impl Flat for k::IdentityEntry {}
impl Flat for k::LeaderEntry {}
impl Flat for k::PrincipalEntry {}
impl Flat for k::RecipientEntry {}
impl Flat for k::RecoveryEntry {}
impl Flat for k::StandbyEntry {}
impl Flat for k::VerificationEntry {}
impl Flat for c::CustodialKeyRecovery {}
impl Flat for c::Standard {}
impl Flat for c::Threshold {}
impl Flat for c::CustodianContribution {}
impl Flat for c::CustodianPair {}
impl Flat for c::AddressEnv {}
impl Flat for c::AssetEnv {}
impl Flat for c::AssetMount {}
impl Flat for c::AtPath {}
impl Flat for c::DeviceRequest {}
impl Flat for c::CrossDeploymentMount {}
impl Flat for c::DefaultPath {}
impl Flat for c::HostMount {}
impl Flat for c::LiteralEnv {}
impl Flat for c::NoVolume {}
impl Flat for c::OwnAddressEnv {}
impl Flat for c::PlainValueEnv {}
impl Flat for c::SecretEnv {}
impl Flat for c::NixImageBuild {}
impl Flat for c::RemoteImage {}
impl Flat for c::DeploymentTarget {}
impl Flat for c::OwnSpace {}
impl Flat for c::IpFilter {}
impl Flat for c::Recreate {}
impl Flat for c::Rollover {}
impl Flat for c::ContainerReadinessSignal {}
impl Flat for c::DeploymentAddress {}
impl Flat for c::DeploymentVolume {}
impl Flat for c::DynamicScheduling {}
impl Flat for c::GuardKey {}
impl Flat for c::GuardKeyRecovery {}
impl Flat for c::HostStore {}
impl Flat for c::IPv4Prefix {}
impl Flat for c::IPv6Prefix {}
impl Flat for c::AcmeCertSource {}
impl Flat for c::HttpsRoute {}
impl Flat for c::SecretCertSource {}
impl Flat for c::AnyNode {}
impl Flat for c::SpecificNode {}
impl Flat for c::TlsPassthroughConfig {}
impl Flat for c::IngressTarget {}
impl Flat for c::Instance {}
impl Flat for c::DeploymentRef {}
impl Flat for c::InstanceSession {}
impl Flat for r::PreparerStatus {}
impl Flat for c::ListenAddress {}
impl Flat for c::AnyAddress {}
impl Flat for c::MintOffer {}
impl Flat for c::MintTerms {}
impl Flat for c::NetPortMatch {}
impl Flat for c::PortRange {}
impl Flat for c::NetworkPolicyPeer {}
impl Flat for c::DeploymentPeer {}
impl Flat for c::SpacePeer {}
impl Flat for c::NixStoreGeneration {}
impl Flat for c::NodeInvite {}
impl Flat for c::NodeInviteKey {}
impl Flat for r::NodeObservedStatus {}
impl Flat for r::ReconcileFailures {}
impl Flat for r::RuntimeVersions {}
impl Flat for c::PlainValue {}
impl Flat for c::PlainValuePlacement {}
impl Flat for c::PublicEndpoint {}
impl Flat for c::Retention {}
impl Flat for c::Days {}
impl Flat for c::Forever {}
impl Flat for c::RetentionPolicy {}
impl Flat for c::RootSignature {}
impl Flat for c::S3Target {}
impl Flat for c::Secret {}
impl Flat for c::CustodialSealed {}
impl Flat for c::GuardSeal {}
impl Flat for c::SecretPlacement {}
impl Flat for c::ServiceAccountRef {}
impl Flat for c::PinnedInput {}
impl Flat for c::SourceImage {}
impl Flat for c::SourceRepository {}
impl Flat for c::Space {}
impl Flat for c::SpaceServiceAccount {}
impl Flat for c::StringSetting {}
impl Flat for c::ArchiveOff {}
impl Flat for c::ArchiveOn {}
impl Flat for c::AuthSettings {}
impl Flat for c::ManagedHost {}
impl Flat for c::SelfHosted {}
impl Flat for c::BackupOff {}
impl Flat for c::BackupOn {}
impl Flat for c::ClusterListener {}
impl Flat for c::PublicListener {}
impl Flat for c::Acme {}
impl Flat for c::CertificateSecret {}
impl Flat for c::LocalCa {}
impl Flat for c::PlainHttp {}
impl Flat for c::User {}
impl Flat for c::UserInviteKey {}
impl Flat for c::UserKey {}
impl Flat for c::ExternalSigningKey {}
impl Flat for c::P256SigningKey {}
impl Flat for c::WebAuthnKey {}
impl Flat for c::UserProfile {}
impl Flat for c::UserRecovery {}
impl Flat for c::UserRecoveryKey {}
impl Flat for r::UserSession {}
impl Flat for c::UserSigningKey {}
impl Flat for c::VaultDirectory {}
#[cfg(test)]
pub(super) fn each_view(agreement: &mut tests::Agreement) {
    agreement.record::<b::Mutation>();
    agreement.record::<b::MutationHeader>();
    agreement.record::<b::MutationBody>();
    agreement.record::<w::CheckpointPin>();
    agreement.record::<p::AgentAccessIntent>();
    agreement.record::<p::AgentAccessRequest>();
    agreement.record::<p::AgentCollection>();
    agreement.record::<p::PasskeyAssertion>();
    agreement.record::<p::KeyAssertion>();
    agreement.record::<p::ControlPosition>();
    agreement.record::<p::ControlQuery>();
    agreement.record::<p::RootSignerAnswer>();
    agreement.record::<p::ControlSubmission>();
    agreement.record::<p::CustodyRestoreRequest>();
    agreement.record::<p::RecoveryCopiesRequest>();
    agreement.record::<p::CustodyAnswer>();
    agreement.record::<p::DeletedFilter>();
    agreement.record::<p::VersionQuery>();
    agreement.record::<p::Enrollment>();
    agreement.record::<p::CertificateRequest>();
    agreement.record::<p::SignedLinkCheck>();
    agreement.record::<p::Run>();
    agreement.record::<p::WorkloadFilter>();
    agreement.record::<p::TimeRange>();
    agreement.record::<p::LogQuery>();
    agreement.record::<p::CompressedPayload>();
    agreement.record::<p::LogResults>();
    agreement.record::<p::MetricsQuery>();
    agreement.record::<p::MetricSource>();
    agreement.record::<p::MetricResults>();
    agreement.record::<p::Filter>();
    agreement.record::<p::LogRecord>();
    agreement.record::<p::Stats>();
    agreement.record::<p::Histogram>();
    agreement.record::<p::FieldStats>();
    agreement.record::<p::Nodes>();
    agreement.record::<p::MetricsQueryLatest>();
    agreement.record::<p::MetricsQueryRange>();
    agreement.record::<p::MetricSourceInstance>();
    agreement.record::<p::Sample>();
    agreement.record::<p::Volume>();
    agreement.record::<p::MetricResultsLatest>();
    agreement.record::<p::Series>();
    agreement.record::<p::MetricResultsRange>();
    agreement.record::<p::CustodyKeyContext>();
    agreement.record::<p::DataKeyWrap>();
    agreement.record::<p::CustodialWriteParts>();
    agreement.record::<p::SecretWrite>();
    agreement.record::<p::ReleaseContext>();
    agreement.record::<p::ReleaseRecipient>();
    agreement.record::<p::ReleaseRequest>();
    agreement.record::<p::ReleaseContribution>();
    agreement.record::<p::CertificateQuery>();
    agreement.record::<p::CustodialKeyRequest>();
    agreement.record::<p::SourceCheck>();
    agreement.record::<p::Repository>();
    agreement.record::<p::Image>();
    agreement.record::<p::Credential>();
    agreement.record::<p::Follow>();
    agreement.record::<p::ChunkInventory>();
    agreement.record::<p::ChunkRef>();
    agreement.record::<p::WorkRequest>();
    agreement.record::<p::MemberHello>();
    agreement.record::<p::SubscriptionRequest>();
    agreement.record::<p::DistributionRequest>();
    agreement.record::<p::NetworkProgress>();
    agreement.record::<p::KeyRequest>();
    agreement.record::<p::CustodySource>();
    agreement.record::<p::KeyTransfer>();
    agreement.record::<p::AcquireRequest>();
    agreement.record::<p::ShareProof>();
    agreement.record::<p::JoinConfirmation>();
    agreement.record::<p::MintConfirmation>();
    agreement.record::<p::CustodyTransfer>();
    agreement.record::<p::CoreCursor>();
    agreement.record::<p::ScopeShare>();
    agreement.record::<p::LeaderScopeKey>();
    agreement.record::<p::InputRequest>();
    agreement.record::<p::RuntimeInputRefs>();
    agreement.record::<p::CertificateWrite>();
    agreement.record::<p::ProposedWrite>();
    agreement.record::<p::ProposalHeader>();
    agreement.record::<p::Empty>();
    agreement.record::<p::Failure>();
    agreement.record::<p::DeploymentVersion>();
    agreement.message::<p::messages::Head>();
    agreement.message::<p::messages::ResumeSession>();
    agreement.message::<p::messages::Logout>();
    agreement.message::<p::messages::Subscribe>();
    agreement.message::<p::messages::PasskeyLogin>();
    agreement.message::<p::messages::DeploymentHistory>();
    agreement.message::<p::messages::AuthMethods>();
    agreement.message::<p::messages::RevokeSession>();
    agreement.message::<p::messages::Account>();
    agreement.message::<p::messages::RootAdmins>();
    agreement.message::<p::messages::RecoverRootAdmin>();
    agreement.message::<p::messages::RequestAgentSession>();
    agreement.message::<p::messages::CollectAgentSession>();
    agreement.message::<p::messages::RevokeAgentSession>();
    agreement.message::<p::messages::EntityWrites>();
    agreement.message::<p::messages::StateSnapshot>();
    agreement.message::<p::messages::SubscribeState>();
    agreement.message::<p::messages::RecentlyDeleted>();
    agreement.message::<p::messages::DeploymentVersions>();
    agreement.message::<p::messages::ResetNixStore>();
    agreement.message::<p::messages::ValidateRepository>();
    agreement.message::<p::messages::Releases>();
    agreement.message::<p::messages::ArchiveStatus>();
    agreement.message::<p::messages::DeploymentLogs>();
    agreement.message::<p::messages::RunReport>();
    agreement.message::<p::messages::PrepareOutput>();
    agreement.message::<p::messages::Metrics>();
    agreement.message::<p::messages::DownloadAsset>();
    agreement.message::<p::messages::UploadAsset>();
    agreement.message::<p::messages::RevealSecret>();
    agreement.message::<p::messages::CheckCertificate>();
    agreement.message::<p::messages::EnrollmentRequest>();
    agreement.message::<p::messages::EnrollmentStatus>();
    agreement.message::<p::messages::DeploymentMove>();
    agreement.message::<p::messages::PlainValueMove>();
    agreement.message::<p::messages::AssetMove>();
    agreement.message::<p::messages::SecretValue>();
    agreement.message::<p::messages::SecretMove>();
    agreement.message::<p::messages::UserApproval>();
    agreement.message::<p::messages::CustodialKey>();
    agreement.message::<p::messages::EnableWrites>();
    agreement.message::<p::messages::RevokeUserSigningKey>();
    agreement.message::<p::messages::RevokeUserKey>();
    agreement.message::<p::messages::RegisterUserKey>();
    agreement.message::<p::messages::AdmitAdmin>();
    agreement.message::<p::messages::CheckSignedLink>();
    agreement.message::<p::messages::CreateSignedLink>();
    agreement.message::<p::messages::SubmitSignedLink>();
    agreement.message::<p::messages::RegisterLinkKey>();
    agreement.message::<p::messages::ApproveAgentKey>();
    agreement.message::<p::messages::RevokeAgentSigningKey>();
    agreement.message::<p::messages::RevokeLink>();
    agreement.message::<p::messages::KeyLogin>();
    agreement.message::<p::messages::RootRecovery>();
    agreement.message::<p::messages::RotateCustodialKeys>();
    agreement.message::<p::messages::RestoreCustody>();
    agreement.message::<p::messages::SubmitControl>();
    agreement.message::<p::messages::RotateGuardKey>();
    agreement.message::<p::messages::RecoveryCopies>();
    agreement.message::<p::messages::RewrapRecovery>();
    agreement.message::<p::messages::RetireRecoveryCopies>();
    agreement.message::<p::messages::ControlStatus>();
    agreement.message::<p::messages::ReadControl>();
    agreement.message::<p::messages::Asset>();
    agreement.message::<p::messages::RuntimeInputs>();
    agreement.message::<p::messages::ChunksSync>();
    agreement.message::<p::messages::ChunksUploadWork>();
    agreement.message::<p::messages::ChunksUploaded>();
    agreement.message::<p::messages::Connect>();
    agreement.message::<p::messages::InstanceStatuses>();
    agreement.message::<p::messages::NetworkStatus>();
    agreement.message::<p::messages::QueryLogs>();
    agreement.message::<p::messages::QueryMetrics>();
    agreement.message::<p::messages::ClusterPrepareOutput>();
    agreement.message::<p::messages::AcmeAttemptFailure>();
    agreement.message::<p::messages::AcmeAttemptReport>();
    agreement.message::<p::messages::AcmeAttemptCertificate>();
    agreement.message::<p::messages::NodeReport>();
    agreement.message::<p::messages::NodeStatus>();
    agreement.message::<p::messages::InstanceSession>();
    agreement.message::<p::messages::AcquireCustody>();
    agreement.message::<p::messages::TransferCustody>();
    agreement.message::<p::messages::Contribute>();
    agreement.message::<p::messages::IngressKey>();
    agreement.message::<p::messages::AcquirePrimaryMaterial>();
    agreement.message::<p::messages::RewrapCustody>();
    agreement.message::<p::messages::ReportInventory>();
    agreement.message::<p::messages::ClusterSubscribe>();
    agreement.message::<p::messages::PublishConnectivity>();
    agreement.message::<p::messages::Distribute>();
    agreement.message::<p::messages::SourceCredential>();
}
