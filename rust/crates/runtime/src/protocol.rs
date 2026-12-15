//! Typed, in-process messages. Writes carry their operation ID into the log.
use crate::{Credential, Identity};
use crate::{assets, git, github, passkey};
use blocklog::TenantId;
use datamodel::entities::core::{AssetContent, AssetRef, ContainerSpecSource, SecretRef};
use datamodel::wire::{BlockFrame, ViewerMessage};
use datamodel::{
    block::MutationHeader,
    operation_id::{INTERNAL, client},
};
use engine::{Operation, Query, Result, account};
use std::sync::Arc;
#[derive(Debug)]
pub struct GenerateSecret {
    pub key: String,
    /// None: a system secret.
    pub space: Option<u64>,
    pub directory_id: Option<u64>,
    pub length: usize,
    pub include_symbols: bool,
}
#[derive(Debug)]
pub enum Versions {
    Repository {
        branches: Vec<String>,
        selected_branch: String,
        commits: Vec<git::Version>,
    },
    Image {
        tags: Vec<git::Version>,
    },
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ConnectionId {
    pub application: usize,
    pub id: u64,
}

/// Allocated by one application thread for an engine or service call. A subscription
/// keeps the same ID through its last notification.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RequestId(pub u64);

#[derive(Debug)]
pub struct Input {
    pub tenant: TenantId,
    pub connection: ConnectionId,
    pub message: Incoming,
}

#[derive(Debug)]
pub enum Incoming {
    Register,
    NodeConnected {
        node: u64,
        source: Option<std::net::IpAddr>,
    },
    NodeDisconnected {
        node: u64,
    },
    Request {
        id: RequestId,
        request: Request,
    },
    Disconnect,
}

impl Incoming {
    pub fn operation_id(&self) -> Option<u32> {
        match self {
            Self::Register | Self::Disconnect => None,
            Self::NodeConnected { .. } => Some(INTERNAL | 23),
            Self::NodeDisconnected { .. } => Some(INTERNAL | 24),
            Self::Request { request, .. } => Some(request.operation_id()),
        }
    }
}

/// Connection control has no request ID or authored event header.
#[derive(Debug)]
pub enum Output<I = RequestId> {
    Send {
        connection: ConnectionId,
        message: Message<I>,
    },
    Close {
        connection: ConnectionId,
    },
}

/// The application selects the engine call for an exchange. Private queries
/// have no corresponding opening on the client tunnel.
#[derive(Debug)]
pub enum Request {
    Observe(crate::Observation),
    ArchiveStatus,
    Node(crate::node::Call),
    MemberHello(datamodel::protocols::NodeHello),
    FollowProjection,
    NetworkStatus(datamodel::protocols::NetworkProgress),
    Cluster(crate::enrollment::Call),
    Root(crate::root::Call),
    Access(crate::access::Access),
    ResumeSession(Credential),
    AuthMethods,
    PasswordRecord(String),
    PasskeyRecord(Vec<u8>),
    StartPasskeyLogin,
    OwnRecord,
    Issue {
        revision: account::Revision,
        handle: String,
        hash: [u8; 32],
        key: Option<(Vec<u8>, Vec<u8>)>,
    },
    Account,
    Change(account::Change),
    DeploymentHistory(u64),
    RecentlyDeleted(engine::DeletedFilter),
    ResetNixStore(String),
    DeploymentSource(u64),
    AuthorizeImage,
    AuthorizeReleases,
    AuthorizeUpload,
    PrepareUpload,
    RegisterAsset(engine::assets::Upload, assets::Stored),
    Download(AssetRef),
    Reveal(SecretRef),
    CertificateData(SecretRef),
    Generate(GenerateSecret),
    Logout,
    /// None follows every committed block.
    StateSnapshot,
    SubscribeState,
    Subscribe {
        series: Option<u32>,
    },
    Unsubscribe {
        subscription: RequestId,
    },
    Query(Query),
    Write(Operation),
}

impl Request {
    /// The operation ID is independent of the request number and message tag.
    pub fn operation_id(&self) -> u32 {
        match self {
            Self::Cluster(call) => call.operation_id(),
            Self::Observe(q) => q.operation_id(),
            Self::ArchiveStatus => client::ARCHIVE_STATUS,
            Self::Node(call) => call.operation_id(),
            Self::NetworkStatus(_) => datamodel::operation_id::cluster::NETWORK_STATUS,
            Self::MemberHello(_) => datamodel::operation_id::cluster::CONNECT,
            Self::FollowProjection => datamodel::operation_id::cluster::FOLLOW_PROJECTION,
            Self::Root(call) => call.operation_id(),
            Self::Access(op) => op.operation_id(),
            Self::Write(op) => op.header.operation_id,
            Self::Query(query) => *query as u32,
            Self::ResumeSession(_) => client::RESUME_SESSION,
            Self::AuthMethods => client::AUTH_METHODS,
            Self::PasswordRecord(_) => INTERNAL | 3,
            Self::PasskeyRecord(_) => INTERNAL | 4,
            Self::StartPasskeyLogin => INTERNAL | 5,
            Self::OwnRecord => INTERNAL | 6,
            Self::Issue { key, .. } => {
                if key.is_some() {
                    client::PASSKEY_LOGIN
                } else {
                    client::PASSWORD_LOGIN
                }
            }
            Self::Account => client::ACCOUNT,
            Self::Change(change) => change.operation_id(),
            Self::DeploymentHistory(_) => client::DEPLOYMENT_HISTORY,
            Self::RecentlyDeleted(_) => client::RECENTLY_DELETED,
            Self::ResetNixStore(_) => client::RESET_NIX_STORE,
            Self::DeploymentSource(_) => INTERNAL | 7,
            Self::AuthorizeImage => INTERNAL | 8,
            Self::AuthorizeReleases => INTERNAL | 9,
            Self::AuthorizeUpload => INTERNAL | 10,
            Self::PrepareUpload => INTERNAL | 21,
            Self::RegisterAsset(..) => INTERNAL | 22,
            Self::Download(_) => INTERNAL | 11,
            Self::CertificateData(_) => INTERNAL | 15,
            Self::Reveal(_) => client::REVEAL_SECRET,
            Self::Generate(_) => client::GENERATE_SECRET,
            Self::Logout => client::LOGOUT,
            Self::StateSnapshot => client::STATE_SNAPSHOT,
            Self::SubscribeState => client::SUBSCRIBE_STATE,
            Self::Subscribe { .. } => client::SUBSCRIBE,
            Self::Unsubscribe { .. } => INTERNAL | 2,
        }
    }
}

#[derive(Debug)]
pub enum Message<I = RequestId> {
    Reply { id: I, result: Result<Reply> },
    Sidecars { id: I, state: Arc<ViewerMessage> },
    Update { id: I, state: Arc<ViewerMessage> },
    Committed { id: I, seq: u64 },
    End { id: I },
}

#[derive(Debug)]
pub enum Reply {
    Welcome(Box<datamodel::protocols::NodeWelcome>),
    Resets(Vec<datamodel::protocols::StoreReset>),
    Evicted,
    Projection(Box<projection::NodeFrame>),
    Plan(Box<crate::observability::Plan>),
    DeploymentLogs(Box<crate::observability::LogResults>),
    RunReport(Box<crate::observability::Report>),
    Metrics(Box<crate::observability::MetricResults>),
    ArchiveStatus(crate::archive::Summary),
    ChunksSync(crate::archive::SyncCounts),
    ChunksUploadWork(crate::archive::UploadWork),
    ChunksUploaded(u32),
    Candidates(Vec<crate::archive::Chunk>),
    NodeClock(i64),
    NodeReceipt(Vec<u64>),
    RuntimeInputs(crate::RuntimeInputs),
    GithubCredentials(Option<crate::RepositoryCredential>),
    ClusterCaFingerprint([u8; 32]),
    EnrollmentStatus(crate::enrollment::Status),
    RenewedCertificate(crate::pki::Certificate),
    // Private enrollment steps, consumed before reaching an external peer.
    ClusterCa(Vec<u8>, i64),
    ClusterSigner(crate::pki::Authority, i64),
    NodeInvite(u64),
    NodeSubmitted(Vec<MutationHeader>),
    RootRecords(Vec<datamodel::entities::core::RootKey>),
    Rotation(Vec<u64>, std::sync::Arc<crate::vault::Master>),
    RootAdmins(Vec<engine::root::Admin>),
    Unlocked {
        rotation_due: bool,
    },
    RootKey(Credential),
    LinkInfo(Option<String>),
    CreatedLink {
        id: u64,
        expires_at: i64,
        token: Credential,
    },
    PendingApproval(u64),
    AgentRequest {
        status: datamodel::entities::core::AgentSessionStatus,
        pickup_secret: Credential,
        approval_code: String,
        expires_at: i64,
    },
    Agent(crate::access::AgentCredential),
    AgentPickup {
        status: datamodel::entities::core::AgentSessionStatus,
        issued: Option<crate::access::AgentCredential>,
    },
    Enrollment(Box<crate::access::Enrollment>),
    Authenticated(Identity),
    SignedIn {
        identity: Identity,
        credential: Credential,
    },
    Methods {
        local_ca_available: bool,
        passkey_required: bool,
        passkey_enabled: bool,
    },
    LoginChallenge(Box<passkey::RequestChallengeResponse>),
    RegistrationChallenge(Box<passkey::CreationChallengeResponse>),
    Account(account::Account),
    Done,
    Releases(Vec<github::Release>),
    DeploymentHistory(engine::DeploymentChanges),
    RecentlyDeleted(engine::DeletedPage),
    Versions(Versions),
    Ready,
    Transfer(datamodel::protocols::TransferTicket),
    Chunk(Vec<u8>),
    UploadTarget(Box<(engine::assets::Upload, Option<assets::Bucket>)>),
    Stored(datamodel::protocols::StoredContent),
    Secret(Credential),
    CertificateData(Credential, i64),
    Certificate(::application::certificate::Check),
    // Private replies consumed by the exchange owner.
    Record(Option<account::Record>),
    Source(ContainerSpecSource, Option<Credential>),
    Asset(Box<(AssetContent, Option<assets::Bucket>)>),
    LoggedOut,
    Head(Option<u64>),
    Repository(crate::git::Findings),
    State(Arc<ViewerMessage>),
    Following(Arc<BlockFrame>),
    Subscribed(Option<u64>),
    Unsubscribed,
    Written {
        seq: u64,
        mutations: Vec<MutationHeader>,
        frame: Option<Arc<BlockFrame>>,
    },
    /// For the application thread only. None means no token is configured.
    GithubToken(Option<Credential>),
}
