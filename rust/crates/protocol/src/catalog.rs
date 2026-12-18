// @generated from datamodel by protocol/generate.py. Do not edit.
use super::*;
catalog! {
    Head = client::HEAD {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ResumeSession = client::RESUME_SESSION {
        start Client Request => Processing,
        Processing Server Authenticated => end,
        Processing Server Refused => end,
    }
    Logout = client::LOGOUT {
        start Client Request => Processing,
        Processing Server LoggedOut => end,
        Processing Server Refused => end,
    }
    Subscribe = client::SUBSCRIBE {
        start Client Request => Opening,
        Opening Server Subscribed => Following,
        Opening Server Refused => end,
        Following Server Committed => Following,
        Following Client Stop => Stopping,
        Following Server Stopped => end,
        Stopping Server Committed => Stopping,
        Stopping Server Stopped => end,
    }
    PasskeyLogin = client::PASSKEY_LOGIN {
        start Client Begin => Starting,
        Starting Server Challenge => AwaitingProof,
        Starting Server Refused => end,
        AwaitingProof Client Proof => Verifying,
        Verifying Server Authenticated => end,
        Verifying Server Refused => end,
    }
    DeploymentHistory = client::DEPLOYMENT_HISTORY {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    AuthMethods = client::AUTH_METHODS {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    PasswordLogin = client::PASSWORD_LOGIN {
        start Client Request => Processing,
        Processing Server Authenticated => end,
        Processing Server Refused => end,
    }
    RevokeSession = client::REVOKE_SESSION {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    Account = client::ACCOUNT {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RenameAccount = client::RENAME_ACCOUNT {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ChangePassword = client::CHANGE_PASSWORD {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    PasskeyRegister = client::PASSKEY_REGISTER {
        start Client Begin => Starting,
        Starting Server Challenge => AwaitingProof,
        Starting Server Refused => end,
        AwaitingProof Client Proof => Verifying,
        Verifying Server Registered => end,
        Verifying Server Refused => end,
    }
    DeletePasskey = client::DELETE_PASSKEY {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RootAdmins = client::ROOT_ADMINS {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    CreateRootAdmin = client::CREATE_ROOT_ADMIN {
        start Client Request => Processing,
        Processing Server Authenticated => end,
        Processing Server Refused => end,
    }
    RecoverRootAdmin = client::RECOVER_ROOT_ADMIN {
        start Client Request => Processing,
        Processing Server Authenticated => end,
        Processing Server Refused => end,
    }
    RotateRootKey = client::ROTATE_ROOT_KEY {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    LinkInfo = client::LINK_INFO {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    AcceptInvite = client::ACCEPT_INVITE {
        start Client Begin => Checking,
        Checking Server Challenge => Registering,
        Checking Server PendingApproval => end,
        Checking Server Refused => end,
        Registering Client Proof => Verifying,
        Verifying Server PendingApproval => end,
        Verifying Server Refused => end,
    }
    RedeemRecovery = client::REDEEM_RECOVERY {
        start Client Begin => Checking,
        Checking Server Challenge => Registering,
        Checking Server PendingApproval => end,
        Checking Server Refused => end,
        Registering Client Proof => Verifying,
        Verifying Server PendingApproval => end,
        Verifying Server Refused => end,
    }
    CreateInvite = client::CREATE_INVITE {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    CreateRecovery = client::CREATE_RECOVERY {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RequestAgentSession = client::REQUEST_AGENT_SESSION {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    CollectAgentSession = client::COLLECT_AGENT_SESSION {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    CreateAgentSession = client::CREATE_AGENT_SESSION {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RevokeAgentSession = client::REVOKE_AGENT_SESSION {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    EntityWrites = client::ENTITY_WRITES {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    StateSnapshot = client::STATE_SNAPSHOT {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    SubscribeState = client::SUBSCRIBE_STATE {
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
    RecentlyDeleted = client::RECENTLY_DELETED {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    DeploymentVersions = client::DEPLOYMENT_VERSIONS {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ResetNixStore = client::RESET_NIX_STORE {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ValidateRepository = client::VALIDATE_REPOSITORY {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    Releases = client::RELEASES {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ArchiveStatus = client::ARCHIVE_STATUS {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    DeploymentLogs = client::DEPLOYMENT_LOGS {
        start Client Request => Processing,
        Processing Server CompressedResult => end,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RunReport = client::RUN_REPORT {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    PrepareOutput = client::PREPARE_OUTPUT {
        start Client Request => Streaming,
        Streaming Server Chunk => Streaming,
        Streaming Server Finished => end,
        Streaming Server Failed => end,
    }
    Metrics = client::METRICS {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    DownloadAsset = client::DOWNLOAD_ASSET {
        start Client Request => Opening,
        Opening Server Ready => Streaming,
        Opening Server Failed => end,
        Streaming Server Finished => end,
        Streaming Server Failed => end,
    }
    UploadAsset = client::UPLOAD_ASSET {
        start Client Begin => Opening,
        Opening Server Ready => Storing,
        Opening Server Refused => end,
        Storing Server Stored => end,
        Storing Server Refused => end,
    }
    RevealSecret = client::REVEAL_SECRET {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    CheckCertificate = client::CHECK_CERTIFICATE {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    UnlockSecrets = client::UNLOCK_SECRETS {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ClusterCaFingerprint = client::CLUSTER_CA_FINGERPRINT {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    EnrollmentRequest = client::ENROLLMENT_REQUEST {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    EnrollmentStatus = client::ENROLLMENT_STATUS {
        start Client Request => Checking,
        Checking Server Unknown => end,
        Checking Server Pending => end,
        Checking Server Rejected => end,
        Checking Server Accepted => end,
        Checking Server Refused => end,
    }
    DeploymentMove = client::DEPLOYMENT_MOVE {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    PlainValueMove = client::PLAIN_VALUE_MOVE {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    AssetMove = client::ASSET_MOVE {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    SecretValue = client::SECRET_VALUE {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    SecretPlacement = client::SECRET_PLACEMENT {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    SecretMove = client::SECRET_MOVE {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    ViewedUpdates = client::VIEWED_UPDATES {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    UserApproval = client::USER_APPROVAL {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    CustodialKey = client::CUSTODIAL_KEY {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    PrepareReveal = client::PREPARE_REVEAL {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    EnableWrites = client::ENABLE_WRITES {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    RevokeSigningSession = client::REVOKE_SIGNING_SESSION {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RevokeUserKey = client::REVOKE_USER_KEY {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    RegisterUserKey = client::REGISTER_USER_KEY {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    AdmitAdmin = client::ADMIT_ADMIN {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    CheckSignedLink = client::CHECK_SIGNED_LINK {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    CreateSignedLink = client::CREATE_SIGNED_LINK {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    SubmitSignedLink = client::SUBMIT_SIGNED_LINK {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RegisterLinkKey = client::REGISTER_LINK_KEY {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    GithubCredentials = cluster::GITHUB_CREDENTIALS {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    Asset = cluster::ASSET {
        start Client Request => Opening,
        Opening Server Ready => Streaming,
        Opening Server Failed => end,
        Streaming Server Finished => end,
        Streaming Server Failed => end,
    }
    RuntimeInputs = cluster::RUNTIME_INPUTS {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    RenewCertificate = cluster::RENEW_CERTIFICATE {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ChunksSync = cluster::CHUNKS_SYNC {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ChunksUploadWork = cluster::CHUNKS_UPLOAD_WORK {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    ChunksUploaded = cluster::CHUNKS_UPLOADED {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    Connect = cluster::CONNECT {
        start Client Hello => Opening,
        Opening Server Welcome => Connected,
        Opening Server Refused => end,
        Opening Server Rebase => end,
        Connected Server Resets => Connected,
        Connected Server Replay => Connected,
        Connected Server Snapshot => Connected,
        Connected Server Update => Connected,
        Connected Server CaughtUp => Connected,
        Connected Server Full => Connected,
        Connected Server EntitySnapshot => Connected,
        Connected Server EntityUpdate => Connected,
        Connected Server Evicted => end,
        Connected Server Closed => end,
    }
    InstanceStatuses = cluster::INSTANCE_STATUSES {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    NetworkStatus = cluster::NETWORK_STATUS {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    QueryLogs = cluster::QUERY_LOGS {
        start Server Request => Processing,
        Processing Client CompressedResult => end,
        Processing Client Result => end,
        Processing Client Refused => end,
    }
    QueryMetrics = cluster::QUERY_METRICS {
        start Server Request => Processing,
        Processing Client Result => end,
        Processing Client Refused => end,
    }
    ClusterPrepareOutput = cluster::PREPARE_OUTPUT {
        start Server Request => Streaming,
        Streaming Client Chunk => Streaming,
        Streaming Client Finished => end,
        Streaming Client Failed => end,
    }
    AcmeAttemptFailure = cluster::ACME_ATTEMPT_FAILURE {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    AcmeAttemptReport = cluster::ACME_ATTEMPT_REPORT {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    AcmeAttemptCertificate = cluster::ACME_ATTEMPT_CERTIFICATE {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    NodeReport = cluster::NODE_REPORT {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    NodeStatus = cluster::NODE_STATUS {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    InstanceSession = cluster::INSTANCE_SESSION {
        start Client Request => Processing,
        Processing Server Written => end,
        Processing Server Refused => end,
    }
    AcquireCustody = cluster::ACQUIRE_CUSTODY {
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
    TransferCustody = cluster::TRANSFER_CUSTODY {
        start Server Request => Processing,
        Processing Client Result => end,
        Processing Client Refused => end,
    }
    Contribute = cluster::CONTRIBUTE {
        start Server Request => Processing,
        Processing Client Result => end,
        Processing Client Refused => end,
    }
    IngressKey = cluster::INGRESS_KEY {
        start Client Request => Processing,
        Processing Server Result => end,
        Processing Server Refused => end,
    }
    AcquirePrimaryMaterial = cluster::ACQUIRE_PRIMARY_MATERIAL {
        start Client Request => Checking,
        Checking Server MasterKey => Wrapping,
        Checking Server PrimaryShare => end,
        Checking Server RetryAfter => end,
        Checking Server Refused => end,
        Wrapping Client InstallSlot => Installing,
        Installing Server Installed => end,
        Installing Server Refused => end,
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
            client::PASSWORD_LOGIN => Some(Self::PasswordLogin(msg::PasswordLogin::Refused(error))),
            client::REVOKE_SESSION => Some(Self::RevokeSession(msg::RevokeSession::Refused(error))),
            client::ACCOUNT => Some(Self::Account(msg::Account::Refused(error))),
            client::RENAME_ACCOUNT => Some(Self::RenameAccount(msg::RenameAccount::Refused(error))),
            client::CHANGE_PASSWORD => {
                Some(Self::ChangePassword(msg::ChangePassword::Refused(error)))
            }
            client::PASSKEY_REGISTER => {
                Some(Self::PasskeyRegister(msg::PasskeyRegister::Refused(error)))
            }
            client::DELETE_PASSKEY => Some(Self::DeletePasskey(msg::DeletePasskey::Refused(error))),
            client::ROOT_ADMINS => Some(Self::RootAdmins(msg::RootAdmins::Refused(error))),
            client::CREATE_ROOT_ADMIN => {
                Some(Self::CreateRootAdmin(msg::CreateRootAdmin::Refused(error)))
            }
            client::RECOVER_ROOT_ADMIN => Some(Self::RecoverRootAdmin(
                msg::RecoverRootAdmin::Refused(error),
            )),
            client::ROTATE_ROOT_KEY => {
                Some(Self::RotateRootKey(msg::RotateRootKey::Refused(error)))
            }
            client::LINK_INFO => Some(Self::LinkInfo(msg::LinkInfo::Refused(error))),
            client::ACCEPT_INVITE => Some(Self::AcceptInvite(msg::AcceptInvite::Refused(error))),
            client::REDEEM_RECOVERY => {
                Some(Self::RedeemRecovery(msg::RedeemRecovery::Refused(error)))
            }
            client::CREATE_INVITE => Some(Self::CreateInvite(msg::CreateInvite::Refused(error))),
            client::CREATE_RECOVERY => {
                Some(Self::CreateRecovery(msg::CreateRecovery::Refused(error)))
            }
            client::REQUEST_AGENT_SESSION => Some(Self::RequestAgentSession(
                msg::RequestAgentSession::Refused(error),
            )),
            client::COLLECT_AGENT_SESSION => Some(Self::CollectAgentSession(
                msg::CollectAgentSession::Refused(error),
            )),
            client::CREATE_AGENT_SESSION => Some(Self::CreateAgentSession(
                msg::CreateAgentSession::Refused(error),
            )),
            client::REVOKE_AGENT_SESSION => Some(Self::RevokeAgentSession(
                msg::RevokeAgentSession::Refused(error),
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
            client::UNLOCK_SECRETS => Some(Self::UnlockSecrets(msg::UnlockSecrets::Refused(error))),
            client::CLUSTER_CA_FINGERPRINT => Some(Self::ClusterCaFingerprint(
                msg::ClusterCaFingerprint::Refused(error),
            )),
            client::ENROLLMENT_STATUS => Some(Self::EnrollmentStatus(
                msg::EnrollmentStatus::Refused(error),
            )),
            client::CUSTODIAL_KEY => Some(Self::CustodialKey(msg::CustodialKey::Refused(error))),
            client::PREPARE_REVEAL => Some(Self::PrepareReveal(msg::PrepareReveal::Refused(error))),
            client::REVOKE_SIGNING_SESSION => Some(Self::RevokeSigningSession(
                msg::RevokeSigningSession::Refused(error),
            )),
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
            cluster::GITHUB_CREDENTIALS => Some(Self::GithubCredentials(
                msg::GithubCredentials::Refused(error),
            )),
            cluster::ASSET => Some(Self::Asset(msg::Asset::Failed(error))),
            cluster::RUNTIME_INPUTS => {
                Some(Self::RuntimeInputs(msg::RuntimeInputs::Refused(error)))
            }
            cluster::RENEW_CERTIFICATE => Some(Self::RenewCertificate(
                msg::RenewCertificate::Refused(error),
            )),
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
            _ => None,
        }
    }
    pub fn rejected(operation: u32, error: datamodel::wire::OperationError) -> Option<Self> {
        match operation {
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
            client::SECRET_PLACEMENT => {
                Some(Self::SecretPlacement(msg::SecretPlacement::Refused(error)))
            }
            client::SECRET_MOVE => Some(Self::SecretMove(msg::SecretMove::Refused(error))),
            client::VIEWED_UPDATES => Some(Self::ViewedUpdates(msg::ViewedUpdates::Refused(error))),
            client::USER_APPROVAL => Some(Self::UserApproval(msg::UserApproval::Refused(error))),
            client::ENABLE_WRITES => Some(Self::EnableWrites(msg::EnableWrites::Refused(error))),
            client::REVOKE_USER_KEY => {
                Some(Self::RevokeUserKey(msg::RevokeUserKey::Refused(error)))
            }
            client::REGISTER_USER_KEY => {
                Some(Self::RegisterUserKey(msg::RegisterUserKey::Refused(error)))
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
            _ => None,
        }
    }
}
