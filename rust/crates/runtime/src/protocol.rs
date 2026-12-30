//! Typed, in-process messages. Writes carry their operation ID into the log.
use crate::{Credential, Identity, secrets::Purpose};
use crate::{assets, git, github, passkey};
use blocklog::TenantId;
use datamodel::entities::core::{AssetContent, AssetRef, ContainerSource, SecretRef};
use datamodel::protocols as p;
use datamodel::wire::{BlockFrame, ViewerMessage};
use datamodel::{
    block::MutationHeader,
    operation_id::{INTERNAL, client},
};
use engine::{Operation, Query, Result, account};
use std::{io, sync::Arc};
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
    /// Held by an opening of a client. Its presence marks the request as
    /// one external operation.
    pub charge: Option<crate::Charge>,
}

#[derive(Debug)]
pub enum Incoming {
    Replay(io::Result<p::ReplayBatch>),
    CheckedHello {
        id: RequestId,
        hello: p::SubscriptionRequest,
        matched: io::Result<bool>,
    },
    Drained(usize),
    Register,
    MemberAuthenticated {
        node: u64,
    },
    NodeConnected {
        node: u64,
        source: Option<std::net::IpAddr>,
    },
    NodeDisconnected {
        node: u64,
    },
    /// The answer of a holder to a transfer the engine asked for.
    Transferred {
        node: u64,
        key: u64,
        transfer: p::CustodyTransfer,
    },
    /// The write of a member for a share the reconciler asked it to seal.
    /// Its exchange stays open for the receipt.
    Rewrapped {
        node: u64,
        key: u64,
        exchange: crate::ExchangeId,
        write: p::ProposedWrite,
    },
    /// A member answered a request of the engine with nothing.
    Declined {
        node: u64,
        purpose: Purpose,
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
            Self::Register
            | Self::MemberAuthenticated { .. }
            | Self::Disconnect
            | Self::Replay(_)
            | Self::CheckedHello { .. }
            | Self::Drained(_) => None,
            Self::NodeConnected { .. } => Some(INTERNAL | 23),
            Self::NodeDisconnected { .. } => Some(INTERNAL | 24),
            Self::Rewrapped { .. }
            | Self::Declined {
                purpose: Purpose::Copy(_),
                ..
            } => Some(datamodel::operation_id::cluster::REWRAP_CUSTODY),
            Self::Transferred { .. } | Self::Declined { .. } => {
                Some(datamodel::operation_id::cluster::TRANSFER_CUSTODY)
            }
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
    Connect(datamodel::protocols::MemberHello),
    MemberSubscribe(datamodel::protocols::SubscriptionRequest),
    NetworkStatus(datamodel::protocols::NetworkProgress),
    Cluster(crate::enrollment::Call),
    Root(crate::root::Call),
    Access(crate::access::Access),
    ResumeSession(Credential),
    AuthMethods,
    KeyRecord(String, Vec<u8>),
    PasskeyRecord(Vec<u8>),
    StartLogin,
    Issue {
        revision: account::Revision,
        handle: String,
        hash: [u8; 32],
        key: u64,
        operation: u32,
    },
    Account,
    DeploymentHistory(u64),
    RecentlyDeleted(engine::DeletedFilter),
    ResetNixStore(String),
    DeploymentSource(u64),
    AuthorizeSource(Box<p::SourceCheck>),
    AuthorizeReleases,
    AuthorizeUpload,
    PrepareUpload,
    RegisterAsset(engine::assets::Upload, assets::Stored),
    Download(AssetRef),
    CustodialKey(datamodel::custody::Scope),
    Reveal(
        Box<p::ReleaseRequest>,
        Option<(u64, p::ReleaseContribution)>,
    ),
    Protected(Operation, Box<p::CustodialWriteParts>),
    CertificateData(SecretRef),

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
            Self::Connect(_) => datamodel::operation_id::cluster::CONNECT,
            Self::MemberSubscribe(_) => datamodel::operation_id::cluster::SUBSCRIBE,
            Self::Root(call) => call.operation_id(),
            Self::Access(op) => op.operation_id(),
            Self::Write(op) => op.header.operation_id,
            Self::Query(query) => *query as u32,
            Self::ResumeSession(_) => client::RESUME_SESSION,
            Self::AuthMethods => client::AUTH_METHODS,
            Self::KeyRecord(..) => INTERNAL | 3,
            Self::PasskeyRecord(_) => INTERNAL | 4,
            Self::StartLogin => INTERNAL | 5,
            Self::Issue { operation, .. } => *operation,
            Self::Account => client::ACCOUNT,
            Self::DeploymentHistory(_) => client::DEPLOYMENT_HISTORY,
            Self::RecentlyDeleted(_) => client::RECENTLY_DELETED,
            Self::ResetNixStore(_) => client::RESET_NIX_STORE,
            Self::DeploymentSource(_) => INTERNAL | 7,
            Self::AuthorizeSource(_) => INTERNAL | 8,
            Self::AuthorizeReleases => INTERNAL | 9,
            Self::AuthorizeUpload => INTERNAL | 10,
            Self::PrepareUpload => INTERNAL | 21,
            Self::RegisterAsset(..) => INTERNAL | 22,
            Self::Download(_) => INTERNAL | 11,
            Self::CertificateData(_) => INTERNAL | 15,
            Self::Reveal(..) => client::REVEAL_SECRET,
            Self::CustodialKey(_) => client::CUSTODIAL_KEY,
            Self::Protected(op, _) => op.header.operation_id,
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
    Welcome(Box<datamodel::protocols::SubscriptionOpening>),
    Rebase(Box<datamodel::wire::ControlSequence>),
    Resets(Vec<datamodel::protocols::StoreReset>),
    Evicted,
    NodeData(Box<crate::node_subscription::Delivery>),
    Plan(Box<crate::observability::Plan>),
    DeploymentLogs(crate::observability::LogResultsView),
    CompressedDeploymentLogs(crate::observability::CompressedPayloadView),
    RunReport(Box<crate::observability::Report>),
    Metrics(crate::observability::MetricResultsView),
    ArchiveStatus(crate::archive::Summary),
    ChunksSync(crate::archive::SyncCounts),
    ChunksUploadWork(crate::archive::UploadWork),
    ChunksUploaded(u32),
    Candidates(
        Option<(
            datamodel::entities::core::PositiveU32,
            Vec<crate::archive::Chunk>,
        )>,
    ),
    NodeClock(i64),
    NodeReceipt(Vec<u64>),
    RuntimeInputs(p::InputReleases),
    SourceCredential(Box<p::InputRelease>),
    EnrollmentStatus(crate::enrollment::Status),
    // Private enrollment steps, consumed before reaching an external peer.
    NodeInvite(u64),
    NodeSubmitted(Vec<MutationHeader>),
    RecoveryInventory(Box<p::RecoveryInventory>),
    RootAdmins(Vec<p::RootAdmin>),
    ClusterBootstrap(Box<p::ClusterBootstrap>),
    ControlStatus(Box<p::ControlStatusReport>),
    RecoveryCopies(Box<p::RecoveryCopyList>),
    AgentRequest {
        status: datamodel::entities::reported::AgentSessionStatus,
        pickup_secret: Credential,
        credential: Credential,
        approval_code: String,
        expires_at: i64,
    },
    AgentPickup {
        status: datamodel::entities::reported::AgentSessionStatus,
        cluster: [u8; 32],
        pending_key: Option<datamodel::entities::core::AgentSigningKey>,
        issued_at: i64,
    },
    Authenticated(Identity),
    SignedIn {
        identity: Identity,
        credential: Credential,
    },
    Methods {
        admin: Option<datamodel::protocols::AdminContext>,
        local_ca_available: bool,
        passkey_enabled: bool,
    },
    LoginChallenge(Box<passkey::RequestChallengeResponse>),
    KeyChallenge(p::KeyChallenge),
    Account(account::Account),
    /// Flush confirmation before closing a self-revoked tunnel.
    SelfRevoked(Box<BlockFrame>),
    RedemptionContext(Box<datamodel::protocols::RedemptionContext>),
    SignedParent(u64),
    LinkKey(u64),
    LockedUser(u64),
    Done,
    Releases(Vec<github::Release>),
    DeploymentHistory(engine::DeploymentChanges),
    RecentlyDeleted(engine::DeletedPage),
    Versions(Versions),
    Ready,
    Transfer(datamodel::protocols::TransferTicket),
    Chunk(datamodel::views::Buffer),
    UploadTarget(Box<(engine::assets::Upload, Option<assets::Bucket>)>),
    Stored(datamodel::protocols::StoredContent),
    CustodialKey(p::CustodyKeyContext),
    IngressKey(p::CustodyKeyContext),
    PrimaryMaterial(Box<p::messages::AcquirePrimaryMaterial>),
    MintOffer(Box<datamodel::entities::core::MintOffer>),
    JoinOffer(Box<p::JoinOffer>),
    RetryCustody(u32),
    /// Nothing is sent yet. The request waits for an answer of the root.
    Parked(Box<p::TransferRequest>),
    CustodyRestore(Box<p::CustodyRestoreStatus>),
    ConfirmedCustody(p::CustodySource),
    Secret(p::ReleasedValue),
    CertificateData(Credential, i64),
    Certificate(::application::certificate::Check),
    // Private replies consumed by the exchange owner.
    LoginRecord(account::LoginRecord),
    Source(ContainerSource, Option<Credential>),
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
    DiscoveryCredential(Option<Credential>),
}
