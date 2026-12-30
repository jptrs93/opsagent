// @generated from datamodel by protocol/generate.py. Do not edit.
use super::*;
use crate::{
    projections,
    protocols::{self as p, messages},
    wire,
};
record!(block::Mutation, header: 1, body: 2);
record!(block::MutationHeader, entity_type: 1, kind: 2, entity_id: 3, version: 4, source_id: 5);
enumeration!(block::MutationKind, Create, Update, Delete, Clone);
record!(block::MutationBody, payload: 1);
record!(wire::ViewerMessage, heartbeat: 1, block_seq: 2, block: 3, backup_status: 4, ingress_diagnostics: 5, secrets_status: 6, node_access: 7);
record!(wire::BlockFrame, block: 1, core: 2, reported: 3, log_size_bytes: 4);
record!(wire::CoreFrame, changes: 1);
record!(wire::ReportedFrame, changes: 1);
record!(wire::CoreStateChange, path: 1, removed: 2, leaf: 3);
record!(wire::ReportedStateChange, path: 1, removed: 2, leaf: 3);
union!(wire::CoreStateLeafValue, SystemConfigWrapper: 1, NodeWrapper: 2, NetworkPolicyWrapper: 3, DomainAllocationWrapper: 4, NodeAccessPolicyWrapper: 5, ClusterGrantTemplateWrapper: 6, ClusterGrantWrapper: 7, NixStoreGenerationWrapper: 8, AcmeIssuanceAttemptWrapper: 9, SpaceWrapper: 10, OptionalDeploymentWrapper: 11, InstanceWrapper: 12, SecretWrapper: 13, PlainValueWrapper: 14, VaultDirectoryWrapper: 15, AssetDirectoryWrapper: 16, UserWrapper: 17, AgentSessionWrapper: 18, UserSessionWrapper: 19, U64: 20, String: 21, UserInviteWrapper: 22, UserRecoveryWrapper: 23, ListDescriptor: 24, CoreEntityCounts: 25, DeploymentCounts: 26, InstanceCounts: 27, NodeCounts: 28, ValueCounts: 29, ReconcilingEntityCounts: 30, NodeInviteWrapper: 31, NodeProfileWrapper: 32, SpaceServiceAccountWrapper: 33, AgentSessionInviteWrapper: 34, AssetViewWrapper: 35, IngressWrapper: 36, SpaceGrantTemplateWrapper: 37, SpaceGrantWrapper: 38, SourceWrapper: 39, ClusterServiceAccountWrapper: 40, SecretPlacementWrapper: 41, PlainValuePlacementWrapper: 42, AssetPlacementWrapper: 43, UserProfileWrapper: 44);
record!(wire::CoreStateLeaf, value: 1);
union!(wire::ReportedStateLeafValue, InstanceStatus: 1, NodeObservedStatus: 2, U64: 3, ListDescriptor: 4, ReportedEntityCounts: 5, InstanceStatusCounts: 6, NodeStatusCounts: 7, NodeReportedStatus: 8);
record!(wire::ReportedStateLeaf, value: 1);
record!(wire::ListDescriptor, count: 1);
record!(wire::BackupStatus, configured: 1, running: 2, in_sync: 3, last_sync_at: 4, error: 5, asset_pending: 6, asset_target_s3: 7, asset_error: 8, asset_keep_local: 9, db_size_bytes: 10, local_block_seq: 11, remote_block_seq: 12, format: 13, other_formats: 14, files: 15, last_compaction_at: 16);
record!(wire::IngressDiagnostic, deployment_id: 1, message: 2);
record!(wire::IngressDiagnosticList, items: 1);
record!(wire::SecretsStatus, unlocked: 1, guard_version: 5);
record!(wire::NodeAccess, node_id: 1, run_deployment_spaces: 2, leader: 3, standby: 4, principal_id: 5);
record!(wire::NodeAccessList, items: 1);
record!(wire::ControlSequence, checkpoint: 1, first: 2, writes: 3);
record!(wire::CheckpointPin, control_seq: 1, digest: 2);
record!(wire::ClusterConnectivity, public: 1, member: 2);
record!(wire::MemberEndpoint, address: 1, principal_id: 2);
record!(wire::CoreStreamFrame, block_seq: 1, epoch: 2, events: 3, core_head: 4, reported_head_hash: 5, signature: 6, time: 7, write_seq: 8);
record!(wire::CoreEvent, header: 1, mutations: 2, signature: 3, write_seq: 4);
record!(wire::CoreMutation, header: 1, unredacted: 3, commitments: 4);
record!(wire::InstanceSessionRequest, secret_sha256: 1, signing_public_key: 2);
record!(wire::ApiEndpoint, scheme: 1, host: 2, port: 3, ca_pem: 4);
record!(wire::InstanceSessionGranted, session_id: 1, renew_after_seconds: 2, api_origin: 3, api_ca_pem: 4, tenant: 5, service_account: 6);
record!(wire::ProjectionFrame, block_seq: 1, snapshot: 2, entries: 3, control: 4);
record!(wire::ProjectionPath, elements: 1);
record!(wire::ProjectionEntry, path: 1, removed: 2, node: 3);
enumeration!(wire::ProjectionNodeKind, Leaf, Branch);
record!(wire::WriteStreamOpening, status_watermarks: 1, node_status_version: 2);
record!(wire::StatusBatch, statuses: 1);
record!(wire::StatusWatermark, instance_id: 1, version: 2);
record!(wire::StatusVersion, version: 1, status: 2);
enumeration!(
    wire::SystemOperation,
    BootstrapAccess,
    ScheduleInstances,
    ObserveNode,
    ReconcileCertificates,
    ConsumeNodeInvite,
    ConsumeUserInvite,
    ConsumeAgentInvite,
    EndSessions,
    BootstrapCluster,
    ReconcileChunks,
    ArchiveChunks,
    RegisterAssetContent,
    AttachAssetContent,
    ProvisionSettings,
    PrepareCustody,
    AcquireCustody,
    Prune,
    SetManagedRetention,
    ApplyControl,
    RevokePasskeys,
    ApproveAgentSession,
    ActivateAgentSession,
    EstablishGuardKey,
    RewrapGuardKey
);
union!(wire::OperationErrorRejection, Malformed: 1, RuleRejection: 2, AccessRejection: 3, Stale: 4, LawViolations: 5, Busy: 6);
record!(wire::OperationError, rejection: 1);
record!(wire::Busy,);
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
    ValueType,
    TooManyMutations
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
    NodeRelease,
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
    InstanceSessionShape,
    InstanceSessionAccount,
    AgentSessionRequestShape,
    AgentSessionRequestForm,
    AgentSessionRequestInviteClosed,
    AgentSessionRequestPending
);
record!(wire::EntityRef, entity_type: 1, entity_id: 2);
union!(wire::AccessRejectionItemPermission, AuthzDeploymentPermission: 1, AuthzSecretPermission: 2, AuthzPlainValuePermission: 3, AuthzAssetPermission: 4, AuthzNetworkPolicyPermission: 5, AuthzServiceAccountPermission: 6, AuthzNodePermission: 7, AuthzSpacePermission: 8, AuthzNodeAccessPolicyPermission: 9, AuthzDomainAllocationPermission: 10, AuthzClusterPermission: 11, AuthzUserPermission: 12, AuthzClusterAccessPermission: 13, AuthzCustodyPermission: 14, AuthzSpaceAccessPermission: 15, AuthzClusterCustodyPermission: 16, AuthzClusterSourcePermission: 17, AuthzSpaceSourcePermission: 18, AuthzSourcePermission: 19, AuthzSpaceAdministrationPermission: 20, AuthzClusterServiceAccountPermission: 21);
record!(wire::AccessRejectionItem, mutation: 1, paths: 2, permission: 3);
record!(wire::MutationViolations, violations: 1);
record!(p::AgentAccessIntent, invite: 1, signing_key: 2, author_time: 3, nonce: 4, key_id: 5);
record!(p::AgentAccessRequest, intent: 1, signature: 2);
record!(p::AgentCollection, pickup_secret: 1, activation: 2);
record!(p::AgentRequest, pickup_secret: 1, approval_code: 2, status: 3, expires_at: 4, credential: 5);
record!(p::AgentPickup, status: 1, pending_key: 3, issued_at: 4, cluster: 7);
record!(p::TransferTicket, token: 1, size_bytes: 2);
record!(p::StoredContent, sha256: 1, size_bytes: 2, content_id: 3, expires_at: 4);
record!(p::PasskeyOptions, challenge: 1, relying_party_id: 2, require_user_verification: 3);
record!(p::RegistrationOptions, options: 1, relying_party_name: 2, user_handle: 3, user_name: 4, display_name: 5, algorithms: 6, excluded_credential_ids: 7, require_resident_key: 8);
record!(p::PasskeyAssertion, credential_id: 1, client_data_json: 2, authenticator_data: 3, signature: 4, user_handle: 5);
record!(p::SignedIn, session: 1, credential: 2);
record!(p::AdminContext, tenant: 1, signing: 2, relying_party_id: 4, issued_at: 5, control_seq: 6, control_head: 7, signers: 8);
record!(p::LoginMethods, passkey_enabled: 1, local_ca_available: 3, admin: 4);
record!(p::KeyChallenge, tenant: 1, challenge: 2);
record!(p::KeyAssertion, username: 1, public_key: 2, signature: 3);
record!(p::SigningContext, tenant: 1, nonce: 2, relying_party_id: 3, credentials: 4, signing_keys: 5, issued_at: 6, agent_keys: 7, pending_keys: 8, user_handle: 11, write_trust: 12, signing_key_times: 13, agent_key_times: 14, authorisation: 15, anchor: 16);
record!(p::AuthorisationAnchor, core_history: 1, retained: 2, directory: 3, block_seq: 4);
record!(p::AccountView, user_id: 1, name: 2, email: 3, passkeys: 5, status: 6, cluster_admin: 7, signing: 8);
record!(p::AuthorisationHead, scope: 1, seq: 2, history: 3, state: 4);
record!(p::AccountPasskey, id: 1, label: 2, created_at: 3, last_used_at: 4);
record!(p::ControlPosition, control_seq: 1, control_head: 2);
record!(p::ControlQuery, checkpoint: 1, after: 2);
record!(p::ClusterBootstrap, control: 1, connectivity: 2, more: 3, publication: 4);
record!(p::RecoveryInventory, control: 1, head: 2, seal_signature: 3, suite: 4, keys: 5, guard_keys: 6, coverage: 7, work: 8, cluster_authorisation: 9, anchor: 10);
record!(p::RootSignerAnswer, signer_id: 1, signature: 2, checkpoint: 3);
record!(p::RootAdmin, user_id: 1, name: 2, status: 3, user: 4, user_version: 5, credentials: 6);
record!(p::RecoveryCoverage, custody: 1, guard: 2, keys: 3, guard_keys: 4);
union!(p::KeyWorkMaterial, CustodialKeyId: 1, GuardKeyId: 2, CustodianPairId: 3);
record!(p::KeyWork, kind: 1, principal_id: 2, material: 3);
record!(p::ControlStatusReport, control_seq: 1, control_head: 2, state: 3, coverage: 4, work: 5);
record!(p::ControlSubmission, control_seq: 1, write: 2, nodes: 3);
record!(p::CustodyRestoreRequest, control_head: 1, principal_id: 2, transfers: 3, nonce: 4, signer_id: 5, signature: 6);
record!(p::CustodyRestoreStatus, waiting: 1, missing: 2);
record!(p::RecoveryCopiesRequest, proof: 1, recipient: 2, keys: 3, guard_keys: 4);
record!(p::RecoveryCopyList, keys: 1, guard_keys: 2);
record!(p::PublicationPosition, id: 1, version: 2);
record!(p::KeyCoverage, key_id: 1, copies: 2, current: 3);
record!(p::GuardCoverage, guard_key_id: 1, copies: 2, current: 3);
enumeration!(
    p::KeyWorkKind,
    Acquire,
    ProvisionStandby,
    RewrapCustody,
    RewrapGuard,
    NeedsOperator
);
record!(p::CustodyAnswer, join_id: 1, transfer: 2);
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
record!(p::Enrollment, write: 2, certificate_request: 3, cluster_protocol_version: 4);
record!(p::CertificateRequest, certificate_request: 1, cluster_protocol_version: 2, software_version: 3, checkpoint: 4);
record!(p::EnrollmentAccepted, node_id: 1, control: 2, node_name: 3, connectivity: 4);
record!(p::LinkDetails, user_name: 1);
record!(p::Invitation, label: 1, max_uses: 2, expires_in_days: 3, grants: 4);
record!(p::CreatedLink, token: 1, id: 2, expires_at: 3);
union!(p::CopyKey, Invite: 1, Recovery: 2, Node: 3, Agent: 4);
record!(p::RedemptionContext, tenant: 1, copy_key: 2, issued_at: 3, relying_party_id: 4, recovery: 5);
record!(p::SignedLinkCheck, operation_id: 1, proof: 2, key_id: 3);
record!(p::RecoveryPlan, record: 1, user_version: 2, user: 3, credentials: 4, name: 5);
record!(p::ArchiveCounts, chunks: 1, size_bytes: 2);
record!(p::ArchiveKind, local: 1, archived: 2, pending: 3, last_archived_at: 4);
record!(p::ArchiveSummary, enabled: 1, nodes: 2);
record!(p::Run, instance_id: 1, run: 2);
record!(p::Report, deployment: 1, node_id: 2, instance_ordinal: 3, run: 4, started_at: 5, stopped_at: 6, exit_code: 7, log_lines: 8, warnings: 9, status: 10, crash_reason: 11);
record!(p::WorkloadFilter, deployment_id: 1, node_id: 2, version: 3, instance_id: 4, run: 5, component: 6);
record!(p::TimeRange, start: 1, end: 2);
record!(p::LogQuery, scope: 1, time: 2, filters: 3, limit: 4, histogram_buckets: 5, include_raw: 6, newest_first: 7, accept_compression: 8);
enumeration!(p::Compression, Gzip);
record!(p::CompressedPayload, algorithm: 1, uncompressed_size: 2, data: 3);
record!(p::LogResults, records: 1, stats: 2, histogram: 3, fields: 4, warnings: 5);
union!(p::MetricsQueryScope, WorkloadFilter: 1, Nodes: 2);
union!(p::MetricsQueryMode, Latest: 1, Range: 2);
record!(p::MetricsQuery, scope: 1, mode: 2, fields: 3);
record!(p::MetricSource, node_id: 1, instance: 2);
union!(p::MetricResultsData, Latest: 1, Range: 2);
record!(p::MetricResults, data: 1, warnings: 2);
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
record!(p::CustodyKeyContext, cluster: 1, suite: 2, key: 3);
record!(p::DataKeyWrap, point: 1, ciphertext: 2, challenge: 3, response: 4, second: 5, origin: 6);
record!(p::CustodialWriteParts, custody: 1, encrypted_value: 2, wrap: 3);
record!(p::SecretWrite, write: 1, parts: 2);
record!(p::ReleaseContext, cluster: 1, requester: 2, requester_id: 3, reference: 4, expires_at: 6, observed_block: 7, purpose: 8, control_head: 9, instance_id: 10);
record!(p::ReleaseRecipient, public_key: 1);
record!(p::ReleaseRequest, context: 1, recipient: 2, signature: 3);
record!(p::ReleaseContribution, request_hash: 1, source: 2, role: 3, ephemeral: 4, ciphertext: 5, verification: 6, author: 7, signature: 8);
record!(p::ReleasedValue, content: 1);
union!(p::GeneratePasswordSpace, SystemSpace: 1, NamedSpace: 2);
record!(p::GeneratePassword, key: 1, space: 2, directory_id: 3, length: 4, include_symbols: 5);
record!(p::CertificateQuery, secret: 1, hostname: 2);
record!(p::CertificateCheck, result: 1, not_after: 2);
record!(p::CustodialKeyRequest, scope: 1);
enumeration!(
    p::Requester,
    InstanceSession,
    Node,
    UserSigningKey,
    AgentSigningKey
);
enumeration!(p::ReleasePurpose, SessionReveal, RuntimeInput, SourceFetch);
enumeration!(p::ShareRole, Leader, Custodian);
record!(p::CustodialRelease, parts: 1, leader: 2, custodian: 3);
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
record!(p::SourceCheck, source: 1, space_id: 2, definition: 3);
record!(p::SourceFindings, checks: 1, branches: 2, versions: 3);
record!(p::Release, version: 1, binaries: 2);
record!(p::Repository, url: 1, branch: 2, commit: 3, flake_path: 4, list_branches: 5, list_commits: 6);
record!(p::Image, image: 1, list_tags: 2);
record!(p::Finding, field: 1, ok: 2, message: 3);
record!(p::Binary, architecture: 1, sha256: 2, reconciler_sha256: 3);
record!(p::CommittedHead, seq: 1);
record!(p::Credential, secret: 1);
record!(p::SessionInfo, kind: 1, session_id: 2, expires_at: 3, principal_id: 4, cluster: 5, write_trust: 6, observed_block: 7);
record!(p::Follow, series: 1);
enumeration!(p::SessionKind, User, Agent, Instance, ClusterInstance);
record!(p::ChunkInventory, from_day: 1, to_day: 2, logs: 3, deployment_metrics: 4, node_metrics: 5);
record!(p::SyncCounts, created: 1, released: 2, conflicts: 3);
record!(p::ChunkRef, kind: 1, id: 2);
record!(p::WorkRequest, limit: 1, exclude: 2);
record!(p::UploadWork, uploads: 1, archived: 2);
enumeration!(p::ChunkRefKind, Log, DeploymentMetrics, NodeMetrics);
union!(p::UploadChunk, LogChunk: 1, DeploymentMetricsChunk: 2, NodeMetricsChunk: 3);
record!(p::Upload, chunk: 1, url: 2, headers: 3);
record!(p::MemberHello, cluster_protocol_version: 1, control: 2);
record!(p::SubscriptionRequest, software_version: 1, core_through: 3, full_through: 4, entities: 5, checkpoint: 6, delegated: 7);
record!(p::DistributionRequest, cluster_protocol_version: 1, control_head: 2, minimum_block: 3);
record!(p::SubscriptionOpening, api: 2, opening: 3, mode: 4, head: 5);
record!(p::StoreReset, repo: 1, requested_at: 2, version: 3);
record!(p::NetworkProgress, persisted_seq: 1, applied_seq: 2, reconciliation_error: 3);
record!(p::ReplayBatch, first: 1, through: 2, format: 3, data: 4);
record!(p::EntityEntry, entity_type: 1, entity_id: 2, version: 3, payload: 4);
record!(p::EntityFrame, block_seq: 1, entries: 2);
record!(p::EntityUpdate, entities: 1, core: 2);
union!(p::KeyRequestMaterial, ScopeShare: 1, GuardKeyId: 2, CustodianPairId: 3, LeaderScopeKey: 4);
record!(p::KeyRequest, control_head: 1, principal_id: 2, material: 3, standby_assignment_id: 4, recipient: 5, signature: 6);
union!(p::CustodySourceHolder, CustodyEntitlementId: 1, CustodianPairId: 2, LeaderAndStandbys: 3);
record!(p::CustodySource, holder: 1);
record!(p::KeyTransfer, request_hash: 1, sender: 2, encapsulation: 3, ciphertext: 4, signature: 5);
record!(p::AcquireRequest, request: 1, offset_seed: 2);
record!(p::ShareProof, point: 1, proof: 2);
record!(p::JoinOffer, custody: 1, principal_id: 2, join_id: 3, leader: 4, transfer: 5);
record!(p::JoinConfirmation, join_id: 1, custodian: 2);
record!(p::MintConfirmation, write: 1, recovery: 2);
record!(p::TransferRequest, custody: 1, source: 2, request: 3, join_id: 4);
record!(p::CustodyTransfer, transfer: 1, mask: 2);
record!(p::ContributionRequest, request: 1, source: 2, parts: 3);
record!(p::RewrapRequest, custody: 1, recipient: 2, pair: 3);
record!(p::CoreCursor, block_seq: 1, control_head: 2);
enumeration!(p::SubscriptionMode, Projection, Core, Full, Entities);
enumeration!(p::BatchFormat, Plain);
record!(p::ScopeShare, entitlement_id: 1, key_id: 2);
record!(p::LeaderScopeKey, key_id: 1);
record!(p::RewrapPair, pair_id: 1, wrapped_leader_share: 2);
record!(p::ControlProposal, control_seq: 1, changes: 2, resume_signature: 3);
record!(p::InputRequest, refs: 1, requests: 2);
union!(p::InputReleaseReleased, LocalInput: 1, CustodialRelease: 2);
record!(p::InputRelease, context: 1, released: 2, certificate_chain: 3);
record!(p::LocalInput, parts: 1, leader: 2, source: 3);
record!(p::InputReleases, secrets: 1, plain_values: 2);
record!(p::SecretValue, reference: 1, value: 2, certificate_chain: 3);
record!(p::PlainValue, reference: 1, value: 2);
record!(p::RuntimeInputRefs, secrets: 1, plain_values: 2);
record!(p::RuntimeInputValues, secrets: 1, plain_values: 2);
record!(p::NodeReceipt, entity_ids: 1);
record!(p::CertificateWrite, write: 1, parts: 2);
record!(p::ProposedWrite, header: 1, mutations: 2, signature: 3, signing_context_hint: 4);
record!(p::ProposalHeader, author_kind: 1, author: 2, session: 3, author_time: 4, operation_id: 5, nonce: 6);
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
    Unavailable,
    Busy,
    Stale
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
union!(messages::RevokeSession, Request: 1, Written: 2, Refused: 3);
union!(messages::Account, Request: 1, Result: 2, Refused: 3);
union!(messages::RootAdmins, Begin: 1, Challenge: 2, Proof: 3, Result: 4, Refused: 5);
union!(messages::RecoverRootAdmin, Request: 1, Result: 2, Refused: 3);
union!(messages::RequestAgentSession, Request: 1, Result: 2, Refused: 3);
union!(messages::CollectAgentSession, Request: 1, Result: 2, Refused: 3);
union!(messages::RevokeAgentSession, Request: 1, Written: 2, Refused: 3);
union!(messages::EntityWrites, Request: 1, Written: 2, Refused: 3);
union!(messages::StateSnapshot, Request: 1, Result: 2, Refused: 3);
union!(messages::SubscribeState, Request: 1, Sidecars: 2, Snapshot: 3, Update: 4, Stopped: 5, Refused: 6, Stop: 7);
union!(messages::RecentlyDeleted, Request: 1, Result: 2, Refused: 3);
union!(messages::DeploymentVersions, Request: 1, Result: 2, Refused: 3);
union!(messages::ResetNixStore, Request: 1, Result: 2, Refused: 3);
union!(messages::ValidateRepository, Request: 1, Result: 2, Refused: 3);
union!(messages::Releases, Request: 1, Result: 2, Refused: 3);
union!(messages::ArchiveStatus, Request: 1, Result: 2, Refused: 3);
union!(messages::DeploymentLogs, Request: 1, Result: 2, Refused: 3, CompressedResult: 4);
union!(messages::RunReport, Request: 1, Result: 2, Refused: 3);
union!(messages::PrepareOutput, Request: 1, Chunk: 2, Finished: 3, Failed: 4);
union!(messages::Metrics, Request: 1, Result: 2, Refused: 3);
union!(messages::DownloadAsset, Request: 1, Ready: 2, Finished: 3, Failed: 4);
union!(messages::UploadAsset, Begin: 1, Ready: 2, Stored: 3, Refused: 4);
union!(messages::RevealSecret, Request: 1, Result: 2, Refused: 3);
union!(messages::CheckCertificate, Request: 1, Result: 2, Refused: 3);
union!(messages::EnrollmentRequest, Request: 1, Written: 2, Refused: 3);
union!(messages::EnrollmentStatus, Request: 1, Unknown: 2, Pending: 3, Rejected: 4, Accepted: 5, Refused: 6);
union!(messages::DeploymentMove, Request: 1, Written: 2, Refused: 3);
union!(messages::PlainValueMove, Request: 1, Written: 2, Refused: 3);
union!(messages::AssetMove, Request: 1, Written: 2, Refused: 3);
union!(messages::SecretValue, Request: 1, Written: 2, Refused: 3);
union!(messages::SecretMove, Request: 1, Written: 2, Refused: 3);
union!(messages::UserApproval, Request: 1, Written: 2, Refused: 3);
union!(messages::CustodialKey, Request: 1, Result: 2, Refused: 3);
union!(messages::EnableWrites, Request: 1, Written: 2, Refused: 3);
union!(messages::RevokeUserSigningKey, Request: 1, Written: 2, Refused: 3);
union!(messages::RevokeUserKey, Request: 1, Written: 2, Refused: 3);
union!(messages::RegisterUserKey, Request: 1, Written: 2, Refused: 3);
union!(messages::AdmitAdmin, Request: 1, Result: 2, Refused: 3);
union!(messages::CheckSignedLink, Request: 1, Result: 2, Refused: 3);
union!(messages::CreateSignedLink, Request: 1, Result: 2, Refused: 3);
union!(messages::SubmitSignedLink, Request: 1, Result: 2, Refused: 3);
union!(messages::RegisterLinkKey, Request: 1, Result: 2, Refused: 3);
union!(messages::ApproveAgentKey, Request: 1, Written: 2, Refused: 3);
union!(messages::RevokeAgentSigningKey, Request: 1, Written: 2, Refused: 3);
union!(messages::RevokeLink, Request: 1, Written: 2, Refused: 3);
union!(messages::KeyLogin, Begin: 1, Challenge: 2, Proof: 3, Authenticated: 4, Refused: 5);
union!(messages::RootRecovery, Begin: 1, Challenge: 2, Proof: 3, Result: 4, Refused: 5);
union!(messages::RotateCustodialKeys, Request: 1, Written: 2, Refused: 3);
union!(messages::RestoreCustody, Request: 1, Result: 2, Refused: 3);
union!(messages::SubmitControl, Request: 1, Result: 2, Refused: 3);
union!(messages::RotateGuardKey, Request: 1, Written: 2, Refused: 3);
union!(messages::RecoveryCopies, Begin: 1, Challenge: 2, Proof: 3, Result: 4, Refused: 5);
union!(messages::RewrapRecovery, Request: 1, Result: 2, Refused: 3);
union!(messages::RetireRecoveryCopies, Request: 1, Result: 2, Refused: 3);
union!(messages::ControlStatus, Request: 1, Result: 2, Refused: 3);
union!(messages::ReadControl, Request: 1, Result: 2, Refused: 3);
union!(messages::Asset, Request: 1, Ready: 2, Finished: 3, Failed: 4);
union!(messages::RuntimeInputs, Request: 1, Result: 2, Refused: 3);
union!(messages::ChunksSync, Request: 1, Result: 2, Refused: 3);
union!(messages::ChunksUploadWork, Request: 1, Result: 2, Refused: 3);
union!(messages::ChunksUploaded, Request: 1, Result: 2, Refused: 3);
union!(messages::Connect, Hello: 1, Welcome: 2, Refused: 3);
union!(messages::InstanceStatuses, Request: 1, Written: 2, Refused: 3);
union!(messages::NetworkStatus, Request: 1, Result: 2, Refused: 3);
union!(messages::QueryLogs, Request: 1, Result: 2, Refused: 3, CompressedResult: 4);
union!(messages::QueryMetrics, Request: 1, Result: 2, Refused: 3);
union!(messages::ClusterPrepareOutput, Request: 1, Chunk: 2, Finished: 3, Failed: 4);
union!(messages::AcmeAttemptFailure, Request: 1, Written: 2, Refused: 3);
union!(messages::AcmeAttemptReport, Request: 1, Written: 2, Refused: 3);
union!(messages::AcmeAttemptCertificate, Request: 1, Written: 2, Refused: 3);
union!(messages::NodeReport, Request: 1, Written: 2, Refused: 3);
union!(messages::NodeStatus, Request: 1, Written: 2, Refused: 3);
union!(messages::InstanceSession, Request: 1, Written: 2, Refused: 3);
union!(messages::AcquireCustody, Request: 1, Mint: 2, Join: 3, RetryAfter: 4, ConfirmMint: 5, Acquired: 6, Refused: 7, ConfirmJoin: 8);
union!(messages::TransferCustody, Request: 1, Result: 2, Refused: 3);
union!(messages::Contribute, Request: 1, Result: 2, Refused: 3);
union!(messages::IngressKey, Request: 1, Result: 2, Refused: 3);
union!(messages::AcquirePrimaryMaterial, Request: 1, Material: 2, RetryAfter: 6, Refused: 7);
union!(messages::RewrapCustody, Request: 1, Write: 2, Declined: 3, Written: 4, Refused: 5);
union!(messages::ReportInventory, Request: 1, Written: 2, Refused: 3);
union!(messages::ClusterSubscribe, Hello: 1, Welcome: 2, Resets: 3, Evicted: 4, Closed: 5, Refused: 6, Replay: 7, Snapshot: 8, Update: 9, CaughtUp: 10, Full: 11, Rebase: 12, EntitySnapshot: 13, EntityUpdate: 14, Connectivity: 15, Core: 16);
union!(messages::PublishConnectivity, Request: 1, Written: 2, Refused: 3);
union!(messages::Distribute, Request: 1, Snapshot: 2, Update: 3, Alive: 4, Closed: 5);
union!(messages::SourceCredential, Request: 1, Result: 2, Refused: 3);
