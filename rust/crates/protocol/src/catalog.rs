// @generated from datamodel by protocol/generate.py. Do not edit.
use super::*;
use datamodel::views::messages as view;
catalog! {
    Head = client::HEAD [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ResumeSession = client::RESUME_SESSION [Request = 1, Authenticated = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Authenticated => end,
        Processing Server Refused => end,
    }
    Logout = client::LOGOUT [Request = 1, LoggedOut = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server LoggedOut => end,
        Processing Server Refused => end,
    }
    Subscribe = client::SUBSCRIBE [Request = 1, Subscribed = 2, Committed = 3, Stop = 4, Stopped = 5, Refused = 6] {
        start Client Request => Opening,
        Opening Server Subscribed => Following,
        Opening Server Refused => end,
        Following Server Committed => Following,
        Following Client Stop => Stopping,
        Following Server Stopped => end,
        Stopping Server Committed => Stopping,
        Stopping Server Stopped => end,
    }
    PasskeyLogin = client::PASSKEY_LOGIN [Begin = 1, Challenge = 2, Proof = 3, Authenticated = 4, Refused = 5] {
        start Client Begin => Starting,
        Starting Server Challenge => AwaitingProof,
        Starting Server Refused => end,
        AwaitingProof Client Proof => Verifying,
        Verifying Server Authenticated => end,
        Verifying Server Refused => end,
    }
    DeploymentHistory = client::DEPLOYMENT_HISTORY [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    AuthMethods = client::AUTH_METHODS [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RevokeSession = client::REVOKE_SESSION [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    Account = client::ACCOUNT [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RootAdmins = client::ROOT_ADMINS [Begin = 1, Challenge = 2, Proof = 3, Result = 4, Refused = 5] {
        start Client Begin => Starting,
        Starting Server Challenge => AwaitingProof,
        Starting Server Refused => end,
        AwaitingProof Client Proof => Verifying,
        Verifying Server Result => end,
        Verifying Server Refused => end,
    }
    RecoverRootAdmin = client::RECOVER_ROOT_ADMIN [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RequestAgentSession = client::REQUEST_AGENT_SESSION [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    CollectAgentSession = client::COLLECT_AGENT_SESSION [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RevokeAgentSession = client::REVOKE_AGENT_SESSION [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    EntityWrites = client::ENTITY_WRITES [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    StateSnapshot = client::STATE_SNAPSHOT [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    SubscribeState = client::SUBSCRIBE_STATE [Request = 1, Sidecars = 2, Snapshot = 3, Update = 4, Stopped = 5, Refused = 6, Stop = 7] {
        start Client Request => Opening,
        Opening Server Sidecars => Opening,
        Opening Server Snapshot => Following,
        Opening Server Refused => end,
        Following Server Update => Following,
        Following Client Stop => Stopping,
        Following Server Stopped => end,
        Stopping Server Update => Stopping,
        Stopping Server Stopped => end,
    }
    RecentlyDeleted = client::RECENTLY_DELETED [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    DeploymentVersions = client::DEPLOYMENT_VERSIONS [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ResetNixStore = client::RESET_NIX_STORE [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ValidateRepository = client::VALIDATE_REPOSITORY [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    Releases = client::RELEASES [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ArchiveStatus = client::ARCHIVE_STATUS [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    DeploymentLogs = client::DEPLOYMENT_LOGS [Request = 1, Result = 2, Refused = 3, CompressedResult = 4] {
        start Client Request => Processing,
        Processing Server CompressedResult => end,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RunReport = client::RUN_REPORT [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    PrepareOutput = client::PREPARE_OUTPUT [Request = 1, Chunk = 2, Finished = 3, Failed = 4] {
        start Client Request => Streaming,
        Streaming Server Chunk => Streaming,
        Streaming Server Finished => end,
        Streaming Server Failed => end,
    }
    Metrics = client::METRICS [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    DownloadAsset = client::DOWNLOAD_ASSET [Request = 1, Ready = 2, Finished = 3, Failed = 4] {
        start Client Request => Opening,
        Opening Server Ready => Streaming,
        Opening Server Failed => end,
        Streaming Server Finished => end,
        Streaming Server Failed => end,
    }
    UploadAsset = client::UPLOAD_ASSET [Begin = 1, Ready = 2, Stored = 3, Refused = 4] {
        start Client Begin => Opening,
        Opening Server Ready => Storing,
        Opening Server Refused => end,
        Storing Server Stored => end,
        Storing Server Refused => end,
    }
    RevealSecret = client::REVEAL_SECRET [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    CheckCertificate = client::CHECK_CERTIFICATE [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    EnrollmentRequest = client::ENROLLMENT_REQUEST [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    EnrollmentStatus = client::ENROLLMENT_STATUS [Request = 1, Unknown = 2, Pending = 3, Rejected = 4, Accepted = 5, Refused = 6] {
        start Client Request => Checking,
        Checking Server Unknown => end,
        Checking Server Pending => end,
        Checking Server Rejected => end,
        Checking Server Accepted => end,
        Checking Server Refused => end,
    }
    DeploymentMove = client::DEPLOYMENT_MOVE [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    PlainValueMove = client::PLAIN_VALUE_MOVE [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    AssetMove = client::ASSET_MOVE [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    SecretValue = client::SECRET_VALUE [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    SecretMove = client::SECRET_MOVE [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    UserApproval = client::USER_APPROVAL [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    CustodialKey = client::CUSTODIAL_KEY [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    EnableWrites = client::ENABLE_WRITES [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    RevokeUserSigningKey = client::REVOKE_USER_SIGNING_KEY [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    RevokeUserKey = client::REVOKE_USER_KEY [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    RegisterUserKey = client::REGISTER_USER_KEY [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    AdmitAdmin = client::ADMIT_ADMIN [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    CheckSignedLink = client::CHECK_SIGNED_LINK [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    CreateSignedLink = client::CREATE_SIGNED_LINK [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    SubmitSignedLink = client::SUBMIT_SIGNED_LINK [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RegisterLinkKey = client::REGISTER_LINK_KEY [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ApproveAgentKey = client::APPROVE_AGENT_KEY [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    RevokeAgentSigningKey = client::REVOKE_AGENT_SIGNING_KEY [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    RevokeLink = client::REVOKE_LINK [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    KeyLogin = client::KEY_LOGIN [Begin = 1, Challenge = 2, Proof = 3, Authenticated = 4, Refused = 5] {
        start Client Begin => Starting,
        Starting Server Challenge => AwaitingProof,
        Starting Server Refused => end,
        AwaitingProof Client Proof => Verifying,
        Verifying Server Authenticated => end,
        Verifying Server Refused => end,
    }
    RootRecovery = client::ROOT_RECOVERY [Begin = 1, Challenge = 2, Proof = 3, Result = 4, Refused = 5] {
        start Client Begin => Starting,
        Starting Server Challenge => AwaitingProof,
        Starting Server Refused => end,
        AwaitingProof Client Proof => Verifying,
        Verifying Server Result => end,
        Verifying Server Refused => end,
    }
    RotateCustodialKeys = client::ROTATE_CUSTODIAL_KEYS [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    RestoreCustody = client::RESTORE_CUSTODY [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    SubmitControl = client::SUBMIT_CONTROL [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RotateGuardKey = client::ROTATE_GUARD_KEY [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    RecoveryCopies = client::RECOVERY_COPIES [Begin = 1, Challenge = 2, Proof = 3, Result = 4, Refused = 5] {
        start Client Begin => Starting,
        Starting Server Challenge => AwaitingProof,
        Starting Server Refused => end,
        AwaitingProof Client Proof => Verifying,
        Verifying Server Result => end,
        Verifying Server Refused => end,
    }
    RewrapRecovery = client::REWRAP_RECOVERY [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RetireRecoveryCopies = client::RETIRE_RECOVERY_COPIES [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ControlStatus = client::CONTROL_STATUS [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ReadControl = client::READ_CONTROL [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    Asset = cluster::ASSET [Request = 1, Ready = 2, Finished = 3, Failed = 4] {
        start Client Request => Opening,
        Opening Server Ready => Streaming,
        Opening Server Failed => end,
        Streaming Server Finished => end,
        Streaming Server Failed => end,
    }
    RuntimeInputs = cluster::RUNTIME_INPUTS [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ChunksSync = cluster::CHUNKS_SYNC [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ChunksUploadWork = cluster::CHUNKS_UPLOAD_WORK [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ChunksUploaded = cluster::CHUNKS_UPLOADED [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    Connect = cluster::CONNECT [Hello = 1, Welcome = 2, Refused = 3] {
        start Client Hello => Opening,
        Opening Server Welcome => end,
        Opening Server Refused => end,
    }
    InstanceStatuses = cluster::INSTANCE_STATUSES [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    NetworkStatus = cluster::NETWORK_STATUS [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    QueryLogs = cluster::QUERY_LOGS [Request = 1, Result = 2, Refused = 3, CompressedResult = 4] {
        start Server Request => Processing,
        Processing Client CompressedResult => end,
        Processing Client Result => end,
        Processing Client Refused => end,
    }
    QueryMetrics = cluster::QUERY_METRICS [Request = 1, Result = 2, Refused = 3] {
        start Server Request => Processing,
        Processing Client Result => end,
        Processing Client Refused => end,
    }
    ClusterPrepareOutput = cluster::PREPARE_OUTPUT [Request = 1, Chunk = 2, Finished = 3, Failed = 4] {
        start Server Request => Streaming,
        Streaming Client Chunk => Streaming,
        Streaming Client Finished => end,
        Streaming Client Failed => end,
    }
    AcmeAttemptFailure = cluster::ACME_ATTEMPT_FAILURE [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    AcmeAttemptReport = cluster::ACME_ATTEMPT_REPORT [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    AcmeAttemptCertificate = cluster::ACME_ATTEMPT_CERTIFICATE [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    NodeReport = cluster::NODE_REPORT [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    NodeStatus = cluster::NODE_STATUS [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    InstanceSession = cluster::INSTANCE_SESSION [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    AcquireCustody = cluster::ACQUIRE_CUSTODY [Request = 1, Mint = 2, Join = 3, RetryAfter = 4, ConfirmMint = 5, Acquired = 6, Refused = 7, ConfirmJoin = 8] {
        start Client Request => Negotiating,
        Negotiating Server Mint => Minting,
        Negotiating Server Join => Joining,
        Negotiating Server RetryAfter => end,
        Negotiating Server Refused => end,
        Minting Client ConfirmMint => Committing,
        Joining Client ConfirmJoin => Committing,
        Committing Server Acquired => end,
        Committing Server Refused => end,
    }
    TransferCustody = cluster::TRANSFER_CUSTODY [Request = 1, Result = 2, Refused = 3] {
        start Server Request => Processing,
        Processing Client Result => end,
        Processing Client Refused => end,
    }
    Contribute = cluster::CONTRIBUTE [Request = 1, Result = 2, Refused = 3] {
        start Server Request => Processing,
        Processing Client Result => end,
        Processing Client Refused => end,
    }
    IngressKey = cluster::INGRESS_KEY [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    AcquirePrimaryMaterial = cluster::ACQUIRE_PRIMARY_MATERIAL [Request = 1, Material = 2, RetryAfter = 6, Refused = 7] {
        start Client Request => Checking,
        Checking Server Material => end,
        Checking Server RetryAfter => end,
        Checking Server Refused => end,
    }
    RewrapCustody = cluster::REWRAP_CUSTODY [Request = 1, Write = 2, Declined = 3, Written = 4, Refused = 5] {
        start Server Request => Sealing,
        Sealing Client Write => Committing,
        Sealing Client Declined => end,
        Committing Server Written => end,
        Committing Server Refused => end,
    }
    ReportInventory = cluster::REPORT_INVENTORY [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    ClusterSubscribe = cluster::SUBSCRIBE [Hello = 1, Welcome = 2, Resets = 3, Evicted = 4, Closed = 5, Refused = 6, Replay = 7, Snapshot = 8, Update = 9, CaughtUp = 10, Full = 11, Rebase = 12, EntitySnapshot = 13, EntityUpdate = 14, Connectivity = 15, Core = 16] {
        start Client Hello => Opening,
        Opening Server Welcome => Connected,
        Opening Server Refused => end,
        Opening Server Rebase => end,
        Connected Server Connectivity => Connected,
        Connected Server Resets => Connected,
        Connected Server Replay => Connected,
        Connected Server Snapshot => Connected,
        Connected Server Update => Connected,
        Connected Server CaughtUp => Connected,
        Connected Server Full => Connected,
        Connected Server Core => Connected,
        Connected Server EntitySnapshot => Connected,
        Connected Server EntityUpdate => Connected,
        Connected Server Evicted => end,
        Connected Server Closed => end,
    }
    PublishConnectivity = cluster::PUBLISH_CONNECTIVITY [Request = 1, Written = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    Distribute = cluster::DISTRIBUTE [Request = 1, Snapshot = 2, Update = 3, Alive = 4, Closed = 5] {
        start Client Request => Opening,
        Opening Server Snapshot => Live,
        Opening Server Closed => end,
        Live Server Update => Live,
        Live Server Alive => Live,
        Live Server Closed => end,
    }
    SourceCredential = cluster::SOURCE_CREDENTIAL [Request = 1, Result = 2, Refused = 3] {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
}
impl Message {
    pub fn refused(operation: u32, error: payload::Failure) -> Option<Self> {
        match operation {
            client::HEAD => Some(Self::Head(msg::Head::Refused(error))),
            client::RESUME_SESSION => Some(Self::ResumeSession(msg::ResumeSession::Refused(error))),
            client::LOGOUT => Some(Self::Logout(msg::Logout::Refused(error))),
            client::SUBSCRIBE => Some(Self::Subscribe(msg::Subscribe::Refused(error))),
            client::PASSKEY_LOGIN => Some(Self::PasskeyLogin(msg::PasskeyLogin::Refused(error))),
            client::DEPLOYMENT_HISTORY => Some(Self::DeploymentHistory(
                msg::DeploymentHistory::Refused(error),
            )),
            client::AUTH_METHODS => Some(Self::AuthMethods(msg::AuthMethods::Refused(error))),
            client::ACCOUNT => Some(Self::Account(msg::Account::Refused(error))),
            client::ROOT_ADMINS => Some(Self::RootAdmins(msg::RootAdmins::Refused(error))),
            client::RECOVER_ROOT_ADMIN => Some(Self::RecoverRootAdmin(
                msg::RecoverRootAdmin::Refused(error),
            )),
            client::REQUEST_AGENT_SESSION => Some(Self::RequestAgentSession(
                msg::RequestAgentSession::Refused(error),
            )),
            client::COLLECT_AGENT_SESSION => Some(Self::CollectAgentSession(
                msg::CollectAgentSession::Refused(error),
            )),
            client::STATE_SNAPSHOT => Some(Self::StateSnapshot(msg::StateSnapshot::Refused(error))),
            client::SUBSCRIBE_STATE => {
                Some(Self::SubscribeState(msg::SubscribeState::Refused(error)))
            }
            client::RECENTLY_DELETED => {
                Some(Self::RecentlyDeleted(msg::RecentlyDeleted::Refused(error)))
            }
            client::DEPLOYMENT_VERSIONS => Some(Self::DeploymentVersions(
                msg::DeploymentVersions::Refused(error),
            )),
            client::RESET_NIX_STORE => {
                Some(Self::ResetNixStore(msg::ResetNixStore::Refused(error)))
            }
            client::VALIDATE_REPOSITORY => Some(Self::ValidateRepository(
                msg::ValidateRepository::Refused(error),
            )),
            client::RELEASES => Some(Self::Releases(msg::Releases::Refused(error))),
            client::ARCHIVE_STATUS => Some(Self::ArchiveStatus(msg::ArchiveStatus::Refused(error))),
            client::DEPLOYMENT_LOGS => {
                Some(Self::DeploymentLogs(msg::DeploymentLogs::Refused(error)))
            }
            client::RUN_REPORT => Some(Self::RunReport(msg::RunReport::Refused(error))),
            client::PREPARE_OUTPUT => Some(Self::PrepareOutput(msg::PrepareOutput::Failed(error))),
            client::METRICS => Some(Self::Metrics(msg::Metrics::Refused(error))),
            client::DOWNLOAD_ASSET => Some(Self::DownloadAsset(msg::DownloadAsset::Failed(error))),
            client::UPLOAD_ASSET => Some(Self::UploadAsset(msg::UploadAsset::Refused(error))),
            client::REVEAL_SECRET => Some(Self::RevealSecret(msg::RevealSecret::Refused(error))),
            client::CHECK_CERTIFICATE => Some(Self::CheckCertificate(
                msg::CheckCertificate::Refused(error),
            )),
            client::ENROLLMENT_STATUS => Some(Self::EnrollmentStatus(
                msg::EnrollmentStatus::Refused(error),
            )),
            client::CUSTODIAL_KEY => Some(Self::CustodialKey(msg::CustodialKey::Refused(error))),
            client::ADMIT_ADMIN => Some(Self::AdmitAdmin(msg::AdmitAdmin::Refused(error))),
            client::CHECK_SIGNED_LINK => {
                Some(Self::CheckSignedLink(msg::CheckSignedLink::Refused(error)))
            }
            client::CREATE_SIGNED_LINK => Some(Self::CreateSignedLink(
                msg::CreateSignedLink::Refused(error),
            )),
            client::SUBMIT_SIGNED_LINK => Some(Self::SubmitSignedLink(
                msg::SubmitSignedLink::Refused(error),
            )),
            client::REGISTER_LINK_KEY => {
                Some(Self::RegisterLinkKey(msg::RegisterLinkKey::Refused(error)))
            }
            client::KEY_LOGIN => Some(Self::KeyLogin(msg::KeyLogin::Refused(error))),
            client::ROOT_RECOVERY => Some(Self::RootRecovery(msg::RootRecovery::Refused(error))),
            client::RESTORE_CUSTODY => {
                Some(Self::RestoreCustody(msg::RestoreCustody::Refused(error)))
            }
            client::SUBMIT_CONTROL => Some(Self::SubmitControl(msg::SubmitControl::Refused(error))),
            client::RECOVERY_COPIES => {
                Some(Self::RecoveryCopies(msg::RecoveryCopies::Refused(error)))
            }
            client::REWRAP_RECOVERY => {
                Some(Self::RewrapRecovery(msg::RewrapRecovery::Refused(error)))
            }
            client::RETIRE_RECOVERY_COPIES => Some(Self::RetireRecoveryCopies(
                msg::RetireRecoveryCopies::Refused(error),
            )),
            client::CONTROL_STATUS => Some(Self::ControlStatus(msg::ControlStatus::Refused(error))),
            client::READ_CONTROL => Some(Self::ReadControl(msg::ReadControl::Refused(error))),
            cluster::ASSET => Some(Self::Asset(msg::Asset::Failed(error))),
            cluster::RUNTIME_INPUTS => {
                Some(Self::RuntimeInputs(msg::RuntimeInputs::Refused(error)))
            }
            cluster::CHUNKS_SYNC => Some(Self::ChunksSync(msg::ChunksSync::Refused(error))),
            cluster::CHUNKS_UPLOAD_WORK => Some(Self::ChunksUploadWork(
                msg::ChunksUploadWork::Refused(error),
            )),
            cluster::CHUNKS_UPLOADED => {
                Some(Self::ChunksUploaded(msg::ChunksUploaded::Refused(error)))
            }
            cluster::CONNECT => Some(Self::Connect(msg::Connect::Refused(error))),
            cluster::NETWORK_STATUS => {
                Some(Self::NetworkStatus(msg::NetworkStatus::Refused(error)))
            }
            cluster::QUERY_LOGS => Some(Self::QueryLogs(msg::QueryLogs::Refused(error))),
            cluster::QUERY_METRICS => Some(Self::QueryMetrics(msg::QueryMetrics::Refused(error))),
            cluster::PREPARE_OUTPUT => Some(Self::ClusterPrepareOutput(
                msg::ClusterPrepareOutput::Failed(error),
            )),
            cluster::ACQUIRE_CUSTODY => {
                Some(Self::AcquireCustody(msg::AcquireCustody::Refused(error)))
            }
            cluster::TRANSFER_CUSTODY => {
                Some(Self::TransferCustody(msg::TransferCustody::Refused(error)))
            }
            cluster::CONTRIBUTE => Some(Self::Contribute(msg::Contribute::Refused(error))),
            cluster::INGRESS_KEY => Some(Self::IngressKey(msg::IngressKey::Refused(error))),
            cluster::ACQUIRE_PRIMARY_MATERIAL => Some(Self::AcquirePrimaryMaterial(
                msg::AcquirePrimaryMaterial::Refused(error),
            )),
            cluster::REWRAP_CUSTODY => {
                Some(Self::RewrapCustody(msg::RewrapCustody::Declined(error)))
            }
            cluster::SUBSCRIBE => Some(Self::ClusterSubscribe(msg::ClusterSubscribe::Refused(
                error,
            ))),
            cluster::SOURCE_CREDENTIAL => Some(Self::SourceCredential(
                msg::SourceCredential::Refused(error),
            )),
            _ => None,
        }
    }
    pub fn rejected(operation: u32, error: datamodel::wire::OperationError) -> Option<Self> {
        match operation {
            client::REVOKE_SESSION => Some(Self::RevokeSession(msg::RevokeSession::Refused(error))),
            client::REVOKE_AGENT_SESSION => Some(Self::RevokeAgentSession(
                msg::RevokeAgentSession::Refused(error),
            )),
            client::ENTITY_WRITES => Some(Self::EntityWrites(msg::EntityWrites::Refused(error))),
            client::ENROLLMENT_REQUEST => Some(Self::EnrollmentRequest(
                msg::EnrollmentRequest::Refused(error),
            )),
            client::DEPLOYMENT_MOVE => {
                Some(Self::DeploymentMove(msg::DeploymentMove::Refused(error)))
            }
            client::PLAIN_VALUE_MOVE => {
                Some(Self::PlainValueMove(msg::PlainValueMove::Refused(error)))
            }
            client::ASSET_MOVE => Some(Self::AssetMove(msg::AssetMove::Refused(error))),
            client::SECRET_VALUE => Some(Self::SecretValue(msg::SecretValue::Refused(error))),
            client::SECRET_MOVE => Some(Self::SecretMove(msg::SecretMove::Refused(error))),
            client::USER_APPROVAL => Some(Self::UserApproval(msg::UserApproval::Refused(error))),
            client::ENABLE_WRITES => Some(Self::EnableWrites(msg::EnableWrites::Refused(error))),
            client::REVOKE_USER_SIGNING_KEY => Some(Self::RevokeUserSigningKey(
                msg::RevokeUserSigningKey::Refused(error),
            )),
            client::REVOKE_USER_KEY => {
                Some(Self::RevokeUserKey(msg::RevokeUserKey::Refused(error)))
            }
            client::REGISTER_USER_KEY => {
                Some(Self::RegisterUserKey(msg::RegisterUserKey::Refused(error)))
            }
            client::APPROVE_AGENT_KEY => {
                Some(Self::ApproveAgentKey(msg::ApproveAgentKey::Refused(error)))
            }
            client::REVOKE_AGENT_SIGNING_KEY => Some(Self::RevokeAgentSigningKey(
                msg::RevokeAgentSigningKey::Refused(error),
            )),
            client::REVOKE_LINK => Some(Self::RevokeLink(msg::RevokeLink::Refused(error))),
            client::ROTATE_CUSTODIAL_KEYS => Some(Self::RotateCustodialKeys(
                msg::RotateCustodialKeys::Refused(error),
            )),
            client::ROTATE_GUARD_KEY => {
                Some(Self::RotateGuardKey(msg::RotateGuardKey::Refused(error)))
            }
            cluster::INSTANCE_STATUSES => Some(Self::InstanceStatuses(
                msg::InstanceStatuses::Refused(error),
            )),
            cluster::ACME_ATTEMPT_FAILURE => Some(Self::AcmeAttemptFailure(
                msg::AcmeAttemptFailure::Refused(error),
            )),
            cluster::ACME_ATTEMPT_REPORT => Some(Self::AcmeAttemptReport(
                msg::AcmeAttemptReport::Refused(error),
            )),
            cluster::ACME_ATTEMPT_CERTIFICATE => Some(Self::AcmeAttemptCertificate(
                msg::AcmeAttemptCertificate::Refused(error),
            )),
            cluster::NODE_REPORT => Some(Self::NodeReport(msg::NodeReport::Refused(error))),
            cluster::NODE_STATUS => Some(Self::NodeStatus(msg::NodeStatus::Refused(error))),
            cluster::INSTANCE_SESSION => {
                Some(Self::InstanceSession(msg::InstanceSession::Refused(error)))
            }
            cluster::REWRAP_CUSTODY => {
                Some(Self::RewrapCustody(msg::RewrapCustody::Refused(error)))
            }
            cluster::REPORT_INVENTORY => {
                Some(Self::ReportInventory(msg::ReportInventory::Refused(error)))
            }
            cluster::PUBLISH_CONNECTIVITY => Some(Self::PublishConnectivity(
                msg::PublishConnectivity::Refused(error),
            )),
            _ => None,
        }
    }
}
/// The message of a peer, read where it arrived. An operation that no peer
/// sends a message of has no arm.
#[derive(Clone, Debug)]
pub enum Received<'a> {
    Head(view::HeadView<'a>),
    ResumeSession(view::ResumeSessionView<'a>),
    Logout(view::LogoutView<'a>),
    Subscribe(view::SubscribeView<'a>),
    PasskeyLogin(view::PasskeyLoginView<'a>),
    DeploymentHistory(view::DeploymentHistoryView<'a>),
    AuthMethods(view::AuthMethodsView<'a>),
    RevokeSession(view::RevokeSessionView<'a>),
    Account(view::AccountView<'a>),
    RootAdmins(view::RootAdminsView<'a>),
    RecoverRootAdmin(view::RecoverRootAdminView<'a>),
    RequestAgentSession(view::RequestAgentSessionView<'a>),
    CollectAgentSession(view::CollectAgentSessionView<'a>),
    RevokeAgentSession(view::RevokeAgentSessionView<'a>),
    EntityWrites(view::EntityWritesView<'a>),
    StateSnapshot(view::StateSnapshotView<'a>),
    SubscribeState(view::SubscribeStateView<'a>),
    RecentlyDeleted(view::RecentlyDeletedView<'a>),
    DeploymentVersions(view::DeploymentVersionsView<'a>),
    ResetNixStore(view::ResetNixStoreView<'a>),
    ValidateRepository(view::ValidateRepositoryView<'a>),
    Releases(view::ReleasesView<'a>),
    ArchiveStatus(view::ArchiveStatusView<'a>),
    DeploymentLogs(view::DeploymentLogsView<'a>),
    RunReport(view::RunReportView<'a>),
    PrepareOutput(view::PrepareOutputView<'a>),
    Metrics(view::MetricsView<'a>),
    DownloadAsset(view::DownloadAssetView<'a>),
    UploadAsset(view::UploadAssetView<'a>),
    RevealSecret(view::RevealSecretView<'a>),
    CheckCertificate(view::CheckCertificateView<'a>),
    EnrollmentRequest(view::EnrollmentRequestView<'a>),
    EnrollmentStatus(view::EnrollmentStatusView<'a>),
    DeploymentMove(view::DeploymentMoveView<'a>),
    PlainValueMove(view::PlainValueMoveView<'a>),
    AssetMove(view::AssetMoveView<'a>),
    SecretValue(view::SecretValueView<'a>),
    SecretMove(view::SecretMoveView<'a>),
    UserApproval(view::UserApprovalView<'a>),
    CustodialKey(view::CustodialKeyView<'a>),
    EnableWrites(view::EnableWritesView<'a>),
    RevokeUserSigningKey(view::RevokeUserSigningKeyView<'a>),
    RevokeUserKey(view::RevokeUserKeyView<'a>),
    RegisterUserKey(view::RegisterUserKeyView<'a>),
    AdmitAdmin(view::AdmitAdminView<'a>),
    CheckSignedLink(view::CheckSignedLinkView<'a>),
    CreateSignedLink(view::CreateSignedLinkView<'a>),
    SubmitSignedLink(view::SubmitSignedLinkView<'a>),
    RegisterLinkKey(view::RegisterLinkKeyView<'a>),
    ApproveAgentKey(view::ApproveAgentKeyView<'a>),
    RevokeAgentSigningKey(view::RevokeAgentSigningKeyView<'a>),
    RevokeLink(view::RevokeLinkView<'a>),
    KeyLogin(view::KeyLoginView<'a>),
    RootRecovery(view::RootRecoveryView<'a>),
    RotateCustodialKeys(view::RotateCustodialKeysView<'a>),
    RestoreCustody(view::RestoreCustodyView<'a>),
    SubmitControl(view::SubmitControlView<'a>),
    RotateGuardKey(view::RotateGuardKeyView<'a>),
    RecoveryCopies(view::RecoveryCopiesView<'a>),
    RewrapRecovery(view::RewrapRecoveryView<'a>),
    RetireRecoveryCopies(view::RetireRecoveryCopiesView<'a>),
    ControlStatus(view::ControlStatusView<'a>),
    ReadControl(view::ReadControlView<'a>),
    Asset(view::AssetView<'a>),
    RuntimeInputs(view::RuntimeInputsView<'a>),
    ChunksSync(view::ChunksSyncView<'a>),
    ChunksUploadWork(view::ChunksUploadWorkView<'a>),
    ChunksUploaded(view::ChunksUploadedView<'a>),
    Connect(view::ConnectView<'a>),
    InstanceStatuses(view::InstanceStatusesView<'a>),
    NetworkStatus(view::NetworkStatusView<'a>),
    QueryLogs(view::QueryLogsView<'a>),
    QueryMetrics(view::QueryMetricsView<'a>),
    ClusterPrepareOutput(view::ClusterPrepareOutputView<'a>),
    AcmeAttemptFailure(view::AcmeAttemptFailureView<'a>),
    AcmeAttemptReport(view::AcmeAttemptReportView<'a>),
    AcmeAttemptCertificate(view::AcmeAttemptCertificateView<'a>),
    NodeReport(view::NodeReportView<'a>),
    NodeStatus(view::NodeStatusView<'a>),
    InstanceSession(view::InstanceSessionView<'a>),
    AcquireCustody(view::AcquireCustodyView<'a>),
    TransferCustody(view::TransferCustodyView<'a>),
    Contribute(view::ContributeView<'a>),
    IngressKey(view::IngressKeyView<'a>),
    AcquirePrimaryMaterial(view::AcquirePrimaryMaterialView<'a>),
    RewrapCustody(view::RewrapCustodyView<'a>),
    ReportInventory(view::ReportInventoryView<'a>),
    ClusterSubscribe(view::ClusterSubscribeView<'a>),
    PublishConnectivity(view::PublishConnectivityView<'a>),
    Distribute(view::DistributeView<'a>),
    SourceCredential(view::SourceCredentialView<'a>),
}
impl<'a> Received<'a> {
    /// Validate the message of the operation. The exchange graph has accepted its tag.
    pub fn validate(operation: u32, body: &'a [u8]) -> Result<Self, Error> {
        match operation {
            client::HEAD => Ok(Self::Head(view::HeadView::validate(body)?)),
            client::RESUME_SESSION => Ok(Self::ResumeSession(view::ResumeSessionView::validate(
                body,
            )?)),
            client::LOGOUT => Ok(Self::Logout(view::LogoutView::validate(body)?)),
            client::SUBSCRIBE => Ok(Self::Subscribe(view::SubscribeView::validate(body)?)),
            client::PASSKEY_LOGIN => {
                Ok(Self::PasskeyLogin(view::PasskeyLoginView::validate(body)?))
            }
            client::DEPLOYMENT_HISTORY => Ok(Self::DeploymentHistory(
                view::DeploymentHistoryView::validate(body)?,
            )),
            client::AUTH_METHODS => Ok(Self::AuthMethods(view::AuthMethodsView::validate(body)?)),
            client::REVOKE_SESSION => Ok(Self::RevokeSession(view::RevokeSessionView::validate(
                body,
            )?)),
            client::ACCOUNT => Ok(Self::Account(view::AccountView::validate(body)?)),
            client::ROOT_ADMINS => Ok(Self::RootAdmins(view::RootAdminsView::validate(body)?)),
            client::RECOVER_ROOT_ADMIN => Ok(Self::RecoverRootAdmin(
                view::RecoverRootAdminView::validate(body)?,
            )),
            client::REQUEST_AGENT_SESSION => Ok(Self::RequestAgentSession(
                view::RequestAgentSessionView::validate(body)?,
            )),
            client::COLLECT_AGENT_SESSION => Ok(Self::CollectAgentSession(
                view::CollectAgentSessionView::validate(body)?,
            )),
            client::REVOKE_AGENT_SESSION => Ok(Self::RevokeAgentSession(
                view::RevokeAgentSessionView::validate(body)?,
            )),
            client::ENTITY_WRITES => {
                Ok(Self::EntityWrites(view::EntityWritesView::validate(body)?))
            }
            client::STATE_SNAPSHOT => Ok(Self::StateSnapshot(view::StateSnapshotView::validate(
                body,
            )?)),
            client::SUBSCRIBE_STATE => Ok(Self::SubscribeState(
                view::SubscribeStateView::validate(body)?,
            )),
            client::RECENTLY_DELETED => Ok(Self::RecentlyDeleted(
                view::RecentlyDeletedView::validate(body)?,
            )),
            client::DEPLOYMENT_VERSIONS => Ok(Self::DeploymentVersions(
                view::DeploymentVersionsView::validate(body)?,
            )),
            client::RESET_NIX_STORE => Ok(Self::ResetNixStore(view::ResetNixStoreView::validate(
                body,
            )?)),
            client::VALIDATE_REPOSITORY => Ok(Self::ValidateRepository(
                view::ValidateRepositoryView::validate(body)?,
            )),
            client::RELEASES => Ok(Self::Releases(view::ReleasesView::validate(body)?)),
            client::ARCHIVE_STATUS => Ok(Self::ArchiveStatus(view::ArchiveStatusView::validate(
                body,
            )?)),
            client::DEPLOYMENT_LOGS => Ok(Self::DeploymentLogs(
                view::DeploymentLogsView::validate(body)?,
            )),
            client::RUN_REPORT => Ok(Self::RunReport(view::RunReportView::validate(body)?)),
            client::PREPARE_OUTPUT => Ok(Self::PrepareOutput(view::PrepareOutputView::validate(
                body,
            )?)),
            client::METRICS => Ok(Self::Metrics(view::MetricsView::validate(body)?)),
            client::DOWNLOAD_ASSET => Ok(Self::DownloadAsset(view::DownloadAssetView::validate(
                body,
            )?)),
            client::UPLOAD_ASSET => Ok(Self::UploadAsset(view::UploadAssetView::validate(body)?)),
            client::REVEAL_SECRET => {
                Ok(Self::RevealSecret(view::RevealSecretView::validate(body)?))
            }
            client::CHECK_CERTIFICATE => Ok(Self::CheckCertificate(
                view::CheckCertificateView::validate(body)?,
            )),
            client::ENROLLMENT_REQUEST => Ok(Self::EnrollmentRequest(
                view::EnrollmentRequestView::validate(body)?,
            )),
            client::ENROLLMENT_STATUS => Ok(Self::EnrollmentStatus(
                view::EnrollmentStatusView::validate(body)?,
            )),
            client::DEPLOYMENT_MOVE => Ok(Self::DeploymentMove(
                view::DeploymentMoveView::validate(body)?,
            )),
            client::PLAIN_VALUE_MOVE => Ok(Self::PlainValueMove(
                view::PlainValueMoveView::validate(body)?,
            )),
            client::ASSET_MOVE => Ok(Self::AssetMove(view::AssetMoveView::validate(body)?)),
            client::SECRET_VALUE => Ok(Self::SecretValue(view::SecretValueView::validate(body)?)),
            client::SECRET_MOVE => Ok(Self::SecretMove(view::SecretMoveView::validate(body)?)),
            client::USER_APPROVAL => {
                Ok(Self::UserApproval(view::UserApprovalView::validate(body)?))
            }
            client::CUSTODIAL_KEY => {
                Ok(Self::CustodialKey(view::CustodialKeyView::validate(body)?))
            }
            client::ENABLE_WRITES => {
                Ok(Self::EnableWrites(view::EnableWritesView::validate(body)?))
            }
            client::REVOKE_USER_SIGNING_KEY => Ok(Self::RevokeUserSigningKey(
                view::RevokeUserSigningKeyView::validate(body)?,
            )),
            client::REVOKE_USER_KEY => Ok(Self::RevokeUserKey(view::RevokeUserKeyView::validate(
                body,
            )?)),
            client::REGISTER_USER_KEY => Ok(Self::RegisterUserKey(
                view::RegisterUserKeyView::validate(body)?,
            )),
            client::ADMIT_ADMIN => Ok(Self::AdmitAdmin(view::AdmitAdminView::validate(body)?)),
            client::CHECK_SIGNED_LINK => Ok(Self::CheckSignedLink(
                view::CheckSignedLinkView::validate(body)?,
            )),
            client::CREATE_SIGNED_LINK => Ok(Self::CreateSignedLink(
                view::CreateSignedLinkView::validate(body)?,
            )),
            client::SUBMIT_SIGNED_LINK => Ok(Self::SubmitSignedLink(
                view::SubmitSignedLinkView::validate(body)?,
            )),
            client::REGISTER_LINK_KEY => Ok(Self::RegisterLinkKey(
                view::RegisterLinkKeyView::validate(body)?,
            )),
            client::APPROVE_AGENT_KEY => Ok(Self::ApproveAgentKey(
                view::ApproveAgentKeyView::validate(body)?,
            )),
            client::REVOKE_AGENT_SIGNING_KEY => Ok(Self::RevokeAgentSigningKey(
                view::RevokeAgentSigningKeyView::validate(body)?,
            )),
            client::REVOKE_LINK => Ok(Self::RevokeLink(view::RevokeLinkView::validate(body)?)),
            client::KEY_LOGIN => Ok(Self::KeyLogin(view::KeyLoginView::validate(body)?)),
            client::ROOT_RECOVERY => {
                Ok(Self::RootRecovery(view::RootRecoveryView::validate(body)?))
            }
            client::ROTATE_CUSTODIAL_KEYS => Ok(Self::RotateCustodialKeys(
                view::RotateCustodialKeysView::validate(body)?,
            )),
            client::RESTORE_CUSTODY => Ok(Self::RestoreCustody(
                view::RestoreCustodyView::validate(body)?,
            )),
            client::SUBMIT_CONTROL => Ok(Self::SubmitControl(view::SubmitControlView::validate(
                body,
            )?)),
            client::ROTATE_GUARD_KEY => Ok(Self::RotateGuardKey(
                view::RotateGuardKeyView::validate(body)?,
            )),
            client::RECOVERY_COPIES => Ok(Self::RecoveryCopies(
                view::RecoveryCopiesView::validate(body)?,
            )),
            client::REWRAP_RECOVERY => Ok(Self::RewrapRecovery(
                view::RewrapRecoveryView::validate(body)?,
            )),
            client::RETIRE_RECOVERY_COPIES => Ok(Self::RetireRecoveryCopies(
                view::RetireRecoveryCopiesView::validate(body)?,
            )),
            client::CONTROL_STATUS => Ok(Self::ControlStatus(view::ControlStatusView::validate(
                body,
            )?)),
            client::READ_CONTROL => Ok(Self::ReadControl(view::ReadControlView::validate(body)?)),
            cluster::ASSET => Ok(Self::Asset(view::AssetView::validate(body)?)),
            cluster::RUNTIME_INPUTS => Ok(Self::RuntimeInputs(view::RuntimeInputsView::validate(
                body,
            )?)),
            cluster::CHUNKS_SYNC => Ok(Self::ChunksSync(view::ChunksSyncView::validate(body)?)),
            cluster::CHUNKS_UPLOAD_WORK => Ok(Self::ChunksUploadWork(
                view::ChunksUploadWorkView::validate(body)?,
            )),
            cluster::CHUNKS_UPLOADED => Ok(Self::ChunksUploaded(
                view::ChunksUploadedView::validate(body)?,
            )),
            cluster::CONNECT => Ok(Self::Connect(view::ConnectView::validate(body)?)),
            cluster::INSTANCE_STATUSES => Ok(Self::InstanceStatuses(
                view::InstanceStatusesView::validate(body)?,
            )),
            cluster::NETWORK_STATUS => Ok(Self::NetworkStatus(view::NetworkStatusView::validate(
                body,
            )?)),
            cluster::QUERY_LOGS => Ok(Self::QueryLogs(view::QueryLogsView::validate(body)?)),
            cluster::QUERY_METRICS => {
                Ok(Self::QueryMetrics(view::QueryMetricsView::validate(body)?))
            }
            cluster::PREPARE_OUTPUT => Ok(Self::ClusterPrepareOutput(
                view::ClusterPrepareOutputView::validate(body)?,
            )),
            cluster::ACME_ATTEMPT_FAILURE => Ok(Self::AcmeAttemptFailure(
                view::AcmeAttemptFailureView::validate(body)?,
            )),
            cluster::ACME_ATTEMPT_REPORT => Ok(Self::AcmeAttemptReport(
                view::AcmeAttemptReportView::validate(body)?,
            )),
            cluster::ACME_ATTEMPT_CERTIFICATE => Ok(Self::AcmeAttemptCertificate(
                view::AcmeAttemptCertificateView::validate(body)?,
            )),
            cluster::NODE_REPORT => Ok(Self::NodeReport(view::NodeReportView::validate(body)?)),
            cluster::NODE_STATUS => Ok(Self::NodeStatus(view::NodeStatusView::validate(body)?)),
            cluster::INSTANCE_SESSION => Ok(Self::InstanceSession(
                view::InstanceSessionView::validate(body)?,
            )),
            cluster::ACQUIRE_CUSTODY => Ok(Self::AcquireCustody(
                view::AcquireCustodyView::validate(body)?,
            )),
            cluster::TRANSFER_CUSTODY => Ok(Self::TransferCustody(
                view::TransferCustodyView::validate(body)?,
            )),
            cluster::CONTRIBUTE => Ok(Self::Contribute(view::ContributeView::validate(body)?)),
            cluster::INGRESS_KEY => Ok(Self::IngressKey(view::IngressKeyView::validate(body)?)),
            cluster::ACQUIRE_PRIMARY_MATERIAL => Ok(Self::AcquirePrimaryMaterial(
                view::AcquirePrimaryMaterialView::validate(body)?,
            )),
            cluster::REWRAP_CUSTODY => Ok(Self::RewrapCustody(view::RewrapCustodyView::validate(
                body,
            )?)),
            cluster::REPORT_INVENTORY => Ok(Self::ReportInventory(
                view::ReportInventoryView::validate(body)?,
            )),
            cluster::SUBSCRIBE => Ok(Self::ClusterSubscribe(
                view::ClusterSubscribeView::validate(body)?,
            )),
            cluster::PUBLISH_CONNECTIVITY => Ok(Self::PublishConnectivity(
                view::PublishConnectivityView::validate(body)?,
            )),
            cluster::DISTRIBUTE => Ok(Self::Distribute(view::DistributeView::validate(body)?)),
            cluster::SOURCE_CREDENTIAL => Ok(Self::SourceCredential(
                view::SourceCredentialView::validate(body)?,
            )),
            _ => Err(Error::UnknownOperation),
        }
    }
    /// The most mutations that one write of the message holds.
    pub fn largest_write(&self) -> usize {
        match self {
            Self::RevokeSession(view::RevokeSessionView::Request(v)) => v.mutations().count(),
            Self::RecoverRootAdmin(view::RecoverRootAdminView::Request(v)) => v.mutations().count(),
            Self::CollectAgentSession(view::CollectAgentSessionView::Request(v)) => {
                v.activation().map_or(0, |v| v.mutations().count())
            }
            Self::RevokeAgentSession(view::RevokeAgentSessionView::Request(v)) => {
                v.mutations().count()
            }
            Self::EntityWrites(view::EntityWritesView::Request(v)) => v.mutations().count(),
            Self::EnrollmentRequest(view::EnrollmentRequestView::Request(v)) => {
                v.write().mutations().count()
            }
            Self::DeploymentMove(view::DeploymentMoveView::Request(v)) => v.mutations().count(),
            Self::PlainValueMove(view::PlainValueMoveView::Request(v)) => v.mutations().count(),
            Self::AssetMove(view::AssetMoveView::Request(v)) => v.mutations().count(),
            Self::SecretValue(view::SecretValueView::Request(v)) => v.write().mutations().count(),
            Self::SecretMove(view::SecretMoveView::Request(v)) => v.write().mutations().count(),
            Self::UserApproval(view::UserApprovalView::Request(v)) => v.mutations().count(),
            Self::EnableWrites(view::EnableWritesView::Request(v)) => v.mutations().count(),
            Self::RevokeUserSigningKey(view::RevokeUserSigningKeyView::Request(v)) => {
                v.mutations().count()
            }
            Self::RevokeUserKey(view::RevokeUserKeyView::Request(v)) => v.mutations().count(),
            Self::RegisterUserKey(view::RegisterUserKeyView::Request(v)) => v.mutations().count(),
            Self::AdmitAdmin(view::AdmitAdminView::Request(v)) => v.mutations().count(),
            Self::CreateSignedLink(view::CreateSignedLinkView::Request(v)) => v.mutations().count(),
            Self::SubmitSignedLink(view::SubmitSignedLinkView::Request(v)) => v.mutations().count(),
            Self::RegisterLinkKey(view::RegisterLinkKeyView::Request(v)) => v.mutations().count(),
            Self::ApproveAgentKey(view::ApproveAgentKeyView::Request(v)) => v.mutations().count(),
            Self::RevokeAgentSigningKey(view::RevokeAgentSigningKeyView::Request(v)) => {
                v.mutations().count()
            }
            Self::RevokeLink(view::RevokeLinkView::Request(v)) => v.mutations().count(),
            Self::RotateCustodialKeys(view::RotateCustodialKeysView::Request(v)) => {
                v.mutations().count()
            }
            Self::RotateGuardKey(view::RotateGuardKeyView::Request(v)) => v.mutations().count(),
            Self::RewrapRecovery(view::RewrapRecoveryView::Request(v)) => v.mutations().count(),
            Self::RetireRecoveryCopies(view::RetireRecoveryCopiesView::Request(v)) => {
                v.mutations().count()
            }
            Self::InstanceStatuses(view::InstanceStatusesView::Request(v)) => v.mutations().count(),
            Self::AcmeAttemptFailure(view::AcmeAttemptFailureView::Request(v)) => {
                v.mutations().count()
            }
            Self::AcmeAttemptReport(view::AcmeAttemptReportView::Request(v)) => {
                v.mutations().count()
            }
            Self::AcmeAttemptCertificate(view::AcmeAttemptCertificateView::Request(v)) => {
                v.write().mutations().count()
            }
            Self::NodeReport(view::NodeReportView::Request(v)) => v.mutations().count(),
            Self::NodeStatus(view::NodeStatusView::Request(v)) => v.mutations().count(),
            Self::InstanceSession(view::InstanceSessionView::Request(v)) => v.mutations().count(),
            Self::AcquireCustody(view::AcquireCustodyView::ConfirmMint(v)) => {
                v.write().mutations().count()
            }
            Self::RewrapCustody(view::RewrapCustodyView::Write(v)) => v.mutations().count(),
            Self::ReportInventory(view::ReportInventoryView::Request(v)) => v.mutations().count(),
            Self::PublishConnectivity(view::PublishConnectivityView::Request(v)) => {
                v.mutations().count()
            }
            _ => 0,
        }
    }
}
