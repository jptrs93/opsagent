// @generated from datamodel by protocol/generate.py. Do not edit.
use crate::{
    block, control,
    entities::{core, reported},
    materialised, projections, wire,
};
use std::collections::BTreeMap;
#[derive(Clone, PartialEq, Debug)]
pub struct AgentAccessIntent {
    pub invite: u64,
    pub signing_key: [u8; 32],
    pub author_time: i64,
    pub nonce: [u8; 8],
    pub key_id: u64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct AgentAccessRequest {
    pub intent: AgentAccessIntent,
    pub signature: [u8; 64],
}
#[derive(Clone, PartialEq, Debug)]
pub struct AgentCollection {
    pub pickup_secret: Vec<u8>,
    pub activation: Option<ProposedWrite>,
}
#[derive(Clone, PartialEq)]
pub struct AgentRequest {
    pub pickup_secret: Vec<u8>,
    pub approval_code: String,
    pub status: reported::AgentSessionStatus,
    pub expires_at: i64,
    pub credential: Credential,
}
impl std::fmt::Debug for AgentRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AgentRequest([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct AgentPickup {
    pub status: reported::AgentSessionStatus,
    pub pending_key: Option<core::AgentSigningKey>,
    pub issued_at: i64,
    pub cluster: [u8; 32],
}
#[derive(Clone, PartialEq)]
pub struct TransferTicket {
    pub token: String,
    pub size_bytes: u64,
}
impl std::fmt::Debug for TransferTicket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TransferTicket([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct StoredContent {
    pub sha256: [u8; 32],
    pub size_bytes: u64,
    pub content_id: u64,
    pub expires_at: i64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct PasskeyOptions {
    pub challenge: [u8; 32],
    pub relying_party_id: String,
    pub require_user_verification: bool,
}
#[derive(Clone, PartialEq, Debug)]
pub struct RegistrationOptions {
    pub options: PasskeyOptions,
    pub relying_party_name: String,
    pub user_handle: Vec<u8>,
    pub user_name: String,
    pub display_name: String,
    pub algorithms: Vec<i32>,
    pub excluded_credential_ids: Vec<Vec<u8>>,
    pub require_resident_key: bool,
}
#[derive(Clone, PartialEq, Debug)]
pub struct PasskeyAssertion {
    pub credential_id: Vec<u8>,
    pub client_data_json: Vec<u8>,
    pub authenticator_data: Vec<u8>,
    pub signature: Vec<u8>,
    pub user_handle: Option<Vec<u8>>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct SignedIn {
    pub session: SessionInfo,
    pub credential: Credential,
}
#[derive(Clone, PartialEq, Debug)]
pub struct AdminContext {
    pub tenant: [u8; 32],
    pub signing: control::RootSigning,
    pub relying_party_id: String,
    pub issued_at: i64,
    pub control_seq: control::EntityVersion,
    pub control_head: [u8; 32],
    pub signers: Vec<control::ControlPrincipal>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct LoginMethods {
    pub passkey_enabled: bool,
    pub local_ca_available: bool,
    pub admin: Option<AdminContext>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct KeyChallenge {
    pub tenant: [u8; 32],
    pub challenge: [u8; 32],
}
#[derive(Clone, PartialEq)]
pub struct KeyAssertion {
    pub username: String,
    pub public_key: Vec<u8>,
    pub signature: Vec<u8>,
}
impl std::fmt::Debug for KeyAssertion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyAssertion([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct SigningContext {
    pub tenant: [u8; 32],
    pub nonce: [u8; 16],
    pub relying_party_id: String,
    pub credentials: Vec<core::UserKey>,
    pub signing_keys: Vec<core::UserSigningKey>,
    pub issued_at: i64,
    pub agent_keys: Vec<core::AgentSigningKey>,
    pub pending_keys: Vec<core::UserKey>,
    pub user_handle: Vec<u8>,
    pub write_trust: control::WriteTrust,
    pub signing_key_times: Vec<i64>,
    pub agent_key_times: Vec<i64>,
    pub authorisation: Vec<AuthorisationHead>,
    pub anchor: AuthorisationAnchor,
}
#[derive(Clone, PartialEq, Debug)]
pub struct AuthorisationAnchor {
    pub core_history: [u8; 32],
    pub retained: [u8; 32],
    pub directory: Vec<[u8; 32]>,
    pub block_seq: u64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct AccountView {
    pub user_id: u64,
    pub name: Option<String>,
    pub email: Option<String>,
    pub passkeys: Vec<AccountPasskey>,
    pub status: core::UserStatus,
    pub cluster_admin: bool,
    pub signing: Option<SigningContext>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct AuthorisationHead {
    pub scope: u64,
    pub seq: u64,
    pub history: [u8; 32],
    pub state: [u8; 32],
}
#[derive(Clone, PartialEq, Debug)]
pub struct AccountPasskey {
    pub id: Vec<u8>,
    pub label: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ControlPosition {
    pub control_seq: control::EntityVersion,
    pub control_head: [u8; 32],
}
#[derive(Clone, PartialEq, Debug)]
pub struct ControlQuery {
    pub checkpoint: Option<wire::CheckpointPin>,
    pub after: Option<ControlPosition>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ClusterBootstrap {
    pub control: wire::ControlSequence,
    pub connectivity: wire::ClusterConnectivity,
    pub more: bool,
    pub publication: Option<PublicationPosition>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct RecoveryInventory {
    pub control: wire::ControlSequence,
    pub head: control::BlockReference,
    pub seal_signature: Vec<u8>,
    pub suite: core::CustodySuite,
    pub keys: Vec<core::CustodialKey>,
    pub guard_keys: Vec<core::GuardKey>,
    pub coverage: RecoveryCoverage,
    pub work: Vec<KeyWork>,
    pub cluster_authorisation: AuthorisationHead,
    pub anchor: AuthorisationAnchor,
}
#[derive(Clone, PartialEq, Debug)]
pub struct RootSignerAnswer {
    pub signer_id: u32,
    pub signature: [u8; 64],
    pub checkpoint: Option<wire::CheckpointPin>,
}
#[derive(Clone, PartialEq)]
pub struct RootAdmin {
    pub user_id: u64,
    pub name: String,
    pub status: core::UserStatus,
    pub user: core::User,
    pub user_version: u32,
    pub credentials: Vec<core::UserKey>,
}
impl std::fmt::Debug for RootAdmin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RootAdmin([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct RecoveryCoverage {
    pub custody: core::WrappingKeyRef,
    pub guard: core::WrappingKeyRef,
    pub keys: Vec<KeyCoverage>,
    pub guard_keys: Vec<GuardCoverage>,
}
#[derive(Clone, PartialEq, Debug)]
pub enum KeyWorkMaterial {
    CustodialKeyId(u64),
    GuardKeyId(u64),
    CustodianPairId(u64),
}
#[derive(Clone, PartialEq, Debug)]
pub struct KeyWork {
    pub kind: KeyWorkKind,
    pub principal_id: Option<u32>,
    pub material: KeyWorkMaterial,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ControlStatusReport {
    pub control_seq: control::EntityVersion,
    pub control_head: [u8; 32],
    pub state: control::ControlState,
    pub coverage: RecoveryCoverage,
    pub work: Vec<KeyWork>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ControlSubmission {
    pub control_seq: control::EntityVersion,
    pub write: core::ControlWrite,
    pub nodes: Vec<core::Node>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct CustodyRestoreRequest {
    pub control_head: [u8; 32],
    pub principal_id: u32,
    pub transfers: Vec<CustodyAnswer>,
    pub nonce: [u8; 32],
    pub signer_id: u32,
    pub signature: [u8; 64],
}
#[derive(Clone, PartialEq, Debug)]
pub struct CustodyRestoreStatus {
    pub waiting: Vec<TransferRequest>,
    pub missing: Vec<u64>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct RecoveryCopiesRequest {
    pub proof: RootSignerAnswer,
    pub recipient: core::WrappingKeyRef,
    pub keys: Vec<u64>,
    pub guard_keys: Vec<u64>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct RecoveryCopyList {
    pub keys: Vec<core::CustodialKeyRecovery>,
    pub guard_keys: Vec<core::GuardKeyRecovery>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct PublicationPosition {
    pub id: u64,
    pub version: u32,
}
#[derive(Clone, PartialEq, Debug)]
pub struct KeyCoverage {
    pub key_id: u64,
    pub copies: Vec<core::WrappingKeyRef>,
    pub current: bool,
}
#[derive(Clone, PartialEq, Debug)]
pub struct GuardCoverage {
    pub guard_key_id: u64,
    pub copies: Vec<core::WrappingKeyRef>,
    pub current: bool,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum KeyWorkKind {
    Acquire = 1,
    ProvisionStandby = 2,
    RewrapCustody = 3,
    RewrapGuard = 4,
    NeedsOperator = 5,
}
#[derive(Clone, PartialEq, Debug)]
pub struct CustodyAnswer {
    pub join_id: [u8; 32],
    pub transfer: CustodyTransfer,
}
#[derive(Clone, PartialEq, Debug)]
pub enum DeploymentChangesEntries {
    InstanceStatusWrapper(Box<projections::Wrapper<reported::InstanceStatus>>),
    DeploymentWrapper(Box<projections::Wrapper<core::Deployment>>),
}
#[derive(Clone, PartialEq, Debug)]
pub struct DeploymentChanges {
    pub entries: Vec<DeploymentChangesEntries>,
    pub instances: Vec<core::Instance>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct DeletedFilter {
    pub limit: u32,
    pub space_id: Option<u64>,
    pub offset: u32,
}
#[derive(Clone, PartialEq, Debug)]
pub struct DeletedPage {
    pub total: u32,
    pub items: Vec<DeletedDeployment>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct VersionQuery {
    pub deployment_id: u64,
    pub selected_branch: Option<String>,
}
#[derive(Clone, PartialEq, Debug)]
pub enum SourceVersionsSource {
    RepositoryVersions(RepositoryVersions),
    ImageVersions(ImageVersions),
}
#[derive(Clone, PartialEq, Debug)]
pub struct SourceVersions {
    pub source: SourceVersionsSource,
}
#[derive(Clone, PartialEq, Debug)]
pub struct DeletedDeployment {
    pub last: projections::Wrapper<core::Deployment>,
    pub deleted: materialised::WriteMetadata,
}
#[derive(Clone, PartialEq, Debug)]
pub struct RepositoryVersions {
    pub branches: Vec<String>,
    pub selected_branch: String,
    pub commits: Vec<Version>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ImageVersions {
    pub tags: Vec<Version>,
}
#[derive(Clone, PartialEq)]
pub struct Enrollment {
    pub write: ProposedWrite,
    pub certificate_request: Vec<u8>,
    pub cluster_protocol_version: u32,
}
impl std::fmt::Debug for Enrollment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Enrollment([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct CertificateRequest {
    pub certificate_request: Vec<u8>,
    pub cluster_protocol_version: u32,
    pub software_version: String,
    pub checkpoint: Option<wire::CheckpointPin>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct EnrollmentAccepted {
    pub node_id: u64,
    pub control: wire::ControlSequence,
    pub node_name: String,
    pub connectivity: wire::ClusterConnectivity,
}
#[derive(Clone, PartialEq, Debug)]
pub struct LinkDetails {
    pub user_name: Option<String>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Invitation {
    pub label: Option<core::Label>,
    pub max_uses: u32,
    pub expires_in_days: Option<u32>,
    pub grants: Vec<core::SuggestedGrant>,
}
#[derive(Clone, PartialEq)]
pub struct CreatedLink {
    pub token: String,
    pub id: u64,
    pub expires_at: i64,
}
impl std::fmt::Debug for CreatedLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CreatedLink([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug, Eq)]
pub enum CopyKey {
    Invite(core::UserInviteKey),
    Recovery(core::UserRecoveryKey),
    Node(core::NodeInviteKey),
    Agent(core::AgentSessionInviteKey),
}
#[derive(Clone, PartialEq, Debug)]
pub struct RedemptionContext {
    pub tenant: [u8; 32],
    pub copy_key: CopyKey,
    pub issued_at: i64,
    pub relying_party_id: String,
    pub recovery: Option<RecoveryPlan>,
}
#[derive(Clone, PartialEq)]
pub struct SignedLinkCheck {
    pub operation_id: u32,
    pub proof: [u8; 64],
    pub key_id: u64,
}
impl std::fmt::Debug for SignedLinkCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SignedLinkCheck([redacted])")
    }
}
#[derive(Clone, PartialEq)]
pub struct RecoveryPlan {
    pub record: core::UserRecovery,
    pub user_version: u32,
    pub user: core::User,
    pub credentials: Vec<core::UserKey>,
    pub name: Option<core::NonEmptyString>,
}
impl std::fmt::Debug for RecoveryPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryPlan([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct ArchiveCounts {
    pub chunks: u32,
    pub size_bytes: u64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ArchiveKind {
    pub local: ArchiveCounts,
    pub archived: ArchiveCounts,
    pub pending: ArchiveCounts,
    pub last_archived_at: Option<i64>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ArchiveSummary {
    pub enabled: bool,
    pub nodes: Vec<NodeArchive>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Run {
    pub instance_id: u64,
    pub run: u32,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Report {
    pub deployment: DeploymentVersion,
    pub node_id: u64,
    pub instance_ordinal: u32,
    pub run: u32,
    pub started_at: i64,
    pub stopped_at: Option<i64>,
    pub exit_code: Option<i32>,
    pub log_lines: Vec<String>,
    pub warnings: Vec<String>,
    pub status: reported::RunningStatus,
    pub crash_reason: Option<reported::CrashReason>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct WorkloadFilter {
    pub deployment_id: Option<u64>,
    pub node_id: Option<u64>,
    pub version: Option<u32>,
    pub instance_id: Option<u64>,
    pub run: Option<u32>,
    pub component: Option<NodeComponent>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct TimeRange {
    pub start: Option<i64>,
    pub end: Option<i64>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct LogQuery {
    pub scope: WorkloadFilter,
    pub time: TimeRange,
    pub filters: Vec<Filter>,
    pub limit: u32,
    pub histogram_buckets: u32,
    pub include_raw: bool,
    pub newest_first: bool,
    pub accept_compression: Option<Compression>,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum Compression {
    Gzip = 1,
}
#[derive(Clone, PartialEq, Debug)]
pub struct CompressedPayload {
    pub algorithm: Compression,
    pub uncompressed_size: u32,
    pub data: Vec<u8>,
}
#[derive(Clone, PartialEq, Default, Debug)]
pub struct LogResults {
    pub records: Vec<LogRecord>,
    pub stats: Stats,
    pub histogram: Option<Histogram>,
    pub fields: Vec<FieldStats>,
    pub warnings: Vec<String>,
}
#[derive(Clone, PartialEq, Debug)]
pub enum MetricsQueryScope {
    WorkloadFilter(WorkloadFilter),
    Nodes(Nodes),
}
#[derive(Clone, PartialEq, Debug)]
pub enum MetricsQueryMode {
    Latest(MetricsQueryLatest),
    Range(MetricsQueryRange),
}
#[derive(Clone, PartialEq, Debug)]
pub struct MetricsQuery {
    pub scope: MetricsQueryScope,
    pub mode: MetricsQueryMode,
    pub fields: Vec<String>,
}
#[derive(Clone, PartialEq, Default, Debug)]
pub struct MetricSource {
    pub node_id: u64,
    pub instance: Option<MetricSourceInstance>,
}
#[derive(Clone, PartialEq, Debug)]
pub enum MetricResultsData {
    Latest(MetricResultsLatest),
    Range(MetricResultsRange),
}
#[derive(Clone, PartialEq, Debug)]
pub struct MetricResults {
    pub data: MetricResultsData,
    pub warnings: Vec<String>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct NodeArchive {
    pub node_id: u64,
    pub logs: ArchiveKind,
    pub deployment_metrics: ArchiveKind,
    pub node_metrics: ArchiveKind,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum NodeComponent {
    Agent = 1,
    Net = 2,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Filter {
    pub field: String,
    pub operator: String,
    pub values: Vec<String>,
    pub text: bool,
}
#[derive(Clone, PartialEq, Default, Debug)]
pub struct LogRecord {
    pub time: i64,
    pub level: String,
    pub message: String,
    pub fields: BTreeMap<String, String>,
    pub raw: Option<Vec<u8>>,
    pub version: u32,
    pub stream: i32,
    pub ordinal: u32,
    pub run: u32,
    pub node_id: u64,
    pub seq: u64,
}
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Stats {
    pub start: i64,
    pub end: i64,
    pub scanned: u64,
    pub matched: u64,
    pub sampled: u64,
    pub truncated: bool,
    pub took_ms: u32,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Histogram {
    pub start: i64,
    pub bucket_ms: u64,
    pub counts_by_level: BTreeMap<String, Vec<u64>>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct FieldStats {
    pub name: String,
    pub coverage: f64,
    pub distinct: u64,
    pub top: BTreeMap<String, u64>,
    pub other: u64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Nodes {
    pub node_id: Option<u64>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct MetricsQueryLatest {}
#[derive(Clone, PartialEq, Debug)]
pub struct MetricsQueryRange {
    pub time: TimeRange,
    pub step_ms: u64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct MetricSourceInstance {
    pub deployment: DeploymentVersion,
    pub id: u64,
    pub ordinal: u32,
    pub run: u32,
}
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Sample {
    pub source: MetricSource,
    pub time: i64,
    pub terminal: bool,
    pub counters: BTreeMap<String, i64>,
    pub gauges: BTreeMap<String, f64>,
    pub rates_per_second: BTreeMap<String, f64>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Volume {
    pub deployment_id: u64,
    pub node_id: u64,
    pub time: i64,
    pub size_bytes: u64,
    pub inodes: u64,
    pub walk_ms: u32,
}
#[derive(Clone, PartialEq, Default, Debug)]
pub struct MetricResultsLatest {
    pub samples: Vec<Sample>,
    pub volumes: Vec<Volume>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Series {
    pub source: MetricSource,
    pub field: String,
    pub kind: i32,
    pub values: Vec<Option<f64>>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct MetricResultsRange {
    pub start: i64,
    pub step_ms: u64,
    pub buckets: u32,
    pub series: Vec<Series>,
    pub scanned_rows: u64,
    pub took_ms: u32,
}
#[derive(Clone, PartialEq, Debug)]
pub struct CustodyKeyContext {
    pub cluster: [u8; 32],
    pub suite: core::CustodySuite,
    pub key: core::CustodialKey,
}
#[derive(Clone, PartialEq)]
pub struct DataKeyWrap {
    pub point: [u8; 32],
    pub ciphertext: Vec<u8>,
    pub challenge: [u8; 32],
    pub response: [u8; 32],
    pub second: Option<[u8; 32]>,
    pub origin: [u8; 32],
}
impl std::fmt::Debug for DataKeyWrap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DataKeyWrap([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct CustodialWriteParts {
    pub custody: CustodyKeyContext,
    pub encrypted_value: core::NonEmptyBytes,
    pub wrap: DataKeyWrap,
}
#[derive(Clone, PartialEq, Debug)]
pub struct SecretWrite {
    pub write: ProposedWrite,
    pub parts: CustodialWriteParts,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ReleaseContext {
    pub cluster: [u8; 32],
    pub requester: Requester,
    pub requester_id: u64,
    pub reference: core::SecretRef,
    pub expires_at: i64,
    pub observed_block: u64,
    pub purpose: ReleasePurpose,
    pub control_head: [u8; 32],
    pub instance_id: Option<u64>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ReleaseRecipient {
    pub public_key: [u8; 32],
}
#[derive(Clone, PartialEq, Debug)]
pub struct ReleaseRequest {
    pub context: ReleaseContext,
    pub recipient: ReleaseRecipient,
    pub signature: [u8; 64],
}
#[derive(Clone, PartialEq, Debug)]
pub struct ReleaseContribution {
    pub request_hash: [u8; 32],
    pub source: CustodySource,
    pub role: ShareRole,
    pub ephemeral: [u8; 32],
    pub ciphertext: Vec<u8>,
    pub verification: [u8; 32],
    pub author: u32,
    pub signature: [u8; 64],
}
#[derive(Clone, PartialEq, Debug)]
pub struct ReleasedValue {
    pub content: CustodialRelease,
}
#[derive(Clone, PartialEq, Debug)]
pub enum GeneratePasswordSpace {
    SystemSpace(SystemSpace),
    NamedSpace(NamedSpace),
}
#[derive(Clone, PartialEq, Debug)]
pub struct GeneratePassword {
    pub key: String,
    pub space: GeneratePasswordSpace,
    pub directory_id: Option<u64>,
    pub length: u32,
    pub include_symbols: bool,
}
#[derive(Clone, PartialEq, Debug)]
pub struct CertificateQuery {
    pub secret: core::SecretRef,
    pub hostname: String,
}
#[derive(Clone, PartialEq, Debug)]
pub struct CertificateCheck {
    pub result: CertificateCheckResult,
    pub not_after: Option<i64>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct CustodialKeyRequest {
    pub scope: control::CustodyScopeId,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum Requester {
    InstanceSession = 3,
    Node = 4,
    UserSigningKey = 5,
    AgentSigningKey = 6,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum ReleasePurpose {
    SessionReveal = 1,
    RuntimeInput = 2,
    SourceFetch = 3,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum ShareRole {
    Leader = 1,
    Custodian = 2,
}
#[derive(Clone, PartialEq, Debug)]
pub struct CustodialRelease {
    pub parts: CustodialWriteParts,
    pub leader: Option<ReleaseContribution>,
    pub custodian: ReleaseContribution,
}
#[derive(Clone, PartialEq, Debug)]
pub struct SystemSpace {}
#[derive(Clone, PartialEq, Debug)]
pub struct NamedSpace {
    pub id: u64,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum CertificateCheckResult {
    Ok = 1,
    InvalidCertificateOrKey = 2,
    HostnameNotCovered = 3,
    Expired = 4,
}
#[derive(Clone, PartialEq, Debug)]
pub enum SourceCheckSource {
    Repository(Repository),
    Image(Image),
}
#[derive(Clone, PartialEq, Debug)]
pub struct SourceCheck {
    pub source: SourceCheckSource,
    pub space_id: core::SpaceNumber,
    pub definition: core::SourceRef,
}
#[derive(Clone, PartialEq, Debug)]
pub struct SourceFindings {
    pub checks: Vec<Finding>,
    pub branches: Option<Vec<String>>,
    pub versions: Option<Vec<Version>>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Release {
    pub version: Version,
    pub binaries: Vec<Binary>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Repository {
    pub url: String,
    pub branch: Option<String>,
    pub commit: Option<String>,
    pub flake_path: Option<String>,
    pub list_branches: bool,
    pub list_commits: bool,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Image {
    pub image: String,
    pub list_tags: bool,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Finding {
    pub field: String,
    pub ok: bool,
    pub message: String,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Binary {
    pub architecture: core::CpuArchitecture,
    pub sha256: [u8; 32],
    pub reconciler_sha256: [u8; 32],
}
#[derive(Clone, PartialEq, Debug)]
pub struct CommittedHead {
    pub seq: Option<u64>,
}
#[derive(Clone, PartialEq)]
pub struct Credential {
    pub secret: Vec<u8>,
}
impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Credential([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct SessionInfo {
    pub kind: SessionKind,
    pub session_id: u64,
    pub expires_at: i64,
    pub principal_id: u64,
    pub cluster: [u8; 32],
    pub write_trust: control::WriteTrust,
    pub observed_block: u64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Follow {
    pub series: Option<u32>,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum SessionKind {
    User = 1,
    Agent = 2,
    Instance = 3,
    ClusterInstance = 4,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ChunkInventory {
    pub from_day: u32,
    pub to_day: u32,
    pub logs: Option<Vec<reported::LogChunk>>,
    pub deployment_metrics: Option<Vec<reported::DeploymentMetricsChunk>>,
    pub node_metrics: Option<Vec<reported::NodeMetricsChunk>>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct SyncCounts {
    pub created: u32,
    pub released: u32,
    pub conflicts: u32,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ChunkRef {
    pub kind: ChunkRefKind,
    pub id: u64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct WorkRequest {
    pub limit: u32,
    pub exclude: Vec<ChunkRef>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct UploadWork {
    pub uploads: Vec<Upload>,
    pub archived: u32,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum ChunkRefKind {
    Log = 1,
    DeploymentMetrics = 2,
    NodeMetrics = 3,
}
#[derive(Clone, PartialEq, Debug)]
pub enum UploadChunk {
    LogChunk(reported::LogChunk),
    DeploymentMetricsChunk(reported::DeploymentMetricsChunk),
    NodeMetricsChunk(reported::NodeMetricsChunk),
}
#[derive(Clone, PartialEq)]
pub struct Upload {
    pub chunk: UploadChunk,
    pub url: String,
    pub headers: BTreeMap<String, String>,
}
impl std::fmt::Debug for Upload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Upload([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct MemberHello {
    pub cluster_protocol_version: u32,
    pub control: ControlQuery,
}
#[derive(Clone, PartialEq, Debug)]
pub struct SubscriptionRequest {
    pub software_version: String,
    pub core_through: Option<CoreCursor>,
    pub full_through: Option<control::BlockReference>,
    pub entities: bool,
    pub checkpoint: Option<wire::CheckpointPin>,
    pub delegated: bool,
}
#[derive(Clone, PartialEq, Debug)]
pub struct DistributionRequest {
    pub cluster_protocol_version: u32,
    pub control_head: [u8; 32],
    pub minimum_block: u64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct SubscriptionOpening {
    pub api: wire::ApiEndpoint,
    pub opening: wire::WriteStreamOpening,
    pub mode: SubscriptionMode,
    pub head: u64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct StoreReset {
    pub repo: String,
    pub requested_at: i64,
    pub version: u32,
}
#[derive(Clone, PartialEq, Debug)]
pub struct NetworkProgress {
    pub persisted_seq: u64,
    pub applied_seq: u64,
    pub reconciliation_error: bool,
}
#[derive(Clone, PartialEq)]
pub struct ReplayBatch {
    pub first: u64,
    pub through: u64,
    pub format: BatchFormat,
    pub data: Vec<u8>,
}
impl std::fmt::Debug for ReplayBatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReplayBatch([redacted])")
    }
}
#[derive(Clone, PartialEq)]
pub struct EntityEntry {
    pub entity_type: u32,
    pub entity_id: u64,
    pub version: u32,
    pub payload: Option<Vec<u8>>,
}
impl std::fmt::Debug for EntityEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EntityEntry([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct EntityFrame {
    pub block_seq: u64,
    pub entries: Vec<EntityEntry>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct EntityUpdate {
    pub entities: EntityFrame,
    pub core: wire::CoreStreamFrame,
}
#[derive(Clone, PartialEq, Debug)]
pub enum KeyRequestMaterial {
    ScopeShare(ScopeShare),
    GuardKeyId(u64),
    CustodianPairId(u64),
    LeaderScopeKey(LeaderScopeKey),
}
#[derive(Clone, PartialEq, Debug)]
pub struct KeyRequest {
    pub control_head: [u8; 32],
    pub principal_id: u32,
    pub material: KeyRequestMaterial,
    pub standby_assignment_id: Option<u32>,
    pub recipient: core::NonEmptyBytes,
    pub signature: [u8; 64],
}
#[derive(Clone, PartialEq, Debug, Copy, Eq, PartialOrd, Ord)]
pub enum CustodySourceHolder {
    CustodyEntitlementId(u32),
    CustodianPairId(u64),
    LeaderAndStandbys(core::LeaderAndStandbys),
}
#[derive(Clone, PartialEq, Copy, Eq, PartialOrd, Ord, Debug)]
pub struct CustodySource {
    pub holder: CustodySourceHolder,
}
#[derive(Clone, PartialEq, Debug)]
pub struct KeyTransfer {
    pub request_hash: [u8; 32],
    pub sender: Option<u32>,
    pub encapsulation: core::NonEmptyBytes,
    pub ciphertext: core::NonEmptyBytes,
    pub signature: Option<[u8; 64]>,
}
#[derive(Clone, PartialEq)]
pub struct AcquireRequest {
    pub request: KeyRequest,
    pub offset_seed: Option<[u8; 32]>,
}
impl std::fmt::Debug for AcquireRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AcquireRequest([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct ShareProof {
    pub point: [u8; 32],
    pub proof: core::ShareProof,
}
#[derive(Clone, PartialEq, Debug)]
pub struct JoinOffer {
    pub custody: CustodyKeyContext,
    pub principal_id: u32,
    pub join_id: [u8; 32],
    pub leader: Option<ShareProof>,
    pub transfer: KeyTransfer,
}
#[derive(Clone, PartialEq, Debug)]
pub struct JoinConfirmation {
    pub join_id: [u8; 32],
    pub custodian: ShareProof,
}
#[derive(Clone, PartialEq, Debug)]
pub struct MintConfirmation {
    pub write: ProposedWrite,
    pub recovery: core::SealedCopy,
}
#[derive(Clone, PartialEq, Debug)]
pub struct TransferRequest {
    pub custody: CustodyKeyContext,
    pub source: CustodySource,
    pub request: KeyRequest,
    pub join_id: [u8; 32],
}
#[derive(Clone, PartialEq)]
pub struct CustodyTransfer {
    pub transfer: KeyTransfer,
    pub mask: Option<Vec<u8>>,
}
impl std::fmt::Debug for CustodyTransfer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CustodyTransfer([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct ContributionRequest {
    pub request: ReleaseRequest,
    pub source: CustodySource,
    pub parts: CustodialWriteParts,
}
#[derive(Clone, PartialEq, Debug)]
pub struct RewrapRequest {
    pub custody: CustodyKeyContext,
    pub recipient: core::WrappingKeyRef,
    pub pair: Option<RewrapPair>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct CoreCursor {
    pub block_seq: core::PositiveU64,
    pub control_head: [u8; 32],
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum SubscriptionMode {
    Projection = 1,
    Core = 2,
    Full = 3,
    Entities = 4,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum BatchFormat {
    Plain = 1,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ScopeShare {
    pub entitlement_id: u32,
    pub key_id: u64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct LeaderScopeKey {
    pub key_id: u64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct RewrapPair {
    pub pair_id: u64,
    pub wrapped_leader_share: core::SealedCopy,
}
#[derive(Clone, PartialEq, Debug)]
pub struct ControlProposal {
    pub control_seq: control::EntityVersion,
    pub changes: control::ControlChanges,
    pub resume_signature: Vec<u8>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct InputRequest {
    pub refs: RuntimeInputRefs,
    pub requests: Vec<ReleaseRequest>,
}
#[derive(Clone, PartialEq, Debug)]
pub enum InputReleaseReleased {
    LocalInput(Box<LocalInput>),
    CustodialRelease(Box<CustodialRelease>),
}
#[derive(Clone, PartialEq, Debug)]
pub struct InputRelease {
    pub context: ReleaseContext,
    pub released: InputReleaseReleased,
    pub certificate_chain: Option<Vec<u8>>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct LocalInput {
    pub parts: CustodialWriteParts,
    pub leader: Option<ReleaseContribution>,
    pub source: CustodySource,
}
#[derive(Clone, PartialEq, Debug)]
pub struct InputReleases {
    pub secrets: Vec<InputRelease>,
    pub plain_values: Vec<PlainValue>,
}
#[derive(Clone, PartialEq)]
pub struct SecretValue {
    pub reference: core::SecretRef,
    pub value: Vec<u8>,
    pub certificate_chain: Option<Vec<u8>>,
}
impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretValue([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct PlainValue {
    pub reference: core::PlainValueRef,
    pub value: String,
}
#[derive(Clone, PartialEq, Debug)]
pub struct RuntimeInputRefs {
    pub secrets: Vec<core::SecretRef>,
    pub plain_values: Vec<core::PlainValueRef>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct RuntimeInputValues {
    pub secrets: Vec<SecretValue>,
    pub plain_values: Vec<PlainValue>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct NodeReceipt {
    pub entity_ids: Vec<u64>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct CertificateWrite {
    pub write: ProposedWrite,
    pub parts: CustodialWriteParts,
}
#[derive(Clone, PartialEq)]
pub struct ProposedWrite {
    pub header: ProposalHeader,
    pub mutations: Vec<ProposedMutation>,
    pub signature: Option<core::NonEmptyBytes>,
    pub signing_context_hint: Option<[u8; 32]>,
}
impl std::fmt::Debug for ProposedWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProposedWrite([redacted])")
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct ProposalHeader {
    pub author_kind: block::AuthorKind,
    pub author: u64,
    pub session: Option<block::EventHeaderSession>,
    pub author_time: i64,
    pub operation_id: u32,
    pub nonce: [u8; 8],
}
pub type ProposedMutation = block::Mutation;
#[derive(Clone, PartialEq, Debug)]
pub struct Empty {}
#[derive(Clone, PartialEq, Debug)]
pub struct Failure {
    pub reason: Reason,
    pub detail: String,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Version {
    pub id: String,
    pub label: String,
    pub author: String,
    pub time: i64,
}
#[derive(Clone, PartialEq, Debug)]
pub struct DeploymentVersion {
    pub deployment_id: u64,
    pub version: u32,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum Reason {
    Invalid = 1,
    Denied = 2,
    Missing = 3,
    Conflict = 4,
    Expired = 5,
    Unavailable = 6,
    Busy = 7,
    Stale = 8,
}
pub mod messages {
    use super::*;
    impl std::fmt::Debug for Head {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum Head {
        Request(Empty),
        Result(CommittedHead),
        Refused(Failure),
    }
    impl std::fmt::Debug for ResumeSession {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Authenticated(_) => f.write_str("Authenticated"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ResumeSession {
        Request(Credential),
        Authenticated(SessionInfo),
        Refused(Failure),
    }
    impl std::fmt::Debug for Logout {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::LoggedOut(_) => f.write_str("LoggedOut"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum Logout {
        Request(Empty),
        LoggedOut(Empty),
        Refused(Failure),
    }
    impl std::fmt::Debug for Subscribe {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Subscribed(_) => f.write_str("Subscribed"),
                Self::Committed(_) => f.write_str("Committed"),
                Self::Stop(_) => f.write_str("Stop"),
                Self::Stopped(_) => f.write_str("Stopped"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum Subscribe {
        Request(Follow),
        Subscribed(CommittedHead),
        Committed(u64),
        Stop(Empty),
        Stopped(Empty),
        Refused(Failure),
    }
    impl std::fmt::Debug for PasskeyLogin {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Begin(_) => f.write_str("Begin"),
                Self::Challenge(_) => f.write_str("Challenge"),
                Self::Proof(_) => f.write_str("Proof"),
                Self::Authenticated(_) => f.write_str("Authenticated"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum PasskeyLogin {
        Begin(Empty),
        Challenge(PasskeyOptions),
        Proof(PasskeyAssertion),
        Authenticated(SignedIn),
        Refused(Failure),
    }
    impl std::fmt::Debug for DeploymentHistory {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum DeploymentHistory {
        Request(u64),
        Result(DeploymentChanges),
        Refused(Failure),
    }
    impl std::fmt::Debug for AuthMethods {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum AuthMethods {
        Request(Empty),
        Result(LoginMethods),
        Refused(Failure),
    }
    impl std::fmt::Debug for RevokeSession {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RevokeSession {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for Account {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum Account {
        Request(Empty),
        Result(AccountView),
        Refused(Failure),
    }
    impl std::fmt::Debug for RootAdmins {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Begin(_) => f.write_str("Begin"),
                Self::Challenge(_) => f.write_str("Challenge"),
                Self::Proof(_) => f.write_str("Proof"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RootAdmins {
        Begin(Empty),
        Challenge(KeyChallenge),
        Proof(RootSignerAnswer),
        Result(Vec<RootAdmin>),
        Refused(Failure),
    }
    impl std::fmt::Debug for RecoverRootAdmin {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RecoverRootAdmin {
        Request(ProposedWrite),
        Result(Empty),
        Refused(Failure),
    }
    impl std::fmt::Debug for RequestAgentSession {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RequestAgentSession {
        Request(AgentAccessRequest),
        Result(AgentRequest),
        Refused(Failure),
    }
    impl std::fmt::Debug for CollectAgentSession {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum CollectAgentSession {
        Request(AgentCollection),
        Result(AgentPickup),
        Refused(Failure),
    }
    impl std::fmt::Debug for RevokeAgentSession {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RevokeAgentSession {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for EntityWrites {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum EntityWrites {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for StateSnapshot {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum StateSnapshot {
        Request(Empty),
        Result(Box<wire::ViewerMessage>),
        Refused(Failure),
    }
    impl std::fmt::Debug for SubscribeState {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Sidecars(_) => f.write_str("Sidecars"),
                Self::Snapshot(_) => f.write_str("Snapshot"),
                Self::Update(_) => f.write_str("Update"),
                Self::Stopped(_) => f.write_str("Stopped"),
                Self::Refused(_) => f.write_str("Refused"),
                Self::Stop(_) => f.write_str("Stop"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum SubscribeState {
        Request(Empty),
        Sidecars(std::sync::Arc<wire::ViewerMessage>),
        Snapshot(std::sync::Arc<wire::BlockFrame>),
        Update(std::sync::Arc<wire::ViewerMessage>),
        Stopped(Empty),
        Refused(Failure),
        Stop(Empty),
    }
    impl std::fmt::Debug for RecentlyDeleted {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RecentlyDeleted {
        Request(DeletedFilter),
        Result(DeletedPage),
        Refused(Failure),
    }
    impl std::fmt::Debug for DeploymentVersions {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum DeploymentVersions {
        Request(VersionQuery),
        Result(SourceVersions),
        Refused(Failure),
    }
    impl std::fmt::Debug for ResetNixStore {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ResetNixStore {
        Request(String),
        Result(Box<wire::BlockFrame>),
        Refused(Failure),
    }
    impl std::fmt::Debug for ValidateRepository {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ValidateRepository {
        Request(SourceCheck),
        Result(SourceFindings),
        Refused(Failure),
    }
    impl std::fmt::Debug for Releases {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum Releases {
        Request(String),
        Result(Vec<Release>),
        Refused(Failure),
    }
    impl std::fmt::Debug for ArchiveStatus {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ArchiveStatus {
        Request(Empty),
        Result(ArchiveSummary),
        Refused(Failure),
    }
    impl std::fmt::Debug for DeploymentLogs {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
                Self::CompressedResult(_) => f.write_str("CompressedResult"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum DeploymentLogs {
        Request(LogQuery),
        Result(LogResults),
        Refused(Failure),
        CompressedResult(CompressedPayload),
    }
    impl std::fmt::Debug for RunReport {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RunReport {
        Request(Run),
        Result(Report),
        Refused(Failure),
    }
    impl std::fmt::Debug for PrepareOutput {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Chunk(_) => f.write_str("Chunk"),
                Self::Finished(_) => f.write_str("Finished"),
                Self::Failed(_) => f.write_str("Failed"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum PrepareOutput {
        Request(DeploymentVersion),
        Chunk(Vec<u8>),
        Finished(Empty),
        Failed(Failure),
    }
    impl std::fmt::Debug for Metrics {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum Metrics {
        Request(MetricsQuery),
        Result(MetricResults),
        Refused(Failure),
    }
    impl std::fmt::Debug for DownloadAsset {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Ready(_) => f.write_str("Ready"),
                Self::Finished(_) => f.write_str("Finished"),
                Self::Failed(_) => f.write_str("Failed"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum DownloadAsset {
        Request(core::AssetRef),
        Ready(TransferTicket),
        Finished(Empty),
        Failed(Failure),
    }
    impl std::fmt::Debug for UploadAsset {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Begin(_) => f.write_str("Begin"),
                Self::Ready(_) => f.write_str("Ready"),
                Self::Stored(_) => f.write_str("Stored"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum UploadAsset {
        Begin(u64),
        Ready(TransferTicket),
        Stored(StoredContent),
        Refused(Failure),
    }
    impl std::fmt::Debug for RevealSecret {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RevealSecret {
        Request(Box<ReleaseRequest>),
        Result(ReleasedValue),
        Refused(Failure),
    }
    impl std::fmt::Debug for CheckCertificate {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum CheckCertificate {
        Request(CertificateQuery),
        Result(CertificateCheck),
        Refused(Failure),
    }
    impl std::fmt::Debug for EnrollmentRequest {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum EnrollmentRequest {
        Request(Enrollment),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for EnrollmentStatus {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Unknown(_) => f.write_str("Unknown"),
                Self::Pending(_) => f.write_str("Pending"),
                Self::Rejected(_) => f.write_str("Rejected"),
                Self::Accepted(_) => f.write_str("Accepted"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum EnrollmentStatus {
        Request(CertificateRequest),
        Unknown(Empty),
        Pending(Empty),
        Rejected(Empty),
        Accepted(Box<EnrollmentAccepted>),
        Refused(Failure),
    }
    impl std::fmt::Debug for DeploymentMove {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum DeploymentMove {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for PlainValueMove {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum PlainValueMove {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for AssetMove {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum AssetMove {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for SecretValue {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum SecretValue {
        Request(Box<SecretWrite>),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for SecretMove {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum SecretMove {
        Request(Box<SecretWrite>),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for UserApproval {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum UserApproval {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for CustodialKey {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum CustodialKey {
        Request(CustodialKeyRequest),
        Result(CustodyKeyContext),
        Refused(Failure),
    }
    impl std::fmt::Debug for EnableWrites {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum EnableWrites {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for RevokeUserSigningKey {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RevokeUserSigningKey {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for RevokeUserKey {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RevokeUserKey {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for RegisterUserKey {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RegisterUserKey {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for AdmitAdmin {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum AdmitAdmin {
        Request(ProposedWrite),
        Result(Empty),
        Refused(Failure),
    }
    impl std::fmt::Debug for CheckSignedLink {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum CheckSignedLink {
        Request(SignedLinkCheck),
        Result(RedemptionContext),
        Refused(Failure),
    }
    impl std::fmt::Debug for CreateSignedLink {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum CreateSignedLink {
        Request(ProposedWrite),
        Result(u64),
        Refused(Failure),
    }
    impl std::fmt::Debug for SubmitSignedLink {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum SubmitSignedLink {
        Request(ProposedWrite),
        Result(u64),
        Refused(Failure),
    }
    impl std::fmt::Debug for RegisterLinkKey {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RegisterLinkKey {
        Request(ProposedWrite),
        Result(u64),
        Refused(Failure),
    }
    impl std::fmt::Debug for ApproveAgentKey {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ApproveAgentKey {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for RevokeAgentSigningKey {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RevokeAgentSigningKey {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for RevokeLink {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RevokeLink {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for KeyLogin {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Begin(_) => f.write_str("Begin"),
                Self::Challenge(_) => f.write_str("Challenge"),
                Self::Proof(_) => f.write_str("Proof"),
                Self::Authenticated(_) => f.write_str("Authenticated"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum KeyLogin {
        Begin(Empty),
        Challenge(KeyChallenge),
        Proof(KeyAssertion),
        Authenticated(SignedIn),
        Refused(Failure),
    }
    impl std::fmt::Debug for RootRecovery {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Begin(_) => f.write_str("Begin"),
                Self::Challenge(_) => f.write_str("Challenge"),
                Self::Proof(_) => f.write_str("Proof"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RootRecovery {
        Begin(Empty),
        Challenge(KeyChallenge),
        Proof(RootSignerAnswer),
        Result(Box<RecoveryInventory>),
        Refused(Failure),
    }
    impl std::fmt::Debug for RotateCustodialKeys {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RotateCustodialKeys {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for RestoreCustody {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RestoreCustody {
        Request(CustodyRestoreRequest),
        Result(CustodyRestoreStatus),
        Refused(Failure),
    }
    impl std::fmt::Debug for SubmitControl {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum SubmitControl {
        Request(Box<ControlSubmission>),
        Result(Empty),
        Refused(Failure),
    }
    impl std::fmt::Debug for RotateGuardKey {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RotateGuardKey {
        Request(ProposedWrite),
        Written(wire::BlockFrame),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for RecoveryCopies {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Begin(_) => f.write_str("Begin"),
                Self::Challenge(_) => f.write_str("Challenge"),
                Self::Proof(_) => f.write_str("Proof"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RecoveryCopies {
        Begin(Empty),
        Challenge(KeyChallenge),
        Proof(RecoveryCopiesRequest),
        Result(RecoveryCopyList),
        Refused(Failure),
    }
    impl std::fmt::Debug for RewrapRecovery {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RewrapRecovery {
        Request(ProposedWrite),
        Result(Empty),
        Refused(Failure),
    }
    impl std::fmt::Debug for RetireRecoveryCopies {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RetireRecoveryCopies {
        Request(ProposedWrite),
        Result(Empty),
        Refused(Failure),
    }
    impl std::fmt::Debug for ControlStatus {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ControlStatus {
        Request(Empty),
        Result(Box<ControlStatusReport>),
        Refused(Failure),
    }
    impl std::fmt::Debug for ReadControl {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ReadControl {
        Request(ControlQuery),
        Result(Box<ClusterBootstrap>),
        Refused(Failure),
    }
    impl std::fmt::Debug for Asset {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Ready(_) => f.write_str("Ready"),
                Self::Finished(_) => f.write_str("Finished"),
                Self::Failed(_) => f.write_str("Failed"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum Asset {
        Request(core::AssetRef),
        Ready(TransferTicket),
        Finished(Empty),
        Failed(Failure),
    }
    impl std::fmt::Debug for RuntimeInputs {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RuntimeInputs {
        Request(InputRequest),
        Result(InputReleases),
        Refused(Failure),
    }
    impl std::fmt::Debug for ChunksSync {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ChunksSync {
        Request(ChunkInventory),
        Result(SyncCounts),
        Refused(Failure),
    }
    impl std::fmt::Debug for ChunksUploadWork {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ChunksUploadWork {
        Request(WorkRequest),
        Result(UploadWork),
        Refused(Failure),
    }
    impl std::fmt::Debug for ChunksUploaded {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ChunksUploaded {
        Request(Vec<ChunkRef>),
        Result(u32),
        Refused(Failure),
    }
    impl std::fmt::Debug for Connect {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Hello(_) => f.write_str("Hello"),
                Self::Welcome(_) => f.write_str("Welcome"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum Connect {
        Hello(MemberHello),
        Welcome(Box<ClusterBootstrap>),
        Refused(Failure),
    }
    impl std::fmt::Debug for InstanceStatuses {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum InstanceStatuses {
        Request(ProposedWrite),
        Written(NodeReceipt),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for NetworkStatus {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum NetworkStatus {
        Request(NetworkProgress),
        Result(Empty),
        Refused(Failure),
    }
    impl std::fmt::Debug for QueryLogs {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
                Self::CompressedResult(_) => f.write_str("CompressedResult"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum QueryLogs {
        Request(LogQuery),
        Result(LogResults),
        Refused(Failure),
        CompressedResult(CompressedPayload),
    }
    impl std::fmt::Debug for QueryMetrics {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum QueryMetrics {
        Request(MetricsQuery),
        Result(MetricResults),
        Refused(Failure),
    }
    impl std::fmt::Debug for ClusterPrepareOutput {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Chunk(_) => f.write_str("Chunk"),
                Self::Finished(_) => f.write_str("Finished"),
                Self::Failed(_) => f.write_str("Failed"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ClusterPrepareOutput {
        Request(DeploymentVersion),
        Chunk(Vec<u8>),
        Finished(Empty),
        Failed(Failure),
    }
    impl std::fmt::Debug for AcmeAttemptFailure {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum AcmeAttemptFailure {
        Request(ProposedWrite),
        Written(NodeReceipt),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for AcmeAttemptReport {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum AcmeAttemptReport {
        Request(ProposedWrite),
        Written(NodeReceipt),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for AcmeAttemptCertificate {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum AcmeAttemptCertificate {
        Request(Box<CertificateWrite>),
        Written(NodeReceipt),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for NodeReport {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum NodeReport {
        Request(ProposedWrite),
        Written(NodeReceipt),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for NodeStatus {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum NodeStatus {
        Request(ProposedWrite),
        Written(NodeReceipt),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for InstanceSession {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum InstanceSession {
        Request(ProposedWrite),
        Written(NodeReceipt),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for AcquireCustody {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Mint(_) => f.write_str("Mint"),
                Self::Join(_) => f.write_str("Join"),
                Self::RetryAfter(_) => f.write_str("RetryAfter"),
                Self::ConfirmMint(_) => f.write_str("ConfirmMint"),
                Self::Acquired(_) => f.write_str("Acquired"),
                Self::Refused(_) => f.write_str("Refused"),
                Self::ConfirmJoin(_) => f.write_str("ConfirmJoin"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum AcquireCustody {
        Request(AcquireRequest),
        Mint(core::MintOffer),
        Join(Box<JoinOffer>),
        RetryAfter(u32),
        ConfirmMint(MintConfirmation),
        Acquired(CustodySource),
        Refused(Failure),
        ConfirmJoin(JoinConfirmation),
    }
    impl std::fmt::Debug for TransferCustody {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum TransferCustody {
        Request(Box<TransferRequest>),
        Result(CustodyTransfer),
        Refused(Failure),
    }
    impl std::fmt::Debug for Contribute {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum Contribute {
        Request(Box<ContributionRequest>),
        Result(ReleaseContribution),
        Refused(Failure),
    }
    impl std::fmt::Debug for IngressKey {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum IngressKey {
        Request(Empty),
        Result(CustodyKeyContext),
        Refused(Failure),
    }
    impl std::fmt::Debug for AcquirePrimaryMaterial {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Material(_) => f.write_str("Material"),
                Self::RetryAfter(_) => f.write_str("RetryAfter"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum AcquirePrimaryMaterial {
        Request(KeyRequest),
        Material(KeyTransfer),
        RetryAfter(u32),
        Refused(Failure),
    }
    impl std::fmt::Debug for RewrapCustody {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Write(_) => f.write_str("Write"),
                Self::Declined(_) => f.write_str("Declined"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum RewrapCustody {
        Request(RewrapRequest),
        Write(ProposedWrite),
        Declined(Failure),
        Written(NodeReceipt),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for ReportInventory {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ReportInventory {
        Request(ProposedWrite),
        Written(NodeReceipt),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for ClusterSubscribe {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Hello(_) => f.write_str("Hello"),
                Self::Welcome(_) => f.write_str("Welcome"),
                Self::Resets(_) => f.write_str("Resets"),
                Self::Evicted(_) => f.write_str("Evicted"),
                Self::Closed(_) => f.write_str("Closed"),
                Self::Refused(_) => f.write_str("Refused"),
                Self::Replay(_) => f.write_str("Replay"),
                Self::Snapshot(_) => f.write_str("Snapshot"),
                Self::Update(_) => f.write_str("Update"),
                Self::CaughtUp(_) => f.write_str("CaughtUp"),
                Self::Full(_) => f.write_str("Full"),
                Self::Rebase(_) => f.write_str("Rebase"),
                Self::EntitySnapshot(_) => f.write_str("EntitySnapshot"),
                Self::EntityUpdate(_) => f.write_str("EntityUpdate"),
                Self::Connectivity(_) => f.write_str("Connectivity"),
                Self::Core(_) => f.write_str("Core"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum ClusterSubscribe {
        Hello(SubscriptionRequest),
        Welcome(SubscriptionOpening),
        Resets(Vec<StoreReset>),
        Evicted(Empty),
        Closed(Empty),
        Refused(Failure),
        Replay(ReplayBatch),
        Snapshot(wire::ProjectionFrame),
        Update(wire::ProjectionFrame),
        CaughtUp(u64),
        Full(std::sync::Arc<block::Block>),
        Rebase(wire::ControlSequence),
        EntitySnapshot(EntityFrame),
        EntityUpdate(Box<EntityUpdate>),
        Connectivity(wire::ClusterConnectivity),
        Core(wire::CoreStreamFrame),
    }
    impl std::fmt::Debug for PublishConnectivity {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Written(_) => f.write_str("Written"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum PublishConnectivity {
        Request(ProposedWrite),
        Written(NodeReceipt),
        Refused(wire::OperationError),
    }
    impl std::fmt::Debug for Distribute {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Snapshot(_) => f.write_str("Snapshot"),
                Self::Update(_) => f.write_str("Update"),
                Self::Alive(_) => f.write_str("Alive"),
                Self::Closed(_) => f.write_str("Closed"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum Distribute {
        Request(DistributionRequest),
        Snapshot(wire::ProjectionFrame),
        Update(wire::ProjectionFrame),
        Alive(Empty),
        Closed(Empty),
    }
    impl std::fmt::Debug for SourceCredential {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Request(_) => f.write_str("Request"),
                Self::Result(_) => f.write_str("Result"),
                Self::Refused(_) => f.write_str("Refused"),
            }
        }
    }
    #[derive(Clone, PartialEq)]
    pub enum SourceCredential {
        Request(Box<ReleaseRequest>),
        Result(InputRelease),
        Refused(Failure),
    }
}
