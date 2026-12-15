// @generated from datamodel by protocol/generate.py. Do not edit.
use super::*;
use crate::{
    projections,
    protocols::{self as p, messages},
    wire,
};
enumeration!(block::MutationKind, Create, Update, Delete, Clone);
record!(block::MutationHeader, entity_type: 1, kind: 2, entity_id: 3, version: 4, source_id: 5);
record!(block::MutationBody, payload: 1);
record!(block::Mutation, header: 1, body: 2);
record!(wire::ViewerMessage, heartbeat: 4, backup_status: 5, ingress_diagnostics: 6, secrets_status: 7, block_seq: 8, node_access: 9, block: 11);
record!(wire::BlockFrame, core: 3, reported: 4, log_size_bytes: 5, block: 6);
record!(wire::CoreFrame, changes: 2);
record!(wire::ReportedFrame, changes: 2);
record!(wire::CoreStateChange, path: 2, removed: 3, leaf: 4);
record!(wire::ReportedStateChange, path: 2, removed: 3, leaf: 4);
union!(wire::CoreStateLeafValue, SystemConfigWrapper: 1, NodeWrapper: 2, NetworkPolicyWrapper: 3, SpaceDomainPolicyWrapper: 4, NodeAccessPolicyWrapper: 5, AuthzGrantTemplateWrapper: 6, AuthzGrantWrapper: 7, NixStoreResetWrapper: 8, AcmeIssuanceAttemptWrapper: 11, SpaceWrapper: 12, OptionalDeploymentWrapper: 13, InstanceWrapper: 14, SecretWrapper: 15, PlainValueWrapper: 16, VaultDirectoryWrapper: 17, AssetDirectoryWrapper: 19, UserWrapper: 20, AgentSessionWrapper: 21, UserSessionWrapper: 22, U64: 28, String: 30, UserInviteWrapper: 31, UserRecoveryWrapper: 32, ListDescriptor: 33, CoreEntityCounts: 34, DeploymentCounts: 35, InstanceCounts: 36, NodeCounts: 37, ValueCounts: 38, ReconcilingEntityCounts: 41, NodeInviteWrapper: 42, NodeProfileWrapper: 43, ServiceAccountWrapper: 45, AgentSessionInviteWrapper: 47, AssetViewWrapper: 48);
record!(wire::CoreStateLeaf, value: 1);
union!(wire::ReportedStateLeafValue, InstanceStatus: 23, NodeObservedStatus: 24, U64: 28, ListDescriptor: 33, ReportedEntityCounts: 34, InstanceStatusCounts: 39, NodeStatusCounts: 40, NodeReportedStatus: 44);
record!(wire::ReportedStateLeaf, value: 1);
record!(wire::ListDescriptor, count: 1);
record!(wire::BackupStatus, configured: 1, running: 2, in_sync: 3, last_sync_at: 6, error: 7, asset_pending: 8, asset_target_s3: 9, asset_error: 10, asset_keep_local: 11, db_size_bytes: 12, local_block_seq: 14, remote_block_seq: 15, format: 16, other_formats: 17, files: 18, last_compaction_at: 19);
record!(wire::IngressDiagnostic, deployment_id: 1, message: 2);
record!(wire::IngressDiagnosticList, items: 1);
record!(wire::SecretsStatus, unlocked: 1, root_key_configured: 2, root_key_rotation_due: 3);
record!(wire::NodeAccess, node_id: 1, run_deployment_spaces: 2);
record!(wire::NodeAccessList, items: 1);
record!(wire::ApiEndpoint, scheme: 1, host: 2, port: 3, ca_pem: 4);
record!(wire::ProjectionFrame, block_seq: 1, snapshot: 3, entries: 5);
record!(wire::ProjectionPath, elements: 1);
record!(wire::ProjectionEntry, path: 1, removed: 2, node: 3);
enumeration!(wire::ProjectionNodeKind, Leaf, Branch);
record!(wire::WriteStreamOpening, status_watermarks: 1, node_status_version: 2);
record!(wire::StatusBatch, statuses: 1);
record!(wire::StatusWatermark, instance_id: 1, version: 3);
record!(wire::StatusVersion, version: 1, status: 2);
union!(wire::OperationErrorRejection, Malformed: 1, RuleRejection: 2, AccessRejection: 3, Stale: 4, LawViolations: 5);
record!(wire::OperationError, rejection: 1);
enumeration!(wire::LawLevel, Value, Instance, Entity, Global);
enumeration!(wire::LawOwnerKind, Root, Child, Mat, Scalar, Enum, Group);
enumeration!(wire::LawKind, Written, Key, Exists, Transitions);
record!(wire::LawIdentity, module: 1, level: 2, owner: 3, owner_n: 4, kind: 5, n: 6);
record!(wire::Path, steps: 1);
record!(wire::Violation, law: 1, paths: 2);
record!(wire::MutationPaths, mutation: 1, paths: 2);
record!(wire::Malformed, reason: 1, at: 2);
record!(wire::RuleRejection, operation_id: 1, rule: 2, mutations: 3, entities: 4);
record!(wire::AccessRejection, items: 1);
record!(wire::Stale, mutations: 1);
record!(wire::LawViolations, mutations: 1, truncated: 2);
enumeration!(wire::PathStepKind, Field, Index, MapKey, Alternative);
record!(wire::PathStep, kind: 1, n: 2, key: 3);
enumeration!(
    wire::MalformedReason,
    OperationUnknown,
    NoMutations,
    Header,
    Body,
    EntityTwice,
    ValueType
);
enumeration!(
    wire::OperationRule,
    NotWritable,
    BuiltinStated,
    VolumeIdStated,
    Unchanged,
    AssetContentNotStored,
    NodeFieldsFixed,
    NodeStatusChange,
    DeploymentNotStopped,
    NodeInviteForm,
    NodeHasDeployments,
    NodeSoftware,
    AgentSessionInviteForm,
    MoveShape,
    MoveSameSpace,
    MoveReferrersDiffer,
    MoveMutationsDiffer,
    MoveToSystemSecret,
    MoveNotStopped,
    MoveReferrerPinsOldVersion,
    MoveNamedBySettings,
    MoveContentNotLocal,
    MoveOfSystemSecret,
    SettingsLargeAssetsNotLocal,
    SecretsLocked,
    SettingsWebCertificate,
    SettingsListeners,
    StatusVersionsNotInOrder,
    AcmeFailureShape,
    AcmeFailureChangesMore,
    AcmeReportShape,
    AcmeReportChangesMore,
    AcmeReportRetryTooLate,
    AcmeCertificateShape,
    AcmeCertificateChangesMore,
    AcmeCertificateInvalid,
    NodeEnrollmentShape,
    NodeEnrollmentForm,
    NodeEnrollmentInviteClosed,
    NodeEnrollmentUnderlayFamily,
    SecretValueShape,
    SecretPlacementShape,
    ViewedUpdatesShape,
    ViewedUpdateChangesMore,
    ViewedUpdateForm,
    AgentSessionRequestExpired,
    UserApprovalShape,
    UserApprovalChangesMore,
    NodeReportShape,
    NodeReportChangesMore,
    NodeReportForm,
    NodeReportUnderlayFamily,
    NodeStatusShape,
    NodeStatusForm,
    InstanceSessionShape,
    InstanceSessionAccount,
    AgentSessionRequestShape,
    AgentSessionRequestForm,
    AgentSessionRequestInviteClosed,
    AgentSessionRequestPending
);
record!(wire::EntityRef, entity_type: 1, entity_id: 2);
union!(wire::AccessRejectionItemPermission, AuthzDeploymentPermission: 1, AuthzSecretPermission: 2, AuthzPlainValuePermission: 3, AuthzAssetPermission: 4, AuthzNetworkPolicyPermission: 5, AuthzServiceAccountPermission: 6, AuthzNodePermission: 7, AuthzSpacePermission: 8, AuthzNodeAccessPolicyPermission: 9, AuthzSpaceDomainPolicyPermission: 10, AuthzClusterPermission: 11, AuthzUserPermission: 12, AuthzAccessPermission: 13);
record!(wire::AccessRejectionItem, mutation: 1, paths: 2, permission: 5);
record!(wire::MutationViolations, violations: 1);
record!(p::AgentRequest, pickup_secret: 1, approval_code: 2, status: 3, expires_at: 4);
record!(p::AgentCredential, session_id: 1, credential: 2, expires_at: 3);
record!(p::AgentPickup, status: 1, issued: 2);
record!(p::TransferTicket, token: 1, size_bytes: 2);
record!(p::StoredContent, sha256: 2, size_bytes: 3, content_id: 4, expires_at: 5);
record!(p::PasskeyOptions, challenge: 1, relying_party_id: 2, require_user_verification: 3);
record!(p::RegistrationOptions, options: 1, relying_party_name: 2, user_handle: 3, user_name: 4, display_name: 5, algorithms: 6, excluded_credential_ids: 7, require_resident_key: 8);
record!(p::PasskeyAssertion, credential_id: 1, client_data_json: 2, authenticator_data: 3, signature: 4, user_handle: 5);
record!(p::PasskeyRegistration, credential_id: 1, client_data_json: 2, attestation_object: 3, transports: 4);
record!(p::SignedIn, session: 1, credential: 2);
record!(p::LoginMethods, passkey_enabled: 1, passkey_required: 2, local_ca_available: 3);
record!(p::PasswordCredentials, username: 1, password: 2);
record!(p::AccountView, user_id: 1, name: 2, email: 3, has_password: 4, passkeys: 5, status: 6, cluster_admin: 7);
record!(p::PasswordChange, current: 1, next: 2);
record!(p::AccountPasskey, id: 1, label: 2, created_at: 3, last_used_at: 4);
record!(p::RootProof, root_key: 1);
record!(p::RootAdmin, user_id: 1, name: 2, status: 3);
record!(p::NewAdmin, proof: 1, name: 2, password: 3);
record!(p::AdminRecovery, proof: 1, user_id: 2, password: 3);
union!(p::DeploymentChangesEntries, InstanceStatusWrapper: 1, DeploymentWrapper: 2);
record!(p::DeploymentChanges, entries: 1, instances: 2);
record!(p::DeletedFilter, limit: 1, space_id: 2, offset: 3);
record!(p::DeletedPage, total: 1, items: 2);
record!(p::VersionQuery, deployment_id: 1, selected_branch: 2);
union!(p::SourceVersionsSource, RepositoryVersions: 1, ImageVersions: 2);
record!(p::SourceVersions, source: 1);
record!(p::DeletedDeployment, last: 1, deleted: 2);
record!(p::RepositoryVersions, branches: 1, selected_branch: 2, commits: 3);
record!(p::ImageVersions, tags: 1);
record!(p::Enrollment, invite: 1, write: 2, certificate_request: 3, cluster_protocol_version: 4);
record!(p::CertificateRequest, certificate_request: 1, cluster_protocol_version: 2, software_version: 3);
record!(p::NodeCertificate, node_id: 1, node_name: 2, ca_certificate: 3, node_certificate: 4);
record!(p::UserLink, token: 1);
record!(p::LinkDetails, user_name: 1);
record!(p::NewCredentials, password: 1, register_passkey: 2);
record!(p::InviteAcceptance, link: 1, name: 2, credentials: 3);
record!(p::RecoveryRedemption, link: 1, credentials: 2);
union!(p::InvitationGrants, AuthzRules: 1, AuthzTemplateGrant: 2);
record!(p::Invitation, label: 1, max_uses: 2, expires_in_days: 3, grants: 4);
record!(p::CreatedLink, token: 1, id: 2, expires_at: 3);
record!(p::ArchiveCounts, chunks: 1, size_bytes: 2);
record!(p::ArchiveKind, local: 1, archived: 2, pending: 3, last_archived_at: 4);
record!(p::ArchiveSummary, enabled: 1, nodes: 2);
record!(p::Run, instance_id: 1, run: 2);
record!(p::Report, deployment: 1, node_id: 2, instance_ordinal: 3, run: 4, started_at: 5, stopped_at: 6, exit_code: 7, log_lines: 8, warnings: 9, status: 10, crash_reason: 11);
record!(p::WorkloadFilter, deployment_id: 1, node_id: 2, version: 3, instance_id: 4, run: 5, component: 6);
record!(p::TimeRange, start: 1, end: 2);
record!(p::LogQuery, scope: 1, time: 2, filters: 3, limit: 4, histogram_buckets: 5, include_raw: 6, newest_first: 7);
record!(p::LogResults, records: 1, stats: 2, histogram: 3, fields: 4, warnings: 5);
union!(p::MetricsQueryScope, WorkloadFilter: 1, Nodes: 2);
union!(p::MetricsQueryMode, Latest: 1, Range: 2);
record!(p::MetricsQuery, scope: 1, mode: 2, fields: 3);
record!(p::MetricSource, node_id: 1, instance: 2);
union!(p::MetricResultsData, Latest: 1, Range: 2);
record!(p::MetricResults, data: 1, warnings: 3);
record!(p::NodeArchive, node_id: 1, logs: 2, deployment_metrics: 3, node_metrics: 4);
enumeration!(p::NodeComponent, Agent, Net);
record!(p::Filter, field: 1, operator: 2, values: 3, text: 4);
record!(p::LogRecord, time: 1, level: 2, message: 3, fields: 4, raw: 5, version: 6, stream: 7, ordinal: 8, run: 9, node_id: 10, seq: 11);
record!(p::Stats, start: 1, end: 2, scanned: 3, matched: 4, sampled: 5, truncated: 6, took_ms: 7);
record!(p::Histogram, start: 1, bucket_ms: 2, counts_by_level: 3);
record!(p::FieldStats, name: 1, coverage: 2, distinct: 3, top: 4, other: 5);
record!(p::Nodes, node_id: 1);
record!(p::MetricsQueryLatest,);
record!(p::MetricsQueryRange, time: 1, step_ms: 2);
record!(p::MetricSourceInstance, deployment: 1, id: 2, ordinal: 3, run: 4);
record!(p::Sample, source: 1, time: 2, terminal: 3, counters: 4, gauges: 5, rates_per_second: 6);
record!(p::Volume, deployment_id: 1, node_id: 2, time: 3, size_bytes: 4, inodes: 5, walk_ms: 6);
record!(p::MetricResultsLatest, samples: 1, volumes: 2);
record!(p::Series, source: 1, field: 2, kind: 3, values: 4);
record!(p::MetricResultsRange, start: 1, step_ms: 2, buckets: 3, series: 4, scanned_rows: 5, took_ms: 6);
union!(p::GeneratePasswordSpace, SystemSpace: 1, NamedSpace: 2);
record!(p::GeneratePassword, key: 1, space: 2, directory_id: 3, length: 4, include_symbols: 5);
record!(p::CertificateQuery, secret: 1, hostname: 2);
record!(p::CertificateCheck, result: 1, not_after: 2);
record!(p::SecretsStatus, unlocked: 1, root_key_configured: 2, root_key_rotation_due: 3);
record!(p::SystemSpace,);
record!(p::NamedSpace, id: 1);
enumeration!(
    p::CertificateCheckResult,
    Ok,
    InvalidCertificateOrKey,
    HostnameNotCovered,
    Expired
);
union!(p::SourceCheckSource, Repository: 1, Image: 2);
record!(p::SourceCheck, source: 1);
record!(p::SourceFindings, checks: 1, branches: 2, versions: 3);
record!(p::Release, version: 1, binaries: 2);
record!(p::Repository, url: 1, branch: 2, commit: 3, flake_path: 4, list_branches: 5, list_commits: 6);
record!(p::Image, image: 1, list_tags: 2);
record!(p::Finding, field: 1, ok: 2, message: 3);
record!(p::Binary, architecture: 1, sha256: 2, reconciler_sha256: 3);
record!(p::CommittedHead, seq: 1);
record!(p::Credential, secret: 1);
record!(p::SessionInfo, kind: 1, session_id: 2, expires_at: 3, principal_id: 4);
record!(p::Follow, series: 1);
enumeration!(p::SessionKind, User, Agent, Instance);
record!(p::ChunkInventory, from_day: 1, to_day: 2, logs: 3, deployment_metrics: 4, node_metrics: 5);
record!(p::SyncCounts, created: 1, released: 2, conflicts: 3);
record!(p::ChunkRef, kind: 1, id: 2);
record!(p::WorkRequest, limit: 1, exclude: 2);
record!(p::UploadWork, uploads: 1, archived: 2);
enumeration!(p::ChunkRefKind, Log, DeploymentMetrics, NodeMetrics);
union!(p::UploadChunk, LogChunk: 1, DeploymentMetricsChunk: 2, NodeMetricsChunk: 3);
record!(p::Upload, chunk: 1, url: 2, headers: 3);
record!(p::NodeHello, software_version: 1, cluster_protocol_version: 2);
record!(p::NodeWelcome, cluster_protocol_version: 1, api: 2, opening: 3);
record!(p::StoreReset, repo: 1, requested_at: 2, version: 3);
record!(p::NetworkProgress, persisted_seq: 1, applied_seq: 2, reconciliation_error: 3);
record!(p::RepositoryCredential, token: 1, changed_at: 2);
record!(p::SecretValue, reference: 1, value: 2);
record!(p::PlainValue, reference: 1, value: 2);
record!(p::RuntimeInputRefs, secrets: 1, plain_values: 2);
record!(p::RuntimeInputValues, secrets: 1, plain_values: 2);
record!(p::RenewedCertificate, certificate_pem: 1, ca_pem: 2, not_after: 3);
record!(p::NodeReceipt, entity_ids: 1);
record!(p::AuthoredWrite, author_kind: 1, author: 2, session: 3, author_time: 4, mutations: 5, signature: 6);
record!(p::Empty,);
record!(p::Failure, reason: 1, detail: 2);
record!(p::Version, id: 1, label: 2, author: 3, time: 4);
record!(p::DeploymentVersion, deployment_id: 1, version: 2);
enumeration!(
    p::Reason,
    Invalid,
    Denied,
    Missing,
    Conflict,
    Expired,
    Unavailable
);
record!(projections::AssetView, asset: 1, sha256: 2, size_bytes: 3);
record!(projections::DeploymentCounts, total: 1, reconciling: 2, deleted: 3, pruned: 4, versions_total: 5, versions_reconciling: 6, versions_deleted: 7, versions_pruned: 8);
record!(projections::InstanceCounts, total: 1, reconciling: 2, finalised: 3, deleted: 4, pruned: 5);
record!(projections::NodeCounts, total: 1, reconciling: 2, evicted: 3, pruned: 4);
record!(projections::ValueCounts, total: 1, reconciling: 2, pruned: 3, versions_total: 4, versions_reconciling: 5, versions_pruned: 6);
record!(projections::ReconcilingEntityCounts, total: 1, reconciling: 2, pruned: 3);
record!(projections::CoreEntityCounts, total: 1, pruned: 2);
record!(projections::InstanceStatusCounts, total: 1, latest: 2, finalised: 3, deleted: 4, pruned: 5);
record!(projections::NodeStatusCounts, total: 1, latest: 2, pruned: 3);
record!(projections::ReportedEntityCounts, total: 1, pruned: 2);
union!(messages::Head, Request: 1, Result: 2, Refused: 3);
union!(messages::ResumeSession, Request: 1, Authenticated: 2, Refused: 3);
union!(messages::Logout, Request: 1, LoggedOut: 2, Refused: 3);
union!(messages::Subscribe, Request: 1, Subscribed: 2, Committed: 3, Stop: 4, Stopped: 5, Refused: 6);
union!(messages::PasskeyLogin, Begin: 1, Challenge: 2, Proof: 3, Authenticated: 4, Refused: 5);
union!(messages::DeploymentHistory, Request: 1, Result: 2, Refused: 3);
union!(messages::AuthMethods, Request: 1, Result: 2, Refused: 3);
union!(messages::PasswordLogin, Request: 1, Authenticated: 2, Refused: 3);
union!(messages::RevokeSession, Request: 1, Result: 2, Refused: 3);
union!(messages::Account, Request: 1, Result: 2, Refused: 3);
union!(messages::RenameAccount, Request: 1, Result: 2, Refused: 3);
union!(messages::ChangePassword, Request: 1, Result: 2, Refused: 3);
union!(messages::PasskeyRegister, Begin: 1, Challenge: 2, Proof: 3, Registered: 4, Refused: 5);
union!(messages::DeletePasskey, Request: 1, Result: 2, Refused: 3);
union!(messages::RootAdmins, Request: 1, Result: 2, Refused: 3);
union!(messages::CreateRootAdmin, Request: 1, Authenticated: 2, Refused: 3);
union!(messages::RecoverRootAdmin, Request: 1, Authenticated: 2, Refused: 3);
union!(messages::RotateRootKey, Request: 1, Result: 2, Refused: 3);
union!(messages::LinkInfo, Request: 1, Result: 2, Refused: 3);
union!(messages::AcceptInvite, Begin: 1, Challenge: 2, Proof: 3, PendingApproval: 4, Refused: 5);
union!(messages::RedeemRecovery, Begin: 1, Challenge: 2, Proof: 3, PendingApproval: 4, Refused: 5);
union!(messages::CreateInvite, Request: 1, Result: 2, Refused: 3);
union!(messages::CreateRecovery, Request: 1, Result: 2, Refused: 3);
union!(messages::RequestAgentSession, Request: 1, Result: 2, Refused: 3);
union!(messages::CollectAgentSession, Request: 1, Result: 2, Refused: 3);
union!(messages::CreateAgentSession, Request: 1, Result: 2, Refused: 3);
union!(messages::RevokeAgentSession, Request: 1, Result: 2, Refused: 3);
union!(messages::EntityWrites, Request: 1, Written: 2, Refused: 3);
union!(messages::StateSnapshot, Request: 1, Result: 2, Refused: 3);
union!(messages::SubscribeState, Request: 1, Sidecars: 2, Snapshot: 3, Update: 4, Stopped: 5, Refused: 6, Stop: 7);
union!(messages::RecentlyDeleted, Request: 1, Result: 2, Refused: 3);
union!(messages::DeploymentVersions, Request: 1, Result: 2, Refused: 3);
union!(messages::ResetNixStore, Request: 1, Result: 2, Refused: 3);
union!(messages::ValidateRepository, Request: 1, Result: 2, Refused: 3);
union!(messages::Releases, Request: 1, Result: 2, Refused: 3);
union!(messages::ArchiveStatus, Request: 1, Result: 2, Refused: 3);
union!(messages::DeploymentLogs, Request: 1, Result: 2, Refused: 3);
union!(messages::RunReport, Request: 1, Result: 2, Refused: 3);
union!(messages::PrepareOutput, Request: 1, Chunk: 2, Finished: 3, Failed: 4);
union!(messages::Metrics, Request: 1, Result: 2, Refused: 3);
union!(messages::DownloadAsset, Request: 1, Ready: 2, Finished: 3, Failed: 4);
union!(messages::UploadAsset, Begin: 1, Ready: 2, Stored: 5, Refused: 6);
union!(messages::GenerateSecret, Request: 1, Result: 2, Refused: 3);
union!(messages::RevealSecret, Request: 1, Result: 2, Refused: 3);
union!(messages::CheckCertificate, Request: 1, Result: 2, Refused: 3);
union!(messages::UnlockSecrets, Request: 1, Result: 2, Refused: 3);
union!(messages::ClusterCaFingerprint, Request: 1, Result: 2, Refused: 3);
union!(messages::EnrollmentRequest, Request: 1, Written: 2, Refused: 3);
union!(messages::EnrollmentStatus, Request: 1, Unknown: 2, Pending: 3, Rejected: 4, Accepted: 5, Refused: 6);
union!(messages::DeploymentMove, Request: 1, Written: 2, Refused: 3);
union!(messages::PlainValueMove, Request: 1, Written: 2, Refused: 3);
union!(messages::AssetMove, Request: 1, Written: 2, Refused: 3);
union!(messages::SecretValue, Request: 1, Written: 2, Refused: 3);
union!(messages::SecretPlacement, Request: 1, Written: 2, Refused: 3);
union!(messages::SecretMove, Request: 1, Written: 2, Refused: 3);
union!(messages::ViewedUpdates, Request: 1, Written: 2, Refused: 3);
union!(messages::UserApproval, Request: 1, Written: 2, Refused: 3);
union!(messages::GithubCredentials, Request: 1, Result: 2, Refused: 3);
union!(messages::Asset, Request: 1, Ready: 2, Finished: 3, Failed: 4);
union!(messages::RuntimeInputs, Request: 1, Result: 2, Refused: 3);
union!(messages::RenewCertificate, Request: 1, Result: 2, Refused: 3);
union!(messages::ChunksSync, Request: 1, Result: 2, Refused: 3);
union!(messages::ChunksUploadWork, Request: 1, Result: 2, Refused: 3);
union!(messages::ChunksUploaded, Request: 1, Result: 2, Refused: 3);
union!(messages::Connect, Hello: 1, Welcome: 2, Resets: 3, Evicted: 4, Closed: 5, Refused: 6);
union!(messages::FollowProjection, Request: 1, Snapshot: 2, Update: 3, Stopped: 4, Refused: 5, Stop: 6);
union!(messages::InstanceStatuses, Request: 1, Written: 2, Refused: 3);
union!(messages::NetworkStatus, Request: 1, Result: 2, Refused: 3);
union!(messages::QueryLogs, Request: 1, Result: 2, Refused: 3);
union!(messages::QueryMetrics, Request: 1, Result: 2, Refused: 3);
union!(messages::ClusterPrepareOutput, Request: 1, Chunk: 2, Finished: 3, Failed: 4);
union!(messages::AcmeAttemptFailure, Request: 1, Written: 2, Refused: 3);
union!(messages::AcmeAttemptReport, Request: 1, Written: 2, Refused: 3);
union!(messages::AcmeAttemptCertificate, Request: 1, Written: 2, Refused: 3);
union!(messages::NodeReport, Request: 1, Written: 2, Refused: 3);
union!(messages::NodeStatus, Request: 1, Written: 2, Refused: 3);
union!(messages::InstanceSession, Request: 1, Written: 2, Refused: 3);
