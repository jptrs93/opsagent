// @generated from datamodel by protocol/generate.py. Do not edit.
use super::*;
use datamodel::{entities::core, protocols::*, wire};
impl Client {
    /// Read the current committed sequence.
    pub async fn head(&self) -> Result<CommittedHead, Error> {
        match self.open(msg::Head::Request(Empty {}))?.next().await? {
            msg::Head::Result(v) => Ok(v),
            msg::Head::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Bind an existing session to an unauthenticated connection. Refuse a
    /// second sign-in while any operation that binds a session is pending,
    /// including root administrator creation and recovery.
    pub async fn resume_session(&self, input: Credential) -> Result<SessionInfo, Error> {
        match self
            .open(msg::ResumeSession::Request(input))?
            .next()
            .await?
        {
            msg::ResumeSession::Authenticated(v) => Ok(v),
            msg::ResumeSession::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Clear the binding and subscription. The session remains valid for
    /// resumption on another connection.
    pub async fn logout(&self) -> Result<Empty, Error> {
        match self.open(msg::Logout::Request(Empty {}))?.next().await? {
            msg::Logout::LoggedOut(v) => Ok(v),
            msg::Logout::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Refuse if Subscribe or SubscribeState is opening, following or stopping
    /// on this connection. Leave that exchange running. On success send the head
    /// first, then matching sequences strictly above it in commit order.
    /// After Stop, accept commits already in flight until Stopped. Logout
    /// also ends the stream. A Stop crossing Stopped has no further effect.
    pub fn subscribe(&self, input: Follow) -> Result<Exchange<msg::Subscribe>, Error> {
        self.open(msg::Subscribe::Request(input))
    }
}
impl Client {
    /// Begin unauthenticated. Accept a proof once for this unexpired challenge.
    /// Refuse concurrent login attempts, including while waiting for Proof.
    /// Bind the connection after session creation commits. A refusal leaves
    /// the connection unauthenticated.
    pub fn passkey_login(&self) -> Result<Exchange<msg::PasskeyLogin>, Error> {
        self.open(msg::PasskeyLogin::Begin(Empty {}))
    }
}
impl Client {
    /// Require deployment view access, including for deleted deployments.
    /// Return retained configurations and statuses newest block first.
    /// Within a block, list configurations then statuses, newest write first
    /// in each stream. Break status ties by instance ID then newest version.
    /// Include final instances. The node observation time does not order writes.
    pub async fn deployment_history(&self, input: u64) -> Result<DeploymentChanges, Error> {
        match self
            .open(msg::DeploymentHistory::Request(input))?
            .next()
            .await?
        {
            msg::DeploymentHistory::Result(v) => Ok(v),
            msg::DeploymentHistory::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Public sign-in policy for this cluster.
    pub async fn auth_methods(&self) -> Result<LoginMethods, Error> {
        match self
            .open(msg::AuthMethods::Request(Empty {}))?
            .next()
            .await?
        {
            msg::AuthMethods::Result(v) => Ok(v),
            msg::AuthMethods::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Authenticate this connection after session creation commits.
    /// Refuse while another operation that binds a session is pending.
    pub async fn password_login(&self, input: PasswordCredentials) -> Result<SignedIn, Error> {
        match self
            .open(msg::PasswordLogin::Request(input))?
            .next()
            .await?
        {
            msg::PasswordLogin::Authenticated(v) => Ok(v),
            msg::PasswordLogin::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Revoke the named user session and terminate its connections.
    pub async fn revoke_session(&self, input: u64) -> Result<Empty, Error> {
        match self
            .open(msg::RevokeSession::Request(input))?
            .next()
            .await?
        {
            msg::RevokeSession::Result(v) => Ok(v),
            msg::RevokeSession::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    pub async fn account(&self) -> Result<AccountView, Error> {
        match self.open(msg::Account::Request(Empty {}))?.next().await? {
            msg::Account::Result(v) => Ok(v),
            msg::Account::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Set the name of the bound user.
    pub async fn rename_account(&self, input: String) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::RenameAccount::Request(input))?
            .next()
            .await?
        {
            msg::RenameAccount::Result(v) => Ok(*v),
            msg::RenameAccount::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    pub async fn change_password(&self, input: PasswordChange) -> Result<Empty, Error> {
        match self
            .open(msg::ChangePassword::Request(input))?
            .next()
            .await?
        {
            msg::ChangePassword::Result(v) => Ok(v),
            msg::ChangePassword::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Bind the registration challenge to the signed-in user. Return the
    /// updated account after adding the credential.
    pub fn passkey_register(&self) -> Result<Exchange<msg::PasskeyRegister>, Error> {
        self.open(msg::PasskeyRegister::Begin(Empty {}))
    }
}
impl Client {
    /// Remove the credential by its WebAuthn ID subject to the active sign-in
    /// policy.
    pub async fn delete_passkey(&self, input: Vec<u8>) -> Result<Empty, Error> {
        match self
            .open(msg::DeletePasskey::Request(input))?
            .next()
            .await?
        {
            msg::DeletePasskey::Result(v) => Ok(v),
            msg::DeletePasskey::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// List accounts eligible for root recovery.
    pub async fn root_admins(&self, input: RootProof) -> Result<Vec<RootAdmin>, Error> {
        match self.open(msg::RootAdmins::Request(input))?.next().await? {
            msg::RootAdmins::Result(v) => Ok(v),
            msg::RootAdmins::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Create the user and grant and authenticate this connection.
    pub async fn create_root_admin(&self, input: NewAdmin) -> Result<SignedIn, Error> {
        match self
            .open(msg::CreateRootAdmin::Request(input))?
            .next()
            .await?
        {
            msg::CreateRootAdmin::Authenticated(v) => Ok(v),
            msg::CreateRootAdmin::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Replace credentials, invalidate existing sessions and authenticate this
    /// connection.
    pub async fn recover_root_admin(&self, input: AdminRecovery) -> Result<SignedIn, Error> {
        match self
            .open(msg::RecoverRootAdmin::Request(input))?
            .next()
            .await?
        {
            msg::RecoverRootAdmin::Authenticated(v) => Ok(v),
            msg::RecoverRootAdmin::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Return the replacement key only to the authorized caller.
    pub async fn rotate_root_key(&self) -> Result<RootProof, Error> {
        match self
            .open(msg::RotateRootKey::Request(Empty {}))?
            .next()
            .await?
        {
            msg::RotateRootKey::Result(v) => Ok(v),
            msg::RotateRootKey::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Return public details of a live invite or recovery link.
    pub async fn link_info(&self, input: UserLink) -> Result<LinkDetails, Error> {
        match self.open(msg::LinkInfo::Request(input))?.next().await? {
            msg::LinkInfo::Result(v) => Ok(v),
            msg::LinkInfo::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Consume one invite use with user creation. If a passkey is requested,
    /// require its proof before acceptance. Return the locked user ID. Approval
    /// and sign-in are separate operations.
    pub fn accept_invite(
        &self,
        input: InviteAcceptance,
    ) -> Result<Exchange<msg::AcceptInvite>, Error> {
        self.open(msg::AcceptInvite::Begin(input))
    }
}
impl Client {
    /// Consume the recovery link, replace credentials and revoke existing
    /// sessions. If a passkey is requested, require its proof before
    /// acceptance. Return the locked user ID. Approval and sign-in are separate
    /// operations.
    pub fn redeem_recovery(
        &self,
        input: RecoveryRedemption,
    ) -> Result<Exchange<msg::RedeemRecovery>, Error> {
        self.open(msg::RedeemRecovery::Begin(input))
    }
}
impl Client {
    /// The proposed grants take effect only through approval.
    pub async fn create_invite(&self, input: Invitation) -> Result<CreatedLink, Error> {
        match self.open(msg::CreateInvite::Request(input))?.next().await? {
            msg::CreateInvite::Result(v) => Ok(v),
            msg::CreateInvite::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Create a recovery link for the requested user ID.
    pub async fn create_recovery(&self, input: u64) -> Result<CreatedLink, Error> {
        match self
            .open(msg::CreateRecovery::Request(input))?
            .next()
            .await?
        {
            msg::CreateRecovery::Result(v) => Ok(v),
            msg::CreateRecovery::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Consume an agent invite and start a pending request.
    pub async fn request_agent_session(&self, input: String) -> Result<AgentRequest, Error> {
        match self
            .open(msg::RequestAgentSession::Request(input))?
            .next()
            .await?
        {
            msg::RequestAgentSession::Result(v) => Ok(v),
            msg::RequestAgentSession::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Present the opaque pickup secret returned by RequestAgentSession. Only
    /// the first successful collection may yield its credential.
    pub async fn collect_agent_session(&self, input: Vec<u8>) -> Result<AgentPickup, Error> {
        match self
            .open(msg::CollectAgentSession::Request(input))?
            .next()
            .await?
        {
            msg::CollectAgentSession::Result(v) => Ok(v),
            msg::CollectAgentSession::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Create an immediately usable delegation for the bound user.
    pub async fn create_agent_session(&self) -> Result<AgentCredential, Error> {
        match self
            .open(msg::CreateAgentSession::Request(Empty {}))?
            .next()
            .await?
        {
            msg::CreateAgentSession::Result(v) => Ok(v),
            msg::CreateAgentSession::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Reject a pending request or revoke an active delegation.
    pub async fn revoke_agent_session(&self, input: u64) -> Result<Empty, Error> {
        match self
            .open(msg::RevokeAgentSession::Request(input))?
            .next()
            .await?
        {
            msg::RevokeAgentSession::Result(v) => Ok(v),
            msg::RevokeAgentSession::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Create, update or delete eligible entities in one write.
    pub async fn entity_writes(&self, input: AuthoredWrite) -> Result<wire::BlockFrame, Error> {
        match self.open(msg::EntityWrites::Request(input))?.next().await? {
            msg::EntityWrites::Written(v) => Ok(v),
            msg::EntityWrites::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Return the complete visible state at one committed head.
    pub async fn state_snapshot(&self) -> Result<wire::ViewerMessage, Error> {
        match self
            .open(msg::StateSnapshot::Request(Empty {}))?
            .next()
            .await?
        {
            msg::StateSnapshot::Result(v) => Ok(*v),
            msg::StateSnapshot::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Expose only the current viewer scope. Sidecars precede the snapshot.
    /// Follow it in order with changes, sidecars or heartbeats. Refuse if
    /// Subscribe or SubscribeState is opening, following or stopping on this
    /// connection. Leave that exchange running.
    /// After Stop, accept updates already in flight until Stopped.
    /// A Stop crossing Stopped has no further effect.
    pub fn subscribe_state(&self) -> Result<Exchange<msg::SubscribeState>, Error> {
        self.open(msg::SubscribeState::Request(Empty {}))
    }
}
impl Client {
    /// Filter by space and deployment view access before counting and paging.
    /// Order by deletion write descending, then ID ascending. Limits outside
    /// 1 through 200 select 25 items.
    pub async fn recently_deleted(&self, input: DeletedFilter) -> Result<DeletedPage, Error> {
        match self
            .open(msg::RecentlyDeleted::Request(input))?
            .next()
            .await?
        {
            msg::RecentlyDeleted::Result(v) => Ok(v),
            msg::RecentlyDeleted::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// List available source versions for a deployment.
    pub async fn deployment_versions(&self, input: VersionQuery) -> Result<SourceVersions, Error> {
        match self
            .open(msg::DeploymentVersions::Request(input))?
            .next()
            .await?
        {
            msg::DeploymentVersions::Result(v) => Ok(v),
            msg::DeploymentVersions::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Require cluster update access. Trim the repository and advance its reset
    /// version once per accepted request. Return the scoped receipt on commit.
    pub async fn reset_nix_store(&self, input: String) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::ResetNixStore::Request(input))?
            .next()
            .await?
        {
            msg::ResetNixStore::Result(v) => Ok(*v),
            msg::ResetNixStore::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Check the supplied source and requested selections. A configured
    /// repository token stays on the server.
    pub async fn validate_repository(&self, input: SourceCheck) -> Result<SourceFindings, Error> {
        match self
            .open(msg::ValidateRepository::Request(input))?
            .next()
            .await?
        {
            msg::ValidateRepository::Result(v) => Ok(v),
            msg::ValidateRepository::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// List available software releases for a version.
    pub async fn releases(&self, input: String) -> Result<Vec<Release>, Error> {
        match self.open(msg::Releases::Request(input))?.next().await? {
            msg::Releases::Result(v) => Ok(v),
            msg::Releases::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    pub async fn archive_status(&self) -> Result<ArchiveSummary, Error> {
        match self
            .open(msg::ArchiveStatus::Request(Empty {}))?
            .next()
            .await?
        {
            msg::ArchiveStatus::Result(v) => Ok(v),
            msg::ArchiveStatus::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    pub async fn deployment_logs(&self, input: LogQuery) -> Result<LogResults, Error> {
        match self
            .open(msg::DeploymentLogs::Request(input))?
            .next()
            .await?
        {
            msg::DeploymentLogs::Result(v) => Ok(v),
            msg::DeploymentLogs::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    pub async fn run_report(&self, input: Run) -> Result<Report, Error> {
        match self.open(msg::RunReport::Request(input))?.next().await? {
            msg::RunReport::Result(v) => Ok(v),
            msg::RunReport::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Deliver preparation output in order. Failed may follow a partial result.
    pub fn prepare_output(
        &self,
        input: DeploymentVersion,
    ) -> Result<Exchange<msg::PrepareOutput>, Error> {
        self.open(msg::PrepareOutput::Request(input))
    }
}
impl Client {
    /// Return the requested mode for workload or node metrics. An absent sample
    /// in a range represents a gap.
    pub async fn metrics(&self, input: MetricsQuery) -> Result<MetricResults, Error> {
        match self.open(msg::Metrics::Request(input))?.next().await? {
            msg::Metrics::Result(v) => Ok(v),
            msg::Metrics::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Deliver a pinned version in order. Only Finished completes the download.
    pub fn download_asset(
        &self,
        input: core::AssetRef,
    ) -> Result<Exchange<msg::DownloadAsset>, Error> {
        self.open(msg::DownloadAsset::Request(input))
    }
}
impl Client {
    /// Begin declares the exact byte count. Stored acknowledges
    /// committed registration. Claim content_id in a separate asset write
    /// by the same session before expires_at (Unix milliseconds).
    pub fn upload_asset(&self, input: u64) -> Result<Exchange<msg::UploadAsset>, Error> {
        self.open(msg::UploadAsset::Begin(input))
    }
}
impl Client {
    /// Seal and commit the generated value. Return only the scoped receipt.
    pub async fn generate_secret(
        &self,
        input: GeneratePassword,
    ) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::GenerateSecret::Request(input))?
            .next()
            .await?
        {
            msg::GenerateSecret::Result(v) => Ok(*v),
            msg::GenerateSecret::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Authorize reveal for the requested version before returning plaintext.
    pub async fn reveal_secret(&self, input: core::SecretRef) -> Result<Vec<u8>, Error> {
        match self.open(msg::RevealSecret::Request(input))?.next().await? {
            msg::RevealSecret::Result(v) => Ok(v),
            msg::RevealSecret::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Return findings without exposing the certificate key.
    pub async fn check_certificate(
        &self,
        input: CertificateQuery,
    ) -> Result<CertificateCheck, Error> {
        match self
            .open(msg::CheckCertificate::Request(input))?
            .next()
            .await?
        {
            msg::CheckCertificate::Result(v) => Ok(v),
            msg::CheckCertificate::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    pub async fn unlock_secrets(&self, input: RootProof) -> Result<SecretsStatus, Error> {
        match self
            .open(msg::UnlockSecrets::Request(input))?
            .next()
            .await?
        {
            msg::UnlockSecrets::Result(v) => Ok(v),
            msg::UnlockSecrets::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// A caller allowed to create nodes can obtain the SHA-256 digest of the
    /// cluster CA public key encoded as DER SubjectPublicKeyInfo.
    pub async fn cluster_ca_fingerprint(&self) -> Result<[u8; 32], Error> {
        match self
            .open(msg::ClusterCaFingerprint::Request(Empty {}))?
            .next()
            .await?
        {
            msg::ClusterCaFingerprint::Result(v) => Ok(v),
            msg::ClusterCaFingerprint::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Verify the invite and signed CSR against the proposed node identifier.
    /// The committed receipt contains only the requested node.
    pub async fn enrollment_request(&self, input: Enrollment) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::EnrollmentRequest::Request(input))?
            .next()
            .await?
        {
            msg::EnrollmentRequest::Written(v) => Ok(v),
            msg::EnrollmentRequest::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Poll with a signed CSR for the same key, including after restart or
    /// expiry. A current secondary member receives a freshly issued certificate.
    pub fn enrollment_status(
        &self,
        input: CertificateRequest,
    ) -> Result<Exchange<msg::EnrollmentStatus>, Error> {
        self.open(msg::EnrollmentStatus::Request(input))
    }
}
impl Client {
    /// Move a deployment and update its references.
    pub async fn deployment_move(&self, input: AuthoredWrite) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::DeploymentMove::Request(input))?
            .next()
            .await?
        {
            msg::DeploymentMove::Written(v) => Ok(v),
            msg::DeploymentMove::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Move a plain value and update its references.
    pub async fn plain_value_move(&self, input: AuthoredWrite) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::PlainValueMove::Request(input))?
            .next()
            .await?
        {
            msg::PlainValueMove::Written(v) => Ok(v),
            msg::PlainValueMove::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Move an asset and update its references.
    pub async fn asset_move(&self, input: AuthoredWrite) -> Result<wire::BlockFrame, Error> {
        match self.open(msg::AssetMove::Request(input))?.next().await? {
            msg::AssetMove::Written(v) => Ok(v),
            msg::AssetMove::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Seal a new secret value and optionally update pinned deployments.
    pub async fn secret_value(&self, input: AuthoredWrite) -> Result<wire::BlockFrame, Error> {
        match self.open(msg::SecretValue::Request(input))?.next().await? {
            msg::SecretValue::Written(v) => Ok(v),
            msg::SecretValue::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Change a secret’s key or directory while retaining its value.
    pub async fn secret_placement(&self, input: AuthoredWrite) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::SecretPlacement::Request(input))?
            .next()
            .await?
        {
            msg::SecretPlacement::Written(v) => Ok(v),
            msg::SecretPlacement::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Omit value and sealed. The primary reseals for the clone ID.
    pub async fn secret_move(&self, input: AuthoredWrite) -> Result<wire::BlockFrame, Error> {
        match self.open(msg::SecretMove::Request(input))?.next().await? {
            msg::SecretMove::Written(v) => Ok(v),
            msg::SecretMove::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Update viewer-visible fields while preserving hidden state.
    pub async fn viewed_updates(&self, input: AuthoredWrite) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::ViewedUpdates::Request(input))?
            .next()
            .await?
        {
            msg::ViewedUpdates::Written(v) => Ok(v),
            msg::ViewedUpdates::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Approve a user with grants or reject the pending account.
    pub async fn user_approval(&self, input: AuthoredWrite) -> Result<wire::BlockFrame, Error> {
        match self.open(msg::UserApproval::Request(input))?.next().await? {
            msg::UserApproval::Written(v) => Ok(v),
            msg::UserApproval::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Only an entitled node can obtain the repository credential. Absent if
    /// none is configured.
    pub async fn github_credentials(&self) -> Result<Option<RepositoryCredential>, Error> {
        match self
            .open(msg::GithubCredentials::Request(Empty {}))?
            .next()
            .await?
        {
            msg::GithubCredentials::Result(v) => Ok(v),
            msg::GithubCredentials::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Deliver the version the node is entitled to read.
    pub fn asset(&self, input: core::AssetRef) -> Result<Exchange<msg::Asset>, Error> {
        self.open(msg::Asset::Request(input))
    }
}
impl ClusterClient {
    /// Resolve the batch at one committed head. Refuse the entire batch
    /// if any requested version is outside the node's current inputs.
    pub async fn runtime_inputs(
        &self,
        input: RuntimeInputRefs,
    ) -> Result<RuntimeInputValues, Error> {
        match self
            .open(msg::RuntimeInputs::Request(input))?
            .next()
            .await?
        {
            msg::RuntimeInputs::Result(v) => Ok(v),
            msg::RuntimeInputs::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Return issued material for a deployment served by the node.
    pub async fn issued_tls(&self, input: DeploymentVersion) -> Result<IssuedTls, Error> {
        match self.open(msg::IssuedTls::Request(input))?.next().await? {
            msg::IssuedTls::Result(v) => Ok(v),
            msg::IssuedTls::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Renew for the authenticated secondary's own key. Apply the same
    /// membership and issuance rules as Client.EnrollmentStatus.
    pub async fn renew_certificate(&self) -> Result<RenewedCertificate, Error> {
        match self
            .open(msg::RenewCertificate::Request(Empty {}))?
            .next()
            .await?
        {
            msg::RenewCertificate::Result(v) => Ok(v),
            msg::RenewCertificate::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Reconcile the supplied inventories in the day range. An omitted kind is
    /// unchanged. A present empty list states the node holds none.
    pub async fn chunks_sync(&self, input: ChunkInventory) -> Result<SyncCounts, Error> {
        match self.open(msg::ChunksSync::Request(input))?.next().await? {
            msg::ChunksSync::Result(v) => Ok(v),
            msg::ChunksSync::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Assign uploads for eligible chunks excluding work already in progress.
    pub async fn chunks_upload_work(&self, input: WorkRequest) -> Result<UploadWork, Error> {
        match self
            .open(msg::ChunksUploadWork::Request(input))?
            .next()
            .await?
        {
            msg::ChunksUploadWork::Result(v) => Ok(v),
            msg::ChunksUploadWork::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Record completed uploads and return the number archived.
    pub async fn chunks_uploaded(&self, input: Vec<ChunkRef>) -> Result<u32, Error> {
        match self
            .open(msg::ChunksUploaded::Request(input))?
            .next()
            .await?
        {
            msg::ChunksUploaded::Result(v) => Ok(v),
            msg::ChunksUploaded::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// The node is the client. After Welcome, writes and reverse queries
    /// advance independently. Resets replaces the outstanding set. Eviction
    /// ends the node session.
    pub fn connect(&self, input: NodeHello) -> Result<Exchange<msg::Connect>, Error> {
        self.open(msg::Connect::Hello(input))
    }
}
impl ClusterClient {
    /// Follow the node projection from its distributor. Snapshot sets the
    /// snapshot flag. Each Update clears it.
    /// After Stop, accept updates already in flight until Stopped.
    /// A Stop crossing Stopped has no further effect.
    pub fn follow_projection(&self) -> Result<Exchange<msg::FollowProjection>, Error> {
        self.open(msg::FollowProjection::Request(Empty {}))
    }
}
impl ClusterClient {
    /// Submit one ordered batch of instance status versions.
    pub async fn instance_statuses(&self, input: AuthoredWrite) -> Result<NodeReceipt, Error> {
        match self
            .open(msg::InstanceStatuses::Request(input))?
            .next()
            .await?
        {
            msg::InstanceStatuses::Written(v) => Ok(v),
            msg::InstanceStatuses::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Report reconciliation progress to the primary.
    pub async fn network_status(&self, input: NetworkProgress) -> Result<Empty, Error> {
        match self
            .open(msg::NetworkStatus::Request(input))?
            .next()
            .await?
        {
            msg::NetworkStatus::Result(v) => Ok(v),
            msg::NetworkStatus::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Record a failed issuance attempt from the primary node.
    pub async fn acme_attempt_failure(&self, input: AuthoredWrite) -> Result<NodeReceipt, Error> {
        match self
            .open(msg::AcmeAttemptFailure::Request(input))?
            .next()
            .await?
        {
            msg::AcmeAttemptFailure::Written(v) => Ok(v),
            msg::AcmeAttemptFailure::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Report the node’s part of an issuance attempt.
    pub async fn acme_attempt_report(&self, input: AuthoredWrite) -> Result<NodeReceipt, Error> {
        match self
            .open(msg::AcmeAttemptReport::Request(input))?
            .next()
            .await?
        {
            msg::AcmeAttemptReport::Written(v) => Ok(v),
            msg::AcmeAttemptReport::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Submit an issued certificate and complete the issuance attempt.
    pub async fn acme_attempt_certificate(
        &self,
        input: AuthoredWrite,
    ) -> Result<NodeReceipt, Error> {
        match self
            .open(msg::AcmeAttemptCertificate::Request(input))?
            .next()
            .await?
        {
            msg::AcmeAttemptCertificate::Written(v) => Ok(v),
            msg::AcmeAttemptCertificate::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Update the node’s self-reported configuration.
    pub async fn node_report(&self, input: AuthoredWrite) -> Result<NodeReceipt, Error> {
        match self.open(msg::NodeReport::Request(input))?.next().await? {
            msg::NodeReport::Written(v) => Ok(v),
            msg::NodeReport::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Record a version of the node’s reconciliation status.
    pub async fn node_status(&self, input: AuthoredWrite) -> Result<NodeReceipt, Error> {
        match self.open(msg::NodeStatus::Request(input))?.next().await? {
            msg::NodeStatus::Written(v) => Ok(v),
            msg::NodeStatus::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Create a service-account session for an instance on this node.
    pub async fn instance_session(&self, input: AuthoredWrite) -> Result<NodeReceipt, Error> {
        match self
            .open(msg::InstanceSession::Request(input))?
            .next()
            .await?
        {
            msg::InstanceSession::Written(v) => Ok(v),
            msg::InstanceSession::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
