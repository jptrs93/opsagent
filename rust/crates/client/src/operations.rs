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
    /// Independent Ingress versions are outside deployment history.
    /// Within a block, list the newest write first across both partitions.
    /// For the same write, list configurations first, then statuses by
    /// instance ID and newest version.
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
    /// Close a read session using the authenticated connection in either
    /// trust mode. Supply a nonce. A write proof is optional.
    pub async fn revoke_session(&self, input: ProposedWrite) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::RevokeSession::Request(input))?
            .next()
            .await?
        {
            msg::RevokeSession::Written(v) => Ok(v),
            msg::RevokeSession::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Return the account of the bound user: its name, its sign-in methods,
    /// its passkeys and its signing context.
    pub async fn account(&self) -> Result<AccountView, Error> {
        match self.open(msg::Account::Request(Empty {}))?.next().await? {
            msg::Account::Result(v) => Ok(v),
            msg::Account::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Any one signer of the root reads the administrator list.
    pub fn root_admins(&self) -> Result<Exchange<msg::RootAdmins>, Error> {
        self.open(msg::RootAdmins::Begin(Empty {}))
    }
}
impl Client {
    /// The root signs a complete replacement of the sign-in methods of an
    /// administrator. Sign in separately with the new credential after commit.
    pub async fn recover_root_admin(&self, input: ProposedWrite) -> Result<Empty, Error> {
        match self
            .open(msg::RecoverRootAdmin::Request(input))?
            .next()
            .await?
        {
            msg::RecoverRootAdmin::Result(v) => Ok(v),
            msg::RecoverRootAdmin::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Consume an agent invite and start a pending request.
    pub async fn request_agent_session(
        &self,
        input: AgentAccessRequest,
    ) -> Result<AgentRequest, Error> {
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
    /// Present the pickup secret. Propose the key activation alone.
    /// The leader activates the session in the following write.
    pub async fn collect_agent_session(
        &self,
        input: AgentCollection,
    ) -> Result<AgentPickup, Error> {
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
    /// Close a read session using the authenticated connection in either
    /// trust mode. Supply a nonce. A write proof is optional.
    pub async fn revoke_agent_session(
        &self,
        input: ProposedWrite,
    ) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::RevokeAgentSession::Request(input))?
            .next()
            .await?
        {
            msg::RevokeAgentSession::Written(v) => Ok(v),
            msg::RevokeAgentSession::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Create, update or delete eligible entities in one write.
    /// Reference only entities live before this write. A pin may use a
    /// version updated here. Neither placeholders nor guessed IDs may
    /// refer to a create in this write.
    /// A user may rename their own account with a complete UserProfile update.
    /// In both modes the author's permanent UserKey must sign the
    /// entire write if it creates a service account, changes a grant or
    /// grant template, changes the public origin, or accepts a worker's enrolment (EnrollmentRequested
    /// to MemberActive).
    /// An Ingress targets existing deployments. Its edit writes no
    /// deployment version and requires no replacement instance.
    /// Create each PlainValue or Asset immediately followed by its placement.
    /// Rename a file or change its directory by updating the placement alone.
    /// To delete a file, delete the placement immediately before its resource.
    pub async fn entity_writes(&self, input: ProposedWrite) -> Result<wire::BlockFrame, Error> {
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
    /// Trim the repository and create or advance its NixStoreGeneration
    /// once per accepted request. Return the scoped receipt on commit.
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
    /// Check selections against the named definition. No credential is returned.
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
    /// Return the state of the archive of logs and metrics for each node.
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
    /// Search the logs of a deployment, or of a component of a node, in a time
    /// range. Each field of the scope narrows the search. Return at most
    /// limit records, with the statistics of the search. A request that
    /// accepts a compression may be answered with CompressedResult, the
    /// encoded LogResults compressed.
    pub fn deployment_logs_wire(
        &self,
        input: LogQuery,
    ) -> Result<Exchange<msg::DeploymentLogs>, Error> {
        self.open(msg::DeploymentLogs::Request(input))
    }
}
impl Client {
    /// Return the report of one run of an instance: its times, its exit, its
    /// log lines and its warnings.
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
    /// Transient. Verify the exact version, requester, single-use recipient
    /// key, observed block and expiry before forwarding the same request.
    /// The end requester signs the release digest in both trust modes.
    pub async fn reveal_secret_wire(&self, input: ReleaseRequest) -> Result<ReleasedValue, Error> {
        match self
            .open(msg::RevealSecret::Request(Box::new(input)))?
            .next()
            .await?
        {
            msg::RevealSecret::Result(v) => Ok(v),
            msg::RevealSecret::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Primary credentials only. For a custodial certificate the authorized
    /// client opens the release and checks the key locally.
    pub async fn check_certificate_wire(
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
    /// Verify the invite and signed CSR against the proposed TLS key fingerprint.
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
    /// Poll with proof of the existing TLS key. Acceptance returns the
    /// assigned identity, routes and signed control history.
    pub fn enrollment_status(
        &self,
        input: CertificateRequest,
    ) -> Result<Exchange<msg::EnrollmentStatus>, Error> {
        self.open(msg::EnrollmentStatus::Request(input))
    }
}
impl Client {
    /// Move a deployment and update its references. Delete or retarget
    /// every Ingress naming the deployment before moving it across spaces.
    /// In both modes a move that changes a grant or grant template
    /// requires the author's permanent UserKey to sign the entire write.
    pub async fn deployment_move(&self, input: ProposedWrite) -> Result<wire::BlockFrame, Error> {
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
    pub async fn plain_value_move(&self, input: ProposedWrite) -> Result<wire::BlockFrame, Error> {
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
    pub async fn asset_move(&self, input: ProposedWrite) -> Result<wire::BlockFrame, Error> {
        match self.open(msg::AssetMove::Request(input))?.next().await? {
            msg::AssetMove::Written(v) => Ok(v),
            msg::AssetMove::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Create a secret and its placement or update its value and optionally repin
    /// deployments and ingress certificates. The client encrypts the value
    /// to the key of the scope of the secret: its space, or the leader
    /// scope for a secret of the cluster. The placement is present only
    /// on creation. Sign the encrypted parts as specified by CustodialWriteParts.
    pub async fn secret_value_wire(&self, input: SecretWrite) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::SecretValue::Request(Box::new(input)))?
            .next()
            .await?
        {
            msg::SecretValue::Written(v) => Ok(v),
            msg::SecretValue::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// The authorised client opens the pinned source and supplies fresh
    /// encrypted parts for the destination. Omit sealed in the clone.
    /// Create its placement under the same name, update each affected
    /// Deployment or Ingress pin to version 1 of the clone, then delete
    /// the source placement and secret. The leader seals the wrap against
    /// the assigned ID of the clone.
    pub async fn secret_move_wire(&self, input: SecretWrite) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::SecretMove::Request(Box::new(input)))?
            .next()
            .await?
        {
            msg::SecretMove::Written(v) => Ok(v),
            msg::SecretMove::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Approve a user with grants or reject the pending account.
    /// The approver signs the decision and all grant creates together.
    /// In both modes activation after invitation or recovery requires
    /// the approver's permanent UserKey. Rejection uses a UserSigningKey.
    /// Both bind the pending user's unrevoked credentials by admission digest.
    /// Submit the complete User and change only its status.
    pub async fn user_approval(&self, input: ProposedWrite) -> Result<wire::BlockFrame, Error> {
        match self.open(msg::UserApproval::Request(input))?.next().await? {
            msg::UserApproval::Written(v) => Ok(v),
            msg::UserApproval::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Return the established write key of a scope. A pending latest epoch
    /// returns Unavailable until the custodian completes its exchange.
    pub async fn custodial_key_wire(
        &self,
        input: CustodialKeyRequest,
    ) -> Result<CustodyKeyContext, Error> {
        match self.open(msg::CustodialKey::Request(input))?.next().await? {
            msg::CustodialKey::Result(v) => Ok(v),
            msg::CustodialKey::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Authorise one temporary public key using an existing permanent credential.
    pub async fn enable_writes(&self, input: ProposedWrite) -> Result<wire::BlockFrame, Error> {
        match self.open(msg::EnableWrites::Request(input))?.next().await? {
            msg::EnableWrites::Written(v) => Ok(v),
            msg::EnableWrites::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Revoke one temporary signing key of the authenticated user.
    pub async fn revoke_user_signing_key(
        &self,
        input: ProposedWrite,
    ) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::RevokeUserSigningKey::Request(input))?
            .next()
            .await?
        {
            msg::RevokeUserSigningKey::Written(v) => Ok(v),
            msg::RevokeUserSigningKey::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Revoke one permanent key of the caller. Keep a usable login method.
    /// In both modes a live permanent key of the owner signs and another
    /// permanent key must remain. Both native keys and passkeys qualify.
    pub async fn revoke_user_key(&self, input: ProposedWrite) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::RevokeUserKey::Request(input))?
            .next()
            .await?
        {
            msg::RevokeUserKey::Written(v) => Ok(v),
            msg::RevokeUserKey::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Endorse a new permanent key with an existing credential of its owner.
    pub async fn register_user_key(&self, input: ProposedWrite) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::RegisterUserKey::Request(input))?
            .next()
            .await?
        {
            msg::RegisterUserKey::Written(v) => Ok(v),
            msg::RegisterUserKey::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// The root signs a new user, its profile, its cluster administrator grant and one
    /// permanent credential. No login.
    pub async fn admit_admin(&self, input: ProposedWrite) -> Result<Empty, Error> {
        match self.open(msg::AdmitAdmin::Request(input))?.next().await? {
            msg::AdmitAdmin::Result(v) => Ok(v),
            msg::AdmitAdmin::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// A validated recovery link discloses the target's complete User.
    pub async fn check_signed_link(
        &self,
        input: SignedLinkCheck,
    ) -> Result<RedemptionContext, Error> {
        match self
            .open(msg::CheckSignedLink::Request(input))?
            .next()
            .await?
        {
            msg::CheckSignedLink::Result(v) => Ok(v),
            msg::CheckSignedLink::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Submit a signed CreateInvite or CreateRecovery and return its allocated parent ID.
    pub async fn create_signed_link(&self, input: ProposedWrite) -> Result<u64, Error> {
        match self
            .open(msg::CreateSignedLink::Request(input))?
            .next()
            .await?
        {
            msg::CreateSignedLink::Result(v) => Ok(v),
            msg::CreateSignedLink::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Submit AcceptInvite or RedeemRecovery signed by the stored copy key.
    /// Return the locked user ID.
    pub async fn submit_signed_link(&self, input: ProposedWrite) -> Result<u64, Error> {
        match self
            .open(msg::SubmitSignedLink::Request(input))?
            .next()
            .await?
        {
            msg::SubmitSignedLink::Result(v) => Ok(v),
            msg::SubmitSignedLink::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Register a fresh copy of a user, node or agent invitation or recovery.
    /// The issuer signs a normal create with ID zero before sharing the URL.
    /// Return its committed ID. Registration consumes no use.
    pub async fn register_link_key(&self, input: ProposedWrite) -> Result<u64, Error> {
        match self
            .open(msg::RegisterLinkKey::Request(input))?
            .next()
            .await?
        {
            msg::RegisterLinkKey::Result(v) => Ok(v),
            msg::RegisterLinkKey::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Approve the requested key. The leader records the read session approval separately.
    pub async fn approve_agent_key(&self, input: ProposedWrite) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::ApproveAgentKey::Request(input))?
            .next()
            .await?
        {
            msg::ApproveAgentKey::Written(v) => Ok(v),
            msg::ApproveAgentKey::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Revoke one agent signing key independently of the read session.
    pub async fn revoke_agent_signing_key(
        &self,
        input: ProposedWrite,
    ) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::RevokeAgentSigningKey::Request(input))?
            .next()
            .await?
        {
            msg::RevokeAgentSigningKey::Written(v) => Ok(v),
            msg::RevokeAgentSigningKey::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Revoke an invitation or recovery link. Include both partitions.
    pub async fn revoke_link(&self, input: ProposedWrite) -> Result<wire::BlockFrame, Error> {
        match self.open(msg::RevokeLink::Request(input))?.next().await? {
            msg::RevokeLink::Written(v) => Ok(v),
            msg::RevokeLink::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Prove possession of a live Ed25519 or P-256 key. Consume the
    /// challenge once. Only the resulting read session enters the log.
    pub fn key_login(&self) -> Result<Exchange<msg::KeyLogin>, Error> {
        self.open(msg::KeyLogin::Begin(Empty {}))
    }
}
impl Client {
    /// Read the control sequence, the key inventory, the recovery coverage
    /// and the pending work of the key reconciler. It supplies no recovery
    /// copy. The numbers 18, 74 and 75 belonged to operations of the
    /// earlier key design. None is used again.
    pub fn root_recovery(&self) -> Result<Exchange<msg::RootRecovery>, Error> {
        self.open(msg::RootRecovery::Begin(Empty {}))
    }
}
impl Client {
    /// Reserve the next custodial key epoch of one scope: a space, ingress
    /// or the leader scope. Existing ciphertext retains its original key.
    /// The receipt confirms reservation. The custodians establish the key
    /// of a space or of ingress through AcquireCustody. The leader
    /// establishes the key of the leader scope alone.
    pub async fn rotate_custodial_keys(
        &self,
        input: ProposedWrite,
    ) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::RotateCustodialKeys::Request(input))?
            .next()
            .await?
        {
            msg::RotateCustodialKeys::Written(v) => Ok(v),
            msg::RotateCustodialKeys::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// A holder of a recovery key takes the part of a donor for one entitled
    /// principal. Repeat the request while missing is not empty. A request of
    /// the principal waits for the root for ten seconds after each call.
    /// Nothing is recorded under this operation. AcquireCustody records the
    /// pair of a join under Tdh2a. The number 78 is not used: a control
    /// decision grants custody.
    pub async fn restore_custody(
        &self,
        input: CustodyRestoreRequest,
    ) -> Result<CustodyRestoreStatus, Error> {
        match self
            .open(msg::RestoreCustody::Request(input))?
            .next()
            .await?
        {
            msg::RestoreCustody::Result(v) => Ok(v),
            msg::RestoreCustody::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Any caller relays a signed control decision. The leader verifies it
    /// and applies it through System.ApplyControl at the start of its next
    /// block.
    pub async fn submit_control(&self, input: ControlSubmission) -> Result<Empty, Error> {
        match self
            .open(msg::SubmitControl::Request(Box::new(input)))?
            .next()
            .await?
        {
            msg::SubmitControl::Result(v) => Ok(v),
            msg::SubmitControl::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Reserve the next version of the guard key. Existing values keep the
    /// version that sealed them. The receipt confirms the reservation. The
    /// leader establishes the version through EstablishGuardKey.
    pub async fn rotate_guard_key(&self, input: ProposedWrite) -> Result<wire::BlockFrame, Error> {
        match self
            .open(msg::RotateGuardKey::Request(input))?
            .next()
            .await?
        {
            msg::RotateGuardKey::Written(v) => Ok(v),
            msg::RotateGuardKey::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// One signer of the root reads stored recovery copies, to open them
    /// with a recovery key it holds. Writes nothing.
    pub fn recovery_copies(&self) -> Result<Exchange<msg::RecoveryCopies>, Error> {
        self.open(msg::RecoveryCopies::Begin(Empty {}))
    }
}
impl Client {
    /// The root creates recovery copies for the current recipients from
    /// material that the recovery client opened locally with an older
    /// recovery key.
    pub async fn rewrap_recovery(&self, input: ProposedWrite) -> Result<Empty, Error> {
        match self
            .open(msg::RewrapRecovery::Request(input))?
            .next()
            .await?
        {
            msg::RewrapRecovery::Result(v) => Ok(v),
            msg::RewrapRecovery::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// The root deletes recovery copies of earlier recipient references
    /// once copies for the current ones exist.
    pub async fn retire_recovery_copies(&self, input: ProposedWrite) -> Result<Empty, Error> {
        match self
            .open(msg::RetireRecoveryCopies::Request(input))?
            .next()
            .await?
        {
            msg::RetireRecoveryCopies::Result(v) => Ok(v),
            msg::RetireRecoveryCopies::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// What a read session sees of control: the control sequence number,
    /// head and state, the recovery coverage and the pending work of the
    /// key reconciler. The caller trusts the leader for it. A reader that
    /// verifies takes the control sequence itself.
    pub async fn control_status(&self) -> Result<ControlStatusReport, Error> {
        match self
            .open(msg::ControlStatus::Request(Empty {}))?
            .next()
            .await?
        {
            msg::ControlStatus::Result(v) => Ok(*v),
            msg::ControlStatus::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl Client {
    /// Public evidence for bootstrap and refresh. Verify from a trusted pin.
    pub async fn read_control(&self, input: ControlQuery) -> Result<ClusterBootstrap, Error> {
        match self.open(msg::ReadControl::Request(input))?.next().await? {
            msg::ReadControl::Result(v) => Ok(*v),
            msg::ReadControl::Refused(e) => Err(e.into()),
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
    pub async fn runtime_inputs_wire(&self, input: InputRequest) -> Result<InputReleases, Error> {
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
    /// Exchange only control evidence until the peer's current role is known.
    pub async fn connect(&self, input: MemberHello) -> Result<ClusterBootstrap, Error> {
        match self.open(msg::Connect::Hello(input))?.next().await? {
            msg::Connect::Welcome(v) => Ok(*v),
            msg::Connect::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Submit one ordered batch of instance status versions.
    /// A create uses the existing instance ID.
    pub async fn instance_statuses(&self, input: ProposedWrite) -> Result<NodeReceipt, Error> {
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
    /// Record a failed issuance attempt from the leader.
    pub async fn acme_attempt_failure(&self, input: ProposedWrite) -> Result<NodeReceipt, Error> {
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
    pub async fn acme_attempt_report(&self, input: ProposedWrite) -> Result<NodeReceipt, Error> {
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
    /// Sign the secret and attempt update together using the ordinary write proof.
    /// Pin a new secret by mutation 0 at version 1.
    pub async fn acme_attempt_certificate(
        &self,
        input: CertificateWrite,
    ) -> Result<NodeReceipt, Error> {
        match self
            .open(msg::AcmeAttemptCertificate::Request(Box::new(input)))?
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
    pub async fn node_report(&self, input: ProposedWrite) -> Result<NodeReceipt, Error> {
        match self.open(msg::NodeReport::Request(input))?.next().await? {
            msg::NodeReport::Written(v) => Ok(v),
            msg::NodeReport::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Record a version of the node’s reconciliation status.
    /// A create uses the existing node ID.
    pub async fn node_status(&self, input: ProposedWrite) -> Result<NodeReceipt, Error> {
        match self.open(msg::NodeStatus::Request(input))?.next().await? {
            msg::NodeStatus::Written(v) => Ok(v),
            msg::NodeStatus::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Create a service-account session for an instance on this node.
    pub async fn instance_session(&self, input: ProposedWrite) -> Result<NodeReceipt, Error> {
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
impl ClusterClient {
    /// A holder reconciles one missing epoch. The leader admits a single
    /// mint for a pending key. Established keys always require a donor.
    /// For MintConfirmation sign SHA-256 of "OpenDeploy/node-write/v1",
    /// tenant ID, big-endian u32 operation ID and the fixed signing
    /// fields in Appendix F. The proposal header must name AcquireCustody.
    pub fn acquire_custody(
        &self,
        input: AcquireRequest,
    ) -> Result<Exchange<msg::AcquireCustody>, Error> {
        self.open(msg::AcquireCustody::Request(input))
    }
}
impl ClusterClient {
    /// The latest epoch of the ingress scope must be established. Return
    /// Unavailable while a custodian is minting it.
    pub async fn ingress_key(&self) -> Result<CustodyKeyContext, Error> {
        match self
            .open(msg::IngressKey::Request(Empty {}))?
            .next()
            .await?
        {
            msg::IngressKey::Result(v) => Ok(v),
            msg::IngressKey::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// A standby derives its required inventory from accepted history.
    /// RetryAfter is in milliseconds. A new attempt uses a fresh recipient.
    /// Persist each item before reporting it through Cluster.ReportInventory.
    pub fn acquire_primary_material(
        &self,
        input: KeyRequest,
    ) -> Result<Exchange<msg::AcquirePrimaryMaterial>, Error> {
        self.open(msg::AcquirePrimaryMaterial::Request(input))
    }
}
impl ClusterClient {
    /// Report the material held by a participating principal.
    pub async fn report_inventory(&self, input: ProposedWrite) -> Result<NodeReceipt, Error> {
        match self
            .open(msg::ReportInventory::Request(input))?
            .next()
            .await?
        {
            msg::ReportInventory::Written(v) => Ok(v),
            msg::ReportInventory::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// The member is the client. After Welcome, writes and reverse queries
    /// advance independently. Resets replaces a worker’s outstanding set. Eviction
    /// ends the node session.
    ///
    /// Direct Projection starts with a snapshot at the published head H.
    /// With delegated set, the leader sends no projection frames. Reconnect
    /// on control change. DistributionRequest goes to the supplier separately.
    /// Core receives Replay after core_through through H, then CaughtUp(H)
    /// and a Core frame for every live block, including reported-only blocks.
    /// Entities receives the same replay, then EntitySnapshot at H.
    /// Each EntityUpdate pairs a core frame with the scope changes in that block.
    /// Only Projection receives projection frames.
    /// Full receives Replay after full_through through H, then CaughtUp(H)
    /// and one Full per live block. Full consumers derive their own views.
    /// A matching cursor at H skips replay. If the stored position is
    /// outside the accepted prefix, return the accepted control sequence.
    /// Rebuild from a common prefix before resuming.
    /// On a mode change the leader ends the connection. Negotiate again.
    /// A downgrade suspends service but cannot authorize key destruction.
    pub fn subscribe(
        &self,
        input: SubscriptionRequest,
    ) -> Result<Exchange<msg::ClusterSubscribe>, Error> {
        self.open(msg::ClusterSubscribe::Hello(input))
    }
}
impl ClusterClient {
    /// Publish or withdraw the participant's own routes.
    pub async fn publish_connectivity(&self, input: ProposedWrite) -> Result<NodeReceipt, Error> {
        match self
            .open(msg::PublishConnectivity::Request(input))?
            .next()
            .await?
        {
            msg::PublishConnectivity::Written(v) => Ok(v),
            msg::PublishConnectivity::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
impl ClusterClient {
    /// Supply a worker projection at the control head agreed with the leader.
    /// Authenticate the worker by its current transport key. Its identity
    /// selects the projection. End the exchange on loss of authority.
    pub fn distribute(
        &self,
        input: DistributionRequest,
    ) -> Result<Exchange<msg::Distribute>, Error> {
        self.open(msg::Distribute::Request(input))
    }
}
impl ClusterClient {
    /// Request one exact source credential using the secret release exchange.
    pub async fn source_credential(&self, input: ReleaseRequest) -> Result<InputRelease, Error> {
        match self
            .open(msg::SourceCredential::Request(Box::new(input)))?
            .next()
            .await?
        {
            msg::SourceCredential::Result(v) => Ok(v),
            msg::SourceCredential::Refused(e) => Err(e.into()),
            _ => unreachable!("the graph permits only a result or refusal"),
        }
    }
}
