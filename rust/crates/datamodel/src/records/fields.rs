//! Field numbers from datamodel/model.root. Keep these in tag order.
use super::*;

record!(
    core::AcmeIssuanceAttempt,
    id: 1,
    hostname: 2,
    attempt: 3,
    method: 4,
    initiator: 5,
    answering_nodes: 6,
    state: 7,
    challenge: 8,
    certificate: 9,
    failure: 10,
    ready_reports: 11
);
enumeration!(
    core::AcmeIssuanceState,
    Requested,
    ChallengePosted,
    ChallengeReady,
    Issued,
    Failed
);
record!(core::AcmeChallengeAnswer, token: 1, key_authorization: 2);
record!(core::AcmeIssuedCertificate, secret: 1, not_after: 2, not_before: 3);
record!(core::AcmeIssuanceFailure, reason: 1, retry_after: 2);
record!(core::AcmeChallengeReadyReport, node: 1, time: 2);
record!(
    core::AgentSession,
    id: 1,
    session_id: 2,
    user_id: 3,
    status: 4,
    approved_at: 5,
    requesting_address: 6,
    approval_code: 7,
    token: 8,
    invite: 9
);
enumeration!(
    core::AgentSessionStatus,
    Pending,
    Approved,
    Rejected,
    Revoked
);
record!(core::AgentToken, hash: 1, prefix: 2, expires_at: 3);
record!(
    core::AgentSessionInvite,
    id: 1,
    label: 2,
    max_uses: 4,
    uses: 5,
    expires_at: 6,
    revoked_at: 7,
    user_id: 8,
    link_key: 9
);
record!(core::Asset, id: 1, fs: 2, space_id: 3, content_id: 7);
record!(
    core::AssetContent,
    id: 1,
    storage_key: 2,
    sha256: 3,
    size_bytes: 4,
    archive: 5,
    state: 6
);
record!(core::AssetArchive, settings_version: 1, keep_local_copy: 2);
union!(core::AssetContentState, Unclaimed: 1, Attached: 2, Deleting: 3);
record!(core::Unclaimed, session_kind: 1, session_id: 2, expires_at: 3);
enumeration!(core::UploadSessionKind, User, Agent, Instance);
record!(core::Attached,);
record!(core::Deleting,);
record!(core::AssetFs, key: 1, directory_id: 2);
record!(core::AssetDirectory, id: 1, space_id: 2, key: 3, parent_id: 4);
union!(core::AuthzRuleEffect, AuthzAllow: 1, AuthzDeny: 2);
record!(core::AuthzRule, effect: 1, selector: 2);
union!(core::AuthzTemplateRuleEffect, AuthzAllow: 1, AuthzDeny: 2);
record!(core::AuthzTemplateRule, effect: 1, selector: 2);
record!(core::AuthzAllow, delegation_allowed: 1);
record!(core::AuthzDeny, delegated_only: 1);
record!(core::AuthzSelector, permissions: 1, spaces: 2, entity_types: 3, entity_refs: 4);
union!(core::AuthzTemplateSelectorPermissions, AuthzArgument: 1, AuthzPermissionSelector: 2);
union!(core::AuthzTemplateSelectorSpaces, AuthzArgument: 1, AuthzSpaceSelector: 2);
union!(core::AuthzTemplateSelectorEntityTypes, AuthzArgument: 1, AuthzEntityTypeSelector: 2);
union!(core::AuthzTemplateSelectorEntityRefs, AuthzArgument: 1, AuthzEntityRefSelector: 2);
record!(core::AuthzTemplateSelector, permissions: 1, spaces: 2, entity_types: 3, entity_refs: 4);
record!(core::AuthzArgument, argument_id: 1);
record!(core::AuthzPermissionSelector, exact_verbs: 1, all_verbs_excluding: 2);
record!(core::AuthzSpaceSelector, exact_spaces: 1, all_spaces_excluding: 2);
record!(core::AuthzEntityTypeSelector, exact_entity_types: 1, all_entity_types_excluding: 2);
record!(core::AuthzEntityRefSelector, exact_entity_refs: 1, all_entity_refs_excluding: 2);
record!(core::AuthzPermissionValues, values: 1);
record!(core::AuthzSpaceValues, values: 1);
record!(core::AuthzEntityValues, values: 1);
record!(core::AuthzReferenceValues, values: 1);
enumeration!(
    core::AuthzVerb,
    Create,
    Update,
    Delete,
    View,
    ViewLogs,
    Reveal,
    UseHostMounts,
    UseHostNetwork,
    UsePrivilegedPorts,
    RunAs
);
enumeration!(
    core::AuthzEntityKind,
    Space,
    Deployment,
    Secret,
    PlainValue,
    Asset,
    Node,
    Cluster,
    User,
    Access,
    DomainPolicy,
    ServiceAccount
);
union!(core::AuthzEntityRefTarget, DeploymentId: 2, ServiceAccountId: 14);
record!(core::AuthzEntityRef, target: 1);
union!(core::AuthzGrantGrant, AuthzRule: 1, AuthzTemplateGrant: 2);
record!(core::AuthzGrant, id: 1, name: 2, disabled: 3, builtin: 4, users: 5, grant: 6);
enumeration!(core::AuthzGrantBuiltin, None, UserVisibility);
record!(core::AuthzUserSelector, exact_users: 1, all_users_excluding: 2, exact_service_accounts: 3);
union!(
    core::AuthzArgumentBindingValues,
    AuthzPermissionValues: 1,
    AuthzSpaceValues: 2,
    AuthzEntityValues: 3,
    AuthzReferenceValues: 4
);
record!(core::AuthzArgumentBinding, argument_id: 1, values: 2);
record!(core::AuthzTemplateGrant, template_id: 1, args: 2);
record!(core::AuthzGrantTemplate, id: 1, name: 2, builtin: 3, spec: 4);
enumeration!(
    core::AuthzArgumentKind,
    Permission,
    Space,
    EntityType,
    EntityRef
);
record!(core::AuthzTemplateArgument, id: 1, name: 2, kind: 3);
record!(core::AuthzGrantTemplateSpec, arguments: 1, rules: 2);
record!(core::Deployment, id: 1, name: 2, space_id: 3, spec: 4, scheduling: 5, volume_id: 6);
record!(core::NixImageBuild, repo: 1, flake: 2, target: 3);
record!(core::RemoteImage, image: 1);
record!(core::LiteralEnv, value: 1);
record!(core::SecretEnv, secret: 1);
record!(core::PlainValueEnv, plain_value: 1);
record!(core::AssetEnv, asset: 2);
record!(core::AddressEnv, deployment_id: 1, space_id: 2);
record!(core::DefaultVolumeMount, container_path: 1, disabled: 2);
record!(core::CrossDeploymentMount, deployment_id: 1, container_path: 2, permission: 3);
record!(core::HostMount, host_path: 1, container_path: 2, permission: 3);
record!(core::AssetMount, asset: 1, container_path: 2, permission: 3);
record!(core::IssuedTLSMount, container_path: 1, extra_names: 2, ca_only: 3);
record!(core::DeviceRequest, kind: 1, count: 2);
record!(core::ContainerResources, memory_bytes: 1, cpu_millis: 2, cpu_limit_millis: 3, devices: 4);
union!(
    core::ContainerRuntimeEnvVars,
    LiteralEnv: 1,
    SecretEnv: 2,
    PlainValueEnv: 3,
    AssetEnv: 4,
    AddressEnv: 5
);
record!(
    core::ContainerRuntime,
    user: 1,
    env_vars: 2,
    override_command: 3,
    override_working_dir: 4,
    default_volume: 5,
    cross_deployment_mounts: 6,
    mounts: 7,
    asset_mounts: 8,
    dev_shm_size_kb: 9,
    file_descriptor_limit: 10,
    issued_tls_mount: 11,
    resources: 12
);
enumeration!(core::ContainerUpgradeStrategy, Recreate, Rollover);
record!(core::ContainerReadinessSignal, timeout_seconds: 1);
union!(core::ContainerSpecSource, NixImageBuild: 1, RemoteImage: 2);
record!(core::ContainerSpec, source: 1, runtime: 2, version: 3, upgrade_strategy: 4, readiness_signal: 5);
enumeration!(core::NetworkingMode, Virtual, Host);
enumeration!(core::PortForwardProtocol, Tcp, Udp);
enumeration!(core::IpFilterMode, Allow, Deny);
union!(core::IpFilterPrefix, IPv4Prefix: 1, IPv6Prefix: 2);
record!(core::IpFilter, mode: 1, prefix: 2);
record!(core::PortForward, protocol: 1, host_port: 2, container_port: 3, ip_filter: 4);
record!(core::AnyNode,);
record!(core::SpecificNode, node_id: 1);
union!(core::IngressListenNode, AnyNode: 1, SpecificNode: 2);
union!(core::IngressListenAddresses, IPv4Prefix: 1, IPv6Prefix: 2);
record!(core::IngressListen, node: 1, addresses: 2);
record!(core::TlsPassthroughConfig, host_port: 1, container_port: 2);
enumeration!(core::HttpBackendProtocol, H2c, Http1);
enumeration!(core::AcmeChallenge, Http01, TlsAlpn01);
record!(core::AcmeCertSource, challenge: 1);
record!(core::SecretCertSource, secret: 1);
union!(core::HttpsConfigCertSource, AcmeCertSource: 1, SecretCertSource: 2);
record!(
    core::HttpsConfig,
    container_port: 1,
    path_prefix: 2,
    strip_prefix: 3,
    backend_protocol: 4,
    max_request_body_bytes: 5,
    flush_interval_ms: 6,
    cert_source: 7
);
union!(core::IngressConfig, TlsPassthroughConfig: 1, HttpsConfig: 2);
record!(core::Ingress, hostname: 1, listen: 2, config: 3);
record!(core::NetworkingConfig, mode: 1, port_forwarding: 2, ingress: 3);
union!(core::DeploymentSpecWorkload, ContainerSpec: 1);
record!(core::DeploymentSpec, workload: 1, networking: 2, service_account: 3);
record!(core::DedicatedNodesScheduling, nodes: 1);
union!(core::SchedulingPlacement, DedicatedNodesScheduling: 1);
record!(core::Scheduling, running: 1, placement: 2, restart_generation: 3);
record!(
    core::Instance,
    id: 1,
    node_id: 2,
    instance_ordinal: 3,
    state: 4,
    deployment: 6,
    pending_resource: 7,
    ending: 8
);
enumeration!(
    core::InstanceTarget,
    RunServing,
    Terminate,
    Finalized,
    RunStandby,
    RunDraining,
    Pending
);
record!(core::DeploymentRef, deployment_id: 1, version: 2);
enumeration!(core::PendingResource, Memory, Cpu, NvidiaGpu);
enumeration!(core::InstanceEnding, Confirmed, NeverPlaced, NodeEvicted);
record!(core::InstanceSession, id: 1, service_account_id: 2, instance_id: 3, node_id: 4, secret_hash: 5);
record!(core::NetworkPolicy, id: 1, action: 2, source: 3, destination: 4, ports: 5);
enumeration!(core::NetworkPolicyAction, Allow);
record!(core::SpacePeer, space_id: 1);
record!(core::DeploymentPeer, deployment_id: 1);
union!(core::NetworkPolicyPeerTarget, SpacePeer: 1, DeploymentPeer: 2);
record!(core::NetworkPolicyPeer, target: 1);
enumeration!(core::NetProtocol, Tcp, Udp);
record!(core::PortRange, start: 1, end: 2);
record!(core::NetPortMatch, protocol: 1, range: 2);
record!(core::NixStoreReset, id: 1, repo: 2);
record!(core::Node, id: 1, status: 2, operator: 4, reported: 5, invite: 7, software: 8, profile: 9);
enumeration!(
    core::NodeLifecycleStatus,
    EnrollmentRequested,
    EnrollmentCancelled,
    MemberNormal,
    MemberUnhealthy,
    MemberDraining,
    MemberMissing,
    MemberEvicted
);
enumeration!(core::NodeRole, Primary, Secondary);
record!(core::NodeOperator, name: 1, roles: 2, enrolled_time: 4);
enumeration!(core::CpuArchitecture, Amd64, Arm64);
record!(core::NodeDevice, kind: 1, id: 2, model: 3, memory_bytes: 4);
record!(core::NodeCapacity, cpu_count: 1, memory_bytes: 2, disk_bytes: 3, devices: 4);
record!(core::RunningRelease, version: 1, sha256: 2);
union!(core::NodeReportedUnderlayAddress, IPv4Address: 1, IPv6Address: 2);
union!(core::NodeReportedHostAddresses, IPv4Address: 1, IPv6Address: 2);
record!(
    core::NodeReported,
    identifier: 1,
    underlay_address: 2,
    wg_public_key: 3,
    host_addresses: 4,
    architecture: 6,
    capacity: 7,
    agent: 8
);
record!(core::SoftwareRelease, version: 1, sha256: 2);
record!(core::NodeSoftware, agent: 1, reconciler: 2);
record!(core::NodeAccessPolicy, id: 1, name: 2, disabled: 3, builtin: 4, nodes: 5, rule: 6);
enumeration!(core::NodeAccessBuiltin, None, Default);
record!(core::NodeSelector, exact_nodes: 1, all_nodes_excluding: 2);
record!(core::NodeAccessAllow,);
record!(core::NodeAccessDeny,);
enumeration!(core::NodePermission, RunDeployments);
record!(core::NodePermissionSelector, exact_permissions: 1, all_permissions_excluding: 2);
record!(core::NodeAccessSelector, permissions: 1, spaces: 2);
union!(core::NodeAccessRuleEffect, NodeAccessAllow: 1, NodeAccessDeny: 2);
record!(core::NodeAccessRule, effect: 1, selector: 2);
record!(core::NodeInvite, id: 1, label: 2, max_uses: 4, uses: 5, expires_at: 6, revoked_at: 7, link_key: 8);
record!(core::NodeProfile, id: 1, name: 2, ssh: 3, sudo: 4);
enumeration!(core::SshKeysMode, Added, Exact);
record!(core::AuthorizedKey, key: 1, comment: 2);
record!(core::SshAccess, users: 1, authorized_keys: 2);
record!(core::SshServer, password_authentication: 1, mode: 2, access: 3);
record!(core::Sudo, passwordless_users: 1);
record!(core::PlainValue, id: 1, fs: 2, space_id: 3, value: 4);
record!(core::PlainValueFs, key: 1, directory_id: 2);
record!(core::RootKey, id: 1, smk_version: 2, wrapped_smk: 3, nonce: 4, kdf_salt: 5, revoked_at: 6);
scalar!(core::Port);
scalar!(core::PositiveU32);
scalar!(core::PositiveU64);
scalar!(core::SpaceNumber);
scalar!(core::SingletonId);
scalar!(core::Name);
scalar!(core::FileName);
scalar!(core::Hostname);
scalar!(core::NonEmptyString);
scalar!(core::NonEmptyBytes);
scalar!(core::Label);
scalar!(core::Identifier);
scalar!(core::EnvKey);
scalar!(core::ContainerPath);
scalar!(core::HostPath);
scalar!(core::IssuedName);
scalar!(core::DomainPattern);
record!(core::Secret, id: 1, fs: 2, space_id: 3, sealed: 4, value: 5);
record!(core::SecretFs, key: 1, directory_id: 2);
record!(core::SealedSecret, smk_version: 1, ciphertext: 2, nonce: 3);
union!(core::SecretKeyslotWrapping, MachineKey: 1, FormerRootKey: 2);
record!(core::SecretKeyslot, id: 1, smk_version: 2, wrapped_smk: 3, nonce: 4, wrapping: 5);
record!(core::MachineKey, node_id: 1);
record!(core::FormerRootKey, kdf_salt: 1);
record!(core::ServiceAccount, id: 1, name: 2);
record!(core::Space, id: 1, name: 2);
record!(core::SpaceDomainPolicy, id: 1, name: 2, disabled: 3, rule: 4);
record!(core::SpaceDomainAllow,);
record!(core::SpaceDomainDeny,);
record!(core::DomainSelector, exact_domains: 1, all_domains_excluding: 2);
record!(core::SpaceDomainSelector, spaces: 1, domains: 2);
union!(core::SpaceDomainRuleEffect, SpaceDomainAllow: 1, SpaceDomainDeny: 2);
record!(core::SpaceDomainRule, effect: 1, selector: 2);
record!(core::IPv4Address, octets: 1);
record!(core::IPv6Address, octets: 1);
record!(core::IPv4Prefix, address: 1, prefix_length: 2);
record!(core::IPv6Prefix, address: 1, prefix_length: 2);
record!(core::SecretRef, secret_id: 1, version: 2);
record!(core::PlainValueRef, plain_value_id: 1, version: 2);
record!(core::AssetRef, asset_id: 1, version: 2);
enumeration!(core::FilePermission, ReadWrite, ReadOnly, ReadExecute);
enumeration!(core::DeviceKind, NvidiaGpu);
record!(core::SystemConfig, id: 1, settings: 2, network_ula_prefix: 4);
union!(core::StringSettingValue, String: 1, PlainValueRef: 2);
record!(core::StringSetting, value: 1);
union!(core::BoolSettingValue, Bool: 1, PlainValueRef: 2);
record!(core::BoolSetting, value: 1);
record!(core::HttpWebSettings, enabled: 1, listen: 2);
record!(
    core::HttpsWebSettings,
    enabled: 1,
    listen: 2,
    tls_self_managed: 3,
    tls_cert_pem: 4,
    acme_hosts: 5,
    acme_email: 6
);
record!(core::ClusterListenSettings, listen: 1);
record!(core::RepoSettings, github_token: 1);
record!(
    core::BackupSettings,
    enabled: 1,
    s3_access_key_id: 2,
    s3_secret_access_key: 3,
    s3_bucket: 4,
    s3_path: 5,
    s3_region: 6,
    s3_endpoint: 7
);
record!(
    core::LargeAssetsSettings,
    use_separate_s3: 1,
    s3_access_key_id: 2,
    s3_secret_access_key: 3,
    s3_bucket: 4,
    s3_path: 5,
    s3_region: 6,
    s3_endpoint: 7,
    keep_local_copy: 8
);
record!(core::AuthSettings, password_login_enabled: 1, require_passkey: 2);
record!(core::ArchiveSettings, enabled: 1, s3_path: 2);
record!(
    core::ClusterSettings,
    http_web: 1,
    https_web: 2,
    cluster: 3,
    repo: 4,
    backup: 5,
    large_assets: 6,
    auth: 7,
    archive: 8
);
record!(core::User, id: 1, name: 2, authentication: 3, email: 4, password_hash: 5, status: 7, invite: 8);
record!(core::WebAuthnCredential, id: 1, data: 2, label: 3, created_at: 4, last_used_at: 5);
record!(core::UserAuthentication, web_authn_id: 1, credentials: 2);
enumeration!(
    core::UserStatus,
    Active,
    UnapprovedLocked,
    RecoveringLocked,
    Rejected
);
union!(core::UserInviteGrants, AuthzRule: 1, AuthzTemplateGrant: 2);
record!(
    core::UserInvite,
    id: 1,
    label: 2,
    max_uses: 4,
    uses: 5,
    expires_at: 6,
    revoked_at: 7,
    grants: 8,
    link_key: 9
);
record!(core::UserRecovery, id: 1, user_id: 2, expires_at: 4, revoked_at: 5, redeemed_at: 6, link_key: 7);
record!(
    core::UserSession,
    id: 1,
    session_id: 2,
    user_id: 3,
    expires_at: 5,
    revoked_at: 6,
    requesting_address: 7,
    user_agent: 8,
    token_hash: 9
);
record!(core::VaultDirectory, id: 1, space_id: 2, key: 3, parent_id: 4);
union!(reported::ChunkLocationArchive, S3Archive: 2);
record!(reported::ChunkLocation, local: 1, archive: 2);
record!(reported::S3Archive,);
record!(
    reported::DeploymentMetricsChunk,
    id: 1,
    deployment_id: 2,
    node_id: 3,
    day: 4,
    seq: 5,
    min_time: 6,
    max_time: 7,
    row_count: 8,
    size_bytes: 9,
    sha256: 10,
    location: 11
);
record!(reported::InstanceStatus, instance_id: 1, updated_at: 2, preparer: 3, runner: 4);
enumeration!(reported::InputsStatus, Resolving, Ready, Failed);
enumeration!(
    reported::ImageStatus,
    Building,
    Pulling,
    Downloading,
    Ready,
    Failed
);
record!(reported::PreparerStatus, artifact: 2, inputs: 3, image: 4);
enumeration!(
    reported::RunningStatus,
    NoDeployment,
    Running,
    Stopped,
    Starting,
    Crashed
);
enumeration!(
    reported::CrashReason,
    NetworkRecoveryFailed,
    NetworkPublishFailed,
    ReadinessListenerFailed,
    ReadinessTimedOut,
    StartFailed,
    OomKilled,
    NodeOutOfMemory,
    DeviceUnavailable
);
record!(
    reported::RunnerStatus,
    running_pid: 2,
    running_artifact: 3,
    status: 4,
    number_of_restarts: 5,
    last_restart_at: 6,
    network_diagnostics: 7,
    exit_code: 8,
    crash_reason: 9,
    devices: 10
);
record!(
    reported::LogChunk,
    id: 1,
    deployment_id: 2,
    node_id: 3,
    day: 4,
    level: 5,
    seq: 6,
    min_time: 7,
    max_time: 8,
    row_count: 9,
    size_bytes: 10,
    sha256: 11,
    location: 12
);
record!(
    reported::NodeMetricsChunk,
    id: 1,
    node_id: 2,
    day: 3,
    seq: 4,
    min_time: 5,
    max_time: 6,
    row_count: 7,
    size_bytes: 8,
    sha256: 9,
    location: 10
);
record!(
    reported::NodeObservedStatus,
    node_id: 1,
    updated_at: 2,
    is_connected: 3,
    last_connected_at: 4,
    remote_address: 5
);
record!(
    reported::NodeReportedStatus,
    node_id: 1,
    node_version: 2,
    profile: 3,
    failures: 4,
    proxy: 5,
    runtime_versions: 6
);
record!(reported::AppliedProfile, profile_id: 1, version: 2, missing_accounts: 3);
enumeration!(
    reported::ReconcilePart,
    Agent,
    Proxy,
    ProfileSsh,
    ProfileSudo
);
record!(reported::ReconcileFailure, part: 1, reason: 2);
record!(reported::ProxyStatus, version: 1, preparer: 2, runner: 3);
scalar!(reported::ChunkBytes);
scalar!(reported::ChunkRows);
record!(materialised::WriteMetadata, acceptance: 1, authorship: 2);
record!(materialised::Acceptance, block_seq: 1, write_seq: 2, time: 3);
union!(materialised::AuthorshipSession, UserSessionId: 1, AgentSessionId: 2, InstanceSessionId: 3);
record!(materialised::Authorship, author: 1, version: 2, time: 3, author_kind: 5, session: 6);
enumeration!(
    block::AuthorKind,
    User,
    Node,
    RootKey,
    UserInvite,
    UserRecovery,
    NodeInvite,
    ServiceAccount,
    AgentSessionInvite
);
