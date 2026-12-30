// @generated from datamodel by agent-pages/generate.py. Do not edit.
use crate::{Operation, Type};

pub(crate) const TYPES: &[Type] = &[
    Type {
        name: "AccessRejection",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The author does not hold a permission, or an entity that the write names
// or adds a reference to does not exist. It does not say which of the two.
type AccessRejection {
    items@1: []AccessRejection.AccessRejectionItem
}
"####,
        holds: &["AccessRejection.AccessRejectionItem"],
    },
    Type {
        name: "AccessRejection.AccessRejectionItem",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AccessRejection.AccessRejectionItem {
    mutation@1: u32
    paths@2: []Path
    permission@3: oneof { AuthzDeploymentPermission@1: AuthzDeploymentPermission | AuthzSecretPermission@2: AuthzSecretPermission | AuthzPlainValuePermission@3: AuthzPlainValuePermission | AuthzAssetPermission@4: AuthzAssetPermission | AuthzNetworkPolicyPermission@5: AuthzNetworkPolicyPermission | AuthzServiceAccountPermission@6: AuthzServiceAccountPermission | AuthzNodePermission@7: AuthzNodePermission | AuthzSpacePermission@8: AuthzSpacePermission | AuthzNodeAccessPolicyPermission@9: AuthzNodeAccessPolicyPermission | AuthzDomainAllocationPermission@10: AuthzDomainAllocationPermission | AuthzClusterPermission@11: AuthzClusterPermission | AuthzUserPermission@12: AuthzUserPermission | AuthzClusterAccessPermission@13: AuthzClusterAccessPermission | AuthzCustodyPermission@14: AuthzCustodyPermission | AuthzSpaceAccessPermission@15: AuthzSpaceAccessPermission | AuthzClusterCustodyPermission@16: AuthzClusterCustodyPermission | AuthzClusterSourcePermission@17: AuthzClusterSourcePermission | AuthzSpaceSourcePermission@18: AuthzSpaceSourcePermission | AuthzSourcePermission@19: AuthzSourcePermission | AuthzSpaceAdministrationPermission@20: AuthzSpaceAdministrationPermission | AuthzClusterServiceAccountPermission@21: AuthzClusterServiceAccountPermission }
}
"####,
        holds: &[
            "Path",
            "AuthzDeploymentPermission",
            "AuthzSecretPermission",
            "AuthzPlainValuePermission",
            "AuthzAssetPermission",
            "AuthzNetworkPolicyPermission",
            "AuthzServiceAccountPermission",
            "AuthzNodePermission",
            "AuthzSpacePermission",
            "AuthzNodeAccessPolicyPermission",
            "AuthzDomainAllocationPermission",
            "AuthzClusterPermission",
            "AuthzUserPermission",
            "AuthzClusterAccessPermission",
            "AuthzCustodyPermission",
            "AuthzSpaceAccessPermission",
            "AuthzClusterCustodyPermission",
            "AuthzClusterSourcePermission",
            "AuthzSpaceSourcePermission",
            "AuthzSourcePermission",
            "AuthzSpaceAdministrationPermission",
            "AuthzClusterServiceAccountPermission",
        ],
    },
    Type {
        name: "AccountView",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AccountView {
    user_id@1: u64
    name@2: ?string
    email@3: ?string
    // One for each live WebAuthn UserKey of the user.
    passkeys@5: []AccountView.AccountPasskey
    status@6: User.UserStatus
    cluster_admin@7: bool
    signing@8: ?SigningContext
}
"####,
        holds: &[
            "AccountView.AccountPasskey",
            "User.UserStatus",
            "SigningContext",
        ],
    },
    Type {
        name: "AccountView.AccountPasskey",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AccountView.AccountPasskey {
    // The WebAuthn credential ID.
    id@1: bytes
    label@2: string
    // The time of the block that created the key.
    created_at@3: i64
    // The time of the newest UserSession that names the key.
    last_used_at@4: ?i64
}
"####,
        holds: &[],
    },
    Type {
        name: "AcmeIssuanceAttempt",
        entity: Some(26),
        linked: true,
        split: false,
        text: r####"// From the discussion of 2026-11-30 and 2026-12-01. Built; the behaviour is
// in docs/engineering/networking.md (ACME certificates).
//
// One attempt to obtain a certificate for one hostname from an ACME CA. The
// primary opens no order and holds no ACME account.
//
// - The primary creates an attempt when a hostname needs a certificate or a
// renewal. It names the initiator, the answering nodes and the method, and
// none of them changes afterwards. A retry or a change of initiator is a
// new attempt, so a late report from an old initiator names an attempt
// that is already closed.
// - The answering nodes are the nodes that publish the hostname when the
// attempt is created. The initiator is one of them.
// - The initiator opens the order, asks the CA to validate, generates the
// certificate key, finalises the order and registers the certificate.
// - The ACME account key of a node is generated on the node and never leaves
// it. No field refers to it. The key authorisation ends with the
// thumbprint of the account, so a posted challenge names its account.
// - For a renewal the primary names the initiator of the last issued attempt
// while that node still publishes the hostname, so the renewal is made
// under the account that holds the certificate. A renewal takes the same
// states as a first certificate.
// - The current Ingress for the hostname selects the method once for
// all HTTPS routes. An omitted certificate source selects HTTP-01.
// A retry uses the same method. No attempt tries another.
// - The answer of both methods is derived from the key authorisation: the
// body of the HTTP-01 response, or the self-signed certificate of the
// TLS-ALPN-01 handshake.
// - The issued attempt carries the public certificate chain. Each
// issuance pins an internal system secret with the private key. No deployment can bind it and
// no user can reveal it.
// The primary releases it to a node that publishes the hostname and to
// nothing else. It is found by the reference in the issued attempt and
// never by a name.
// - Requested: written by the primary.
// - ChallengePosted: written by the initiator, once it has opened the order,
// with the challenge.
// - ChallengeReady: written by the primary once every connected answering
// node has an entry in ready_reports. The initiator asks the CA to validate
// only in this state.
// - ready_reports: an answering node that serves the answer writes the
// attempt with an entry of its own, which holds the node and the time the
// node states. An entry names an answering node, a node has one entry, and
// an entry is added in ChallengePosted alone. When an entry completes the
// set, the primary writes ChallengeReady in an event of its own in the
// same block.
// - Issued: the initiator has registered the certificate.
// - Failed: written by the initiator, or by the primary when the initiator
// is lost, the attempt has run past its deadline, or the hostname has
// no current Ingress using this method. The primary creates no attempt
// for the hostname before retry_after. The initiator states retry_after,
// and it is not later than the deadline of the attempt and the delay of
// its number.
// - Since 2026-12-06 a node writes the attempt itself: the challenge, its
// ready entry and the failure are each an update of the whole attempt at
// the version after the one the node read, in an operation of their
// own (wire, OperationRule 80 to 82). The certificate is an operation
// of its own (wire, OperationRule 90 to 92): the secret of the hostname, which
// supplies encrypted private-key parts, and the attempt as Issued.
// The secret guard seals the inner wrap.
// - Requested goes straight to Issued when the CA still holds a valid
// authorisation for the account and sets no challenge.
// - attempt is 1 for a hostname with no failure since its last certificate
// and one more after each failure. The delay before the next attempt and
// the choice of the next initiator are functions of it.
// - Kept for a hostname: its last issued attempt, which is the binding of
// the hostname to its certificate, and its last attempt. Older ones are
// deleted. They are kept when no route claims the hostname, and an open
// attempt of such a hostname is closed as failed.
// - A node reads the attempts of a hostname from its projection, under acme
// in the node projection tree of the projections module. It stores the
// projection and reads it at agent start. What a node does for a hostname is a function of that
// projection and of the certificate secrets it holds, and it starts
// nothing of its own:
// no attempt                            nothing
// Requested, the node is the initiator  open the order, report the challenge
// ChallengePosted or ChallengeReady     serve the answer
// ChallengePosted, answering node       report that it serves the answer
// ChallengeReady, initiator             validate, finalise, register
// Issued                                stop serving the answer, serve the certificate
// once the node holds its secret
// Failed                                stop serving the answer
// A node that finds itself the initiator of an open attempt it holds no
// order for reports the attempt failed.
//
// The initiator encrypts the private key with a fresh DEK and wraps
// the DEK using the system custodial public key.
// A publisher obtains the pinned version and checks the key against
// the public chain before installing it. Signatures remain future work.
// A change in spaces or domain policies requires no new wrap.
//
// Open questions concern who sees attempts, whether initiator reports
// need their own record, and whether a Domain entity should hold the
// attempt references and retry_after.
type AcmeIssuanceAttempt {
    id@1: u64
    hostname@2: string
    attempt@3: u32
    method@4: Ingress.HttpsConfig.AcmeCertSource.AcmeChallenge
    initiator@5: u64
    answering_nodes@6: []u64
    state@7: AcmeIssuanceAttempt.AcmeIssuanceState
    challenge@8: ?AcmeIssuanceAttempt.AcmeChallengeAnswer
    certificate@9: ?AcmeIssuanceAttempt.AcmeIssuedCertificate
    failure@10: ?AcmeIssuanceAttempt.AcmeIssuanceFailure
    ready_reports@11: []AcmeIssuanceAttempt.AcmeChallengeReadyReport
    law initiator_answers (Value)
    law challenge_when_posted (Value)
    law certificate_when_issued (Value)
    law failure_when_failed (Value)
    law answering_nodes_not_empty (Value)
    law fixed_after_creation (Instance)
    law one_open_attempt (Entity)
    law internal_certificate (Global): The certificate pins a system secret
        with purpose IngressCertificate and the same hostname.
    law permissions (Access): Viewing an AcmeIssuanceAttempt requires
        deployment.view on every target of the current Ingress claiming its
        hostname for ACME.
}
"####,
        holds: &[
            "Ingress.HttpsConfig.AcmeCertSource.AcmeChallenge",
            "AcmeIssuanceAttempt.AcmeIssuanceState",
            "AcmeIssuanceAttempt.AcmeChallengeAnswer",
            "AcmeIssuanceAttempt.AcmeIssuedCertificate",
            "AcmeIssuanceAttempt.AcmeIssuanceFailure",
            "AcmeIssuanceAttempt.AcmeChallengeReadyReport",
        ],
    },
    Type {
        name: "AcmeIssuanceAttempt.AcmeChallengeAnswer",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AcmeIssuanceAttempt.AcmeChallengeAnswer {
    token@1: string
    key_authorization@2: string
}
"####,
        holds: &[],
    },
    Type {
        name: "AcmeIssuanceAttempt.AcmeChallengeReadyReport",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AcmeIssuanceAttempt.AcmeChallengeReadyReport {
    node@1: u64
    time@2: i64
}
"####,
        holds: &[],
    },
    Type {
        name: "AcmeIssuanceAttempt.AcmeIssuanceFailure",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AcmeIssuanceAttempt.AcmeIssuanceFailure {
    reason@1: AcmeIssuanceAttempt.AcmeIssuanceFailure.AcmeFailureReason
    retry_after@2: i64
}
"####,
        holds: &["AcmeIssuanceAttempt.AcmeIssuanceFailure.AcmeFailureReason"],
    },
    Type {
        name: "AcmeIssuanceAttempt.AcmeIssuanceFailure.AcmeFailureReason",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AcmeIssuanceAttempt.AcmeIssuanceFailure.AcmeFailureReason { Unknown=1, HostnameUnclaimed=2, PublisherChanged=3, DeadlineExceeded=4, InitiatorDisconnected=5, OrderLost=6, CaUnreachable=7, RateLimited=8, OrderRefused=9, ChallengeNotOffered=10, ValidationFailed=11 }
"####,
        holds: &[],
    },
    Type {
        name: "AcmeIssuanceAttempt.AcmeIssuanceState",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AcmeIssuanceAttempt.AcmeIssuanceState { Requested=1, ChallengePosted=2, ChallengeReady=3, Issued=4, Failed=5 }
"####,
        holds: &[],
    },
    Type {
        name: "AcmeIssuanceAttempt.AcmeIssuedCertificate",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AcmeIssuanceAttempt.AcmeIssuedCertificate {
    secret@1: SecretRef
    not_after@2: i64
    not_before@3: i64
    certificate_chain@4: bytes
    law certificate_chain_max (Value)
}
"####,
        holds: &["SecretRef"],
    },
    Type {
        name: "AcmeIssuanceAttemptWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AcmeIssuanceAttemptWrapper {
    metadata@1: WriteMetadata
    value@2: AcmeIssuanceAttempt
}
"####,
        holds: &["WriteMetadata", "AcmeIssuanceAttempt"],
    },
    Type {
        name: "AdminContext",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The current signing policy, signer keys and control reference a
// root signer needs to prepare an administrative or recovery write.
// No recovery copy or private browser credential is sent.
type AdminContext {
    tenant@1: [32]u8
    signing@2: RootSigning
    relying_party_id@4: string
    issued_at@5: i64
    // The author ID for a root write.
    control_seq@6: u32
    // The root write digest binds the proposal to this control head.
    control_head@7: [32]u8
    // The principal of each signer of signing, in the same order.
    signers@8: []ControlPrincipal
}
"####,
        holds: &["RootSigning", "ControlPrincipal"],
    },
    Type {
        name: "AgentAccessIntent",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AgentAccessIntent {
    invite@1: u64
    // The agent generates and retains this private key before requesting access.
    signing_key@2: [32]u8
    author_time@3: i64
    nonce@4: [8]u8
    key_id@5: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "AgentAccessRequest",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AgentAccessRequest {
    intent@1: AgentAccessIntent
    // Ed25519 over "OpenDeploy/agent-request/v1", cluster ID and canonical intent.
    signature@2: [64]u8
}
"####,
        holds: &["AgentAccessIntent"],
    },
    Type {
        name: "AgentCollection",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AgentCollection {
    pickup_secret@1: bytes
    // Omit on the first poll. After approval, propose activation of
    // the returned key. Sign with that key in either trust mode.
    activation@2: ?ProposedWrite
}
"####,
        holds: &["ProposedWrite"],
    },
    Type {
        name: "AgentPickup",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Approved with pending_key asks the agent to propose activation.
// Active confirms that the credential returned at request time is usable.
type AgentPickup {
    status@1: AgentSession.AgentSessionStatus
    pending_key@3: ?AgentSigningKey
    issued_at@4: i64
    cluster@7: [32]u8
}
"####,
        holds: &["AgentSession.AgentSessionStatus", "AgentSigningKey"],
    },
    Type {
        name: "AgentRequest",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AgentRequest {
    pickup_secret@1: bytes
    approval_code@2: string
    status@3: AgentSession.AgentSessionStatus
    expires_at@4: i64
    // Store privately on receipt. Invalid until collection succeeds.
    credential@5: Credential
}
"####,
        holds: &["AgentSession.AgentSessionStatus", "Credential"],
    },
    Type {
        name: "AgentSession",
        entity: Some(17),
        linked: true,
        split: true,
        text: r####"// A session of an agent that acts for a user.
//
// - An agent requests a session with an agent session invite of the user:
// the request is the create of a session in the status pending, authored
// by the invite, and invite names it. Only historical sessions can
// start active without an invite.
// - A request can be approved for ten minutes, and an approved session can
// be collected for fifteen. No write closes one that has expired: the
// time of its write says so, and its status stays as it was written.
// - The create of a request is taken while every other pending request of
// its user has expired. This is a rule of the operation, since it
// reads the time of the block.
type AgentSession {
    id@1: u64
    session_id@2: string
    user_id@3: u64
    status@4: AgentSession.AgentSessionStatus
    requesting_address@6: string  [redacted partition]
    approval_code@7: ?string  [redacted partition]
    // Prepared at request time, usable only while Active. Older uncollected
    // sessions can lack a token and must be requested again.
    token@8: ?AgentSession.AgentToken
    // the invite the request followed
    invite@9: ?u64
    // Required on new requests. Older sessions can lack this field.
    requested_signing_key@10: ?[32]u8
    // Set on approval. A read-side association for collection and display only.
    signing_key_id@11: ?u64
    law token_lifetime (Value)
    law active_has_token (Value)
    law token_minted_once (Instance)
    law never_deleted (Instance)
    law fixed_after_creation (Instance)
    law agent_session_id (Entity)
    law owner (Access): An AgentSession is owned by its user. That user in
        person may view, approve, reject or revoke it. An agent may also view
        and revoke its own session.
}
"####,
        holds: &["AgentSession.AgentSessionStatus", "AgentSession.AgentToken"],
    },
    Type {
        name: "AgentSession.AgentSessionStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AgentSession.AgentSessionStatus { Pending=1, Approved=2, Rejected=3, Revoked=4, Active=5 }
"####,
        holds: &[],
    },
    Type {
        name: "AgentSession.AgentToken",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AgentSession.AgentToken {
    hash@1: ?bytes  [redacted partition]
    prefix@2: string
    // Milliseconds from acceptance of the transition to Active.
    lifetime@3: i64
}
"####,
        holds: &[],
    },
    Type {
        name: "AgentSessionInvite",
        entity: Some(35),
        linked: true,
        split: true,
        text: r####"// A link of a user that an agent which holds it follows to request an agent
// session of that user. See
// docs/engineering/auth.md, Agent sessions.
//
// - A user creates an invite for itself, as an ordinary write, outside an
// agent session. Each copy registers
// an AgentSessionInviteKey. All copies share the invitation's limits.
// The holder signs a request for a separate agent key. Approval is required.
// - A request for a session is the create of an agent session in the status
// pending, authored by the invite. The primary counts the use in its own
// event of the same block.
// - An invite gives no session. The session it creates waits for the user
// to approve it.
// - max_uses is the budget of the invite: it bounds the requests a holder
// of the link can open. A request that is rejected stays counted. A
// create states 1 to 1000, as a rule of the create.
// - max_uses, expires_at and status are checked by the rule that accepts
// the create of an agent session, so every holder of core enforces them.
// - The create of an invite states an expiry at most 366 days after the
// time of its block. This is a rule of the create, since it reads that
// time.
// - On recovery the leader revokes every open invite of the user through
// System.EndSessions immediately after the credential replacement.
// - An invite is never deleted. A user that can be deleted, one that awaits
// its first approval, creates no invite.
type AgentSessionInvite {
    id@1: u64
    label@2: ?string  [redacted partition]
    // absent on an invite of a release up to v0.0.644
    max_uses@3: ?u32
    // the requests made with the invite
    uses@4: u32
    expires_at@5: i64
    status@6: AgentSessionInvite.AgentSessionInviteStatus
    // the user whose sessions the invite is for
    user_id@7: u64
    law uses_within_limit (Value)
    law states_its_expiry (Value)
    law uses_only_grow (Instance)
    law revoked_once (Instance)
    law fixed_after_creation (Instance)
    law never_deleted (Instance)
    law owner (Access): An AgentSessionInvite is owned by the user who creates
        it. Only that user (themselves and not their agent) views, creates or
        revokes it.
}
"####,
        holds: &["AgentSessionInvite.AgentSessionInviteStatus"],
    },
    Type {
        name: "AgentSessionInvite.AgentSessionInviteStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AgentSessionInvite.AgentSessionInviteStatus { Active=1, Revoked=2 }
"####,
        holds: &[],
    },
    Type {
        name: "AgentSessionInviteKey",
        entity: Some(50),
        linked: true,
        split: false,
        text: r####"// One copy of an AgentSessionInvite link. The issuer registers the public key before sharing the URL.
// Expiry or revocation of the temporary signing key leaves copies valid.
// Each use requires the active permanent credential, active user and open parent.
type AgentSessionInviteKey {
    id@1: u64
    invite_id@2: u64
    issuer_signing_key_id@3: u64
    public_key@4: [32]u8
    law issuer (Access): Only the owner's live UserSigningKey can sign this
        create. Each use rechecks the user’s current authority and the parent
        policy.
    law unique_copy (Global): The public key must be unique across
        UserInviteKey, UserRecoveryKey, NodeInviteKey and
        AgentSessionInviteKey records, including spent and expired copies.
    law immutable_key (Instance)
    law permanent (Instance)
}
"####,
        holds: &[],
    },
    Type {
        name: "AgentSessionInviteWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AgentSessionInviteWrapper {
    metadata@1: WriteMetadata
    value@2: AgentSessionInvite
}
"####,
        holds: &["WriteMetadata", "AgentSessionInvite"],
    },
    Type {
        name: "AgentSessionWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AgentSessionWrapper {
    metadata@1: WriteMetadata
    value@2: AgentSession
}
"####,
        holds: &["WriteMetadata", "AgentSession"],
    },
    Type {
        name: "AgentSigningKey",
        entity: Some(46),
        linked: true,
        split: false,
        text: r####"// The owner approves the exact agent key. The agent proves possession
// at activation in both modes. Both events are independent of read access.
type AgentSigningKey {
    id@1: u64
    // Permanent parent of the approving signing key. Older trusted records may omit it.
    user_key_id@3: ?u64
    public_key@4: [32]u8
    // Milliseconds from acceptance of activation.
    lifetime@5: i64
    user_id@6: u64
    status@7: AgentSigningKey.AgentSigningKeyStatus
    law lifetime_bound (Value)
    law binding (Instance)
    law permanent (Instance)
    law pending (Instance)
    law transition (Instance): Activate once within fifteen minutes of
        approval, or revoke. Revocation is final.
    law one_key (Entity): Each agent public key can be approved only once.
}
"####,
        holds: &["AgentSigningKey.AgentSigningKeyStatus"],
    },
    Type {
        name: "AgentSigningKey.AgentSigningKeyStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AgentSigningKey.AgentSigningKeyStatus { AwaitingCollection=1, Active=2, Revoked=3 }
"####,
        holds: &[],
    },
    Type {
        name: "AllocationCounters",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AllocationCounters {
    principal@1: u32
    wrapping_recipient@2: u32
    grant@3: u32
    standby_assignment@4: u32
    distributor_assignment@5: u32
    custody_entitlement@6: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "ArchiveCounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ArchiveCounts {
    chunks@1: u32
    size_bytes@2: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "ArchiveKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ArchiveKind {
    local@1: ArchiveCounts
    archived@2: ArchiveCounts
    pending@3: ArchiveCounts
    last_archived_at@4: ?i64
}
"####,
        holds: &["ArchiveCounts"],
    },
    Type {
        name: "ArchiveSummary",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ArchiveSummary {
    enabled@1: bool
    nodes@2: []ArchiveSummary.NodeArchive
}
"####,
        holds: &["ArchiveSummary.NodeArchive"],
    },
    Type {
        name: "ArchiveSummary.NodeArchive",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ArchiveSummary.NodeArchive {
    node_id@1: u64
    logs@2: ArchiveKind
    deployment_metrics@3: ArchiveKind
    node_metrics@4: ArchiveKind
}
"####,
        holds: &["ArchiveKind"],
    },
    Type {
        name: "Asset",
        entity: Some(6),
        linked: true,
        split: false,
        text: r####"type Asset {
    id@1: u64
    space_id@3: u64
    // A new or changed reference claims one fresh upload. An authorised
    // move preserves the existing content.
    content_id@4: u64
    law fixed_after_creation (Instance)
    law delete_needs_unused (Global): An Asset cannot be deleted while a
        Deployment version in use pins it.
    law permissions (Access): Viewing an Asset requires asset.view. Creating
        one requires asset.write. Updating one requires asset.view and
        asset.write. Deleting one requires asset.view and asset.delete.
    law content_claim (Access): Content is attached to an Asset only by the
        session that uploaded it, before the upload expires and while no asset
        has claimed it.
}
"####,
        holds: &[],
    },
    Type {
        name: "AssetContent",
        entity: Some(36),
        linked: true,
        split: true,
        text: r####"// One completed upload, registered by the primary after durable storage.
// The storage key is fresh within the tenant even for identical bytes.
// Only the primary changes these records. Local file presence is per machine.
type AssetContent {
    id@1: u64
    storage_key@2: string  [redacted partition]
    sha256@3: [32]u8
    size_bytes@4: u64
    // A confirmed bucket copy. The pinned settings locate the copy and
    // give the local retention policy. Local presence is a machine fact.
    archive@5: ?AssetContent.AssetArchive  [redacted partition]
    // Only Unclaimed -> Attached is implemented. Deleting is reserved.
    state@6: oneof { Unclaimed@1: AssetContent.Unclaimed | Attached@2: AssetContent.Attached | Deleting@3: AssetContent.Deleting }
    law fixed_content (Instance)
    law lifecycle (Instance): Only the uploading session can claim content
        before expiry, once, with permission to write the destination asset.
        Its first attachment and the asset write commit in one block. Deletion
        requires expiry of an unclaimed upload or pruning of the last
        referring asset version. A deleting key cannot be reused.
    law distinct_objects (Entity)
}
"####,
        holds: &[
            "AssetContent.AssetArchive",
            "AssetContent.Unclaimed",
            "AssetContent.Attached",
            "AssetContent.Deleting",
        ],
    },
    Type {
        name: "AssetContent.AssetArchive",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AssetContent.AssetArchive {
    settings_version@1: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "AssetContent.Attached",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AssetContent.Attached {
}
"####,
        holds: &[],
    },
    Type {
        name: "AssetContent.Deleting",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AssetContent.Deleting {
}
"####,
        holds: &[],
    },
    Type {
        name: "AssetContent.Unclaimed",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AssetContent.Unclaimed {
    // A binding, not a live reference. Session expiry or removal can
    // leave an unclaimed upload behind.
    session_kind@1: AssetContent.Unclaimed.UploadSessionKind
    session_id@2: u64
    // Unix milliseconds, the earlier of session expiry and 24 hours
    // after registration. Expiry prevents attachment and retains bytes.
    expires_at@3: i64
}
"####,
        holds: &["AssetContent.Unclaimed.UploadSessionKind"],
    },
    Type {
        name: "AssetContent.Unclaimed.UploadSessionKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AssetContent.Unclaimed.UploadSessionKind { User=1, Agent=2, Instance=3 }
"####,
        holds: &[],
    },
    Type {
        name: "AssetDirectory",
        entity: Some(11),
        linked: true,
        split: true,
        text: r####"type AssetDirectory {
    id@1: u64
    space_id@2: u64
    key@3: string  [redacted partition]
    parent_id@4: ?u64
    law not_own_parent (Value)
    law fixed_after_creation (Instance)
    law parent_in_space (Entity)
    law asset_directory_sibling_key (Entity)
    law no_parent_cycle (Entity): Following parent_id from a directory never
        reaches the directory again.
    law delete_needs_empty (Global): Deleting an AssetDirectory requires it to
        be empty: no Asset and no AssetDirectory is in it.
    law permissions (Access): An AssetDirectory takes the asset permissions of
        its space. Viewing one requires asset.view. Creating one requires
        asset.write. Updating one requires asset.view and asset.write.
        Deleting one requires asset.view and asset.delete.
}
"####,
        holds: &[],
    },
    Type {
        name: "AssetDirectoryWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AssetDirectoryWrapper {
    metadata@1: WriteMetadata
    value@2: AssetDirectory
}
"####,
        holds: &["WriteMetadata", "AssetDirectory"],
    },
    Type {
        name: "AssetPlacement",
        entity: Some(65),
        linked: true,
        split: true,
        text: r####"type AssetPlacement {
    asset_id@1: u64
    space_id@2: u64
    key@3: string  [redacted partition]
    directory_id@4: ?u64
    law fixed_after_creation (Instance)
    law asset_sibling_key (Entity)
    law directory_in_space (Global)
    law paired (Global): Each Asset has exactly one placement in its own
        scope. Create the placement immediately after creating or cloning the
        resource, using its assigned ID. Delete it immediately before deleting
        the resource. Placement changes leave content versions unchanged.
    law permissions (Access): The placement uses the access rules of its Asset
        for each action.
}
"####,
        holds: &[],
    },
    Type {
        name: "AssetPlacementWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AssetPlacementWrapper {
    metadata@1: WriteMetadata
    value@2: AssetPlacement
}
"####,
        holds: &["WriteMetadata", "AssetPlacement"],
    },
    Type {
        name: "AssetRef",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AssetRef {
    asset_id@1: u64
    version@2: u32
    law version_exists (Global): version is a version the asset holds.
}
"####,
        holds: &[],
    },
    Type {
        name: "AssetView",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The viewer can compare bytes without learning storage keys or upload sessions.
type AssetView {
    asset@1: Asset
    sha256@2: [32]u8
    size_bytes@3: u64
}
"####,
        holds: &["Asset"],
    },
    Type {
        name: "AssetViewWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AssetViewWrapper {
    metadata@1: WriteMetadata
    value@2: AssetView
}
"####,
        holds: &["WriteMetadata", "AssetView"],
    },
    Type {
        name: "AuthorKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The author of the write. The proof identifies its signing key.
enum AuthorKind { User=1, Node=2, Root=3, UserInvite=4, UserRecovery=5, NodeInvite=6, SpaceServiceAccount=7, AgentSessionInvite=8, Agent=9, ControlPrincipal=10, ClusterServiceAccount=11 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthorisationAnchor",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Commitments are ordered by scope. No other scope's grants are included.
type AuthorisationAnchor {
    core_history@1: [32]u8
    retained@2: [32]u8
    directory@3: [][32]u8
    block_seq@4: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzAllSpaces",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Only infrastructure policy can select several spaces, including
// future spaces. Space grants take their scope from SpaceGrant.space_id.
type AuthzAllSpaces {
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzAllUsers",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzAllUsers {
    excluding@1: []u64
    law distinct (Value): No user is excluded twice. Exclusions may name users
        of any status.
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzAllow",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Permission families belong to exactly one kind of grant. Each rule
// matches only targets in the grant's scope. Delegation here refers to
// an agent acting for its user.
type AuthzAllow {
    delegation_allowed@1: bool
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzAssetPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzAssetPermission { View=1, Write=2, Delete=3 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzAssetRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzAssetRule {
    permissions@1: []AuthzAssetPermission
}
"####,
        holds: &["AuthzAssetPermission"],
    },
    Type {
        name: "AuthzClusterAccessPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A cluster admin is an approved user with cluster_access.manage.
// An agent also needs delegated authority. Manage governs cluster
// grants, invitations, approval, rejection and user recovery.
enum AuthzClusterAccessPermission { View=1, Manage=2 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzClusterAccessRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzClusterAccessRule {
    permissions@1: []AuthzClusterAccessPermission
}
"####,
        holds: &["AuthzClusterAccessPermission"],
    },
    Type {
        name: "AuthzClusterCustodyPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Rotate the ingress and leader custodial keys and the guard key.
enum AuthzClusterCustodyPermission { Rotate=1 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzClusterCustodyRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzClusterCustodyRule {
    permissions@1: []AuthzClusterCustodyPermission
}
"####,
        holds: &["AuthzClusterCustodyPermission"],
    },
    Type {
        name: "AuthzClusterPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzClusterPermission { View=1, Configure=2 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzClusterRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzClusterRule {
    permissions@1: []AuthzClusterPermission
}
"####,
        holds: &["AuthzClusterPermission"],
    },
    Type {
        name: "AuthzClusterServiceAccountPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzClusterServiceAccountPermission { View=1, Manage=2, RunAs=3 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzClusterServiceAccountRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzClusterServiceAccountRule {
    permissions@1: []AuthzClusterServiceAccountPermission
    targets@2: ?AuthzClusterServiceAccountValues
}
"####,
        holds: &[
            "AuthzClusterServiceAccountPermission",
            "AuthzClusterServiceAccountValues",
        ],
    },
    Type {
        name: "AuthzClusterServiceAccountValues",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzClusterServiceAccountValues {
    values@1: []u64
    law values_not_empty (Value)
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzClusterSourcePermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzClusterSourcePermission { View=1, Manage=2 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzClusterSourceRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzClusterSourceRule {
    permissions@1: []AuthzClusterSourcePermission
}
"####,
        holds: &["AuthzClusterSourcePermission"],
    },
    Type {
        name: "AuthzCustodyPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzCustodyPermission { Rotate=1 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzCustodyRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzCustodyRule {
    permissions@1: []AuthzCustodyPermission
}
"####,
        holds: &["AuthzCustodyPermission"],
    },
    Type {
        name: "AuthzDeny",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzDeny {
    delegated_only@1: bool
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzDeploymentPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzDeploymentPermission { View=1, ViewLogs=2, Write=3, Delete=4, UseHostMounts=5, UseHostNetwork=6, UsePrivilegedPorts=7, ManageIngress=8 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzDeploymentRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzDeploymentRule {
    permissions@1: []AuthzDeploymentPermission
    // Absent covers all applicable targets, including future ones.
    targets@2: ?AuthzDeploymentValues
}
"####,
        holds: &["AuthzDeploymentPermission", "AuthzDeploymentValues"],
    },
    Type {
        name: "AuthzDeploymentValues",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzDeploymentValues {
    values@1: []u64
    law values_not_empty (Value)
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzDomainAllocationPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzDomainAllocationPermission { View=1, Manage=2 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzDomainAllocationRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzDomainAllocationRule {
    permissions@1: []AuthzDomainAllocationPermission
}
"####,
        holds: &["AuthzDomainAllocationPermission"],
    },
    Type {
        name: "AuthzExactClusterServiceAccounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzExactClusterServiceAccounts {
    service_accounts@1: []u64
    law not_empty (Value)
    law distinct (Value): No cluster service account is listed twice.
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzExactServiceAccounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzExactServiceAccounts {
    service_accounts@1: []u64
    law not_empty (Value)
    law distinct (Value): No service account is listed twice.
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzExactUsers",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzExactUsers {
    users@1: []u64
    law not_empty (Value)
    law distinct (Value): No user is listed twice.
    law approved (Global)
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzNetworkPolicyPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzNetworkPolicyPermission { View=1, Manage=2 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzNetworkPolicyRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzNetworkPolicyRule {
    permissions@1: []AuthzNetworkPolicyPermission
}
"####,
        holds: &["AuthzNetworkPolicyPermission"],
    },
    Type {
        name: "AuthzNodeAccessPolicyPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzNodeAccessPolicyPermission { View=1, Manage=2 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzNodeAccessPolicyRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzNodeAccessPolicyRule {
    permissions@1: []AuthzNodeAccessPolicyPermission
}
"####,
        holds: &["AuthzNodeAccessPolicyPermission"],
    },
    Type {
        name: "AuthzNodePermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzNodePermission { View=1, ViewLogs=2, Enrol=3, Update=4, Evict=5, Upgrade=6 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzNodeRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzNodeRule {
    permissions@1: []AuthzNodePermission
}
"####,
        holds: &["AuthzNodePermission"],
    },
    Type {
        name: "AuthzPlainValuePermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzPlainValuePermission { View=1, Write=2, Delete=3 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzPlainValueRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzPlainValueRule {
    permissions@1: []AuthzPlainValuePermission
}
"####,
        holds: &["AuthzPlainValuePermission"],
    },
    Type {
        name: "AuthzSecretPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzSecretPermission { View=1, Reveal=2, Write=3, Delete=4 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzSecretRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzSecretRule {
    permissions@1: []AuthzSecretPermission
}
"####,
        holds: &["AuthzSecretPermission"],
    },
    Type {
        name: "AuthzServiceAccountPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzServiceAccountPermission { View=1, Manage=2, RunAs=3 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzServiceAccountRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzServiceAccountRule {
    permissions@1: []AuthzServiceAccountPermission
    // Absent covers all applicable targets, including future ones.
    targets@2: ?AuthzServiceAccountValues
}
"####,
        holds: &["AuthzServiceAccountPermission", "AuthzServiceAccountValues"],
    },
    Type {
        name: "AuthzServiceAccountValues",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzServiceAccountValues {
    values@1: []u64
    law values_not_empty (Value)
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzSourcePermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Use a local source or one made available by its cluster owner.
enum AuthzSourcePermission { Use=1 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzSourceRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzSourceRule {
    permissions@1: []AuthzSourcePermission
    // Absent covers all applicable targets, including future ones.
    targets@2: ?AuthzSourceValues
}
"####,
        holds: &["AuthzSourcePermission", "AuthzSourceValues"],
    },
    Type {
        name: "AuthzSourceValues",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzSourceValues {
    values@1: []u64
    law values_not_empty (Value)
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzSpaceAccessPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzSpaceAccessPermission { View=1, Manage=2 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzSpaceAccessRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzSpaceAccessRule {
    permissions@1: []AuthzSpaceAccessPermission
}
"####,
        holds: &["AuthzSpaceAccessPermission"],
    },
    Type {
        name: "AuthzSpaceAdministrationPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Appoint a space administrator through an explicit SpaceGrant.
enum AuthzSpaceAdministrationPermission { Recover=1 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzSpaceAdministrationRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzSpaceAdministrationRule {
    permissions@1: []AuthzSpaceAdministrationPermission
}
"####,
        holds: &["AuthzSpaceAdministrationPermission"],
    },
    Type {
        name: "AuthzSpacePermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzSpacePermission { Manage=1 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzSpaceRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzSpaceRule {
    permissions@1: []AuthzSpacePermission
}
"####,
        holds: &["AuthzSpacePermission"],
    },
    Type {
        name: "AuthzSpaceSourcePermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzSpaceSourcePermission { View=1, Manage=2 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzSpaceSourceRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzSpaceSourceRule {
    permissions@1: []AuthzSpaceSourcePermission
}
"####,
        holds: &["AuthzSpaceSourcePermission"],
    },
    Type {
        name: "AuthzSpaceValues",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzSpaceValues {
    values@1: []u64
    law values_not_empty (Value)
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzUserPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzUserPermission { View=1 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzUserRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzUserRule {
    permissions@1: []AuthzUserPermission
}
"####,
        holds: &["AuthzUserPermission"],
    },
    Type {
        name: "Block.BlockSeal",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Block.BlockSeal {
    core@1: StreamHead
    reported@2: StreamHead
    // Leader Ed25519 signature over
    // H(tenant ID, epoch, block_seq, write_seq, H(core head), H(reported head)).
    // The cluster ID identifies the tenant. VerifiedWrites requires the
    // signature, and so does the block of a decision that replaces the
    // signing key of the leader. TrustedLeader otherwise permits empty
    // bytes.
    signature@3: bytes
    // Last accepted write. Advance once per write, including a mixed write.
    write_seq@4: u64
}
"####,
        holds: &["StreamHead"],
    },
    Type {
        name: "BlockFrame",
        entity: None,
        linked: true,
        split: false,
        text: r####"// The part of a viewer at a block, or the changes of one block to it: a
// frame for each tree.
//
// - The first block frame of a connection holds both frames, each with
// every leaf of the part in its tree. The viewer drops what it held. No
// field says that a block frame is the first: its place in the connection
// does.
// - Every later block frame holds the changes of one block within the
// scope, with a frame for each tree the block changed for the viewer. A
// block that changes nothing the viewer takes sends no block frame.
// - A block that changes the scope is sent as what it does to the part: a
// removal for each path the viewer no longer takes, and the leaves under
// each path it gained. The whole part is not sent again.
// - No change of one tree depends on a change of the other.
type BlockFrame {
    // the block the frame is at: its number, its epoch, its time and its
    // seal, which states the global position of its last write
    block@1: BlockMeta
    core@2: ?CoreFrame
    reported@3: ?ReportedFrame
    // The size of the write log at the block: the bytes of every block up
    // to it, each as a record of a file of blocks, uncompressed. Stated
    // for a cluster admin, and 0 for any other viewer and in the receipt
    // of a write.
    log_size_bytes@4: u64
}
"####,
        holds: &["BlockMeta", "CoreFrame", "ReportedFrame"],
    },
    Type {
        name: "BlockMeta",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Minimum materialised state is the information a replica needs at a
// block to reproduce retained state and continue applying the protocol
// with the same results as replay from genesis. The replica can rebuild
// each commitment from this information. Storage layout is independent
// of the commitment scheme.
//
// The inputs include each retained entity version, its identity, write
// metadata and value (absent for a retained deletion). Include eligible
// versions until System.Prune removes them under retention.dm. If a
// version survives its immediate successor, preserve the successor's
// acceptance time with the surviving version for the next age test.
// The next entity ID and counts of pruned entities and
// versions must survive even when the last record of a type disappears.
//
// Recovery also requires the unexpired request identities for replay
// protection. WriteMetadata omits the nonce. A replica can reconstruct
// these identities from the corresponding verified event headers.
//
// A snapshot reflects the retained set at its own block. Pruning neither
// forces a snapshot nor truncates the log. Log compaction and deletion
// of worker files, bucket objects and backups have separate lifecycles.
//
// A type with only counters still contributes. Derived viewer counts
// are excluded. Viewer and node paths, indexes and cached sums are
// disposable derivatives. See docs/ubiquitous-language.md, Minimum
// materialised state, for the distinction between retained and derived
// information. Section 8.4 and Appendix F.9 of the state protocol
// specification define how retained records and the ordered changes
// to authorisation.dm contribute to the format 5 roots.
// storage/state_content.dm gives one encoding of retained versions.
//
// BlockMeta identifies the checkpoint. Its seal carries the two roots.
// The checkpoint envelope is separate from the inputs to those roots.
type BlockMeta {
    block_seq@1: u64
    epoch@2: u64
    time@3: i64
    seal@4: Block.BlockSeal
}
"####,
        holds: &["Block.BlockSeal"],
    },
    Type {
        name: "BlockReference",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A block boundary of the operational history: the block, the last
// global write it holds and the hashes of both branch heads.
type BlockReference {
    block_seq@1: u64
    core_head_hash@2: [32]u8
    reported_head_hash@3: [32]u8
    write_seq@4: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "BoolSetting",
        entity: None,
        linked: false,
        split: false,
        text: r####"type BoolSetting {
    value@1: oneof { bool@1: bool | PlainValueRef@2: PlainValueRef }
    law referenced_value_is_bool (Global): A plain value that the setting
        names holds true or false.
}
"####,
        holds: &["PlainValueRef"],
    },
    Type {
        name: "Busy",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The primary has no room for the write, or its author is over a limit.
// The refusal judges nothing of the write and none of it was applied. The
// same write can be sent again later. The limits are those of the running
// primary. They are no law of the state, and a replay never applies them.
type Busy {
}
"####,
        holds: &[],
    },
    Type {
        name: "CertificateCheck",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CertificateCheck {
    result@1: CertificateCheck.Result
    not_after@2: ?i64
}
"####,
        holds: &["CertificateCheck.Result"],
    },
    Type {
        name: "CertificateCheck.Result",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum CertificateCheck.Result { Ok=1, InvalidCertificateOrKey=2, HostnameNotCovered=3, Expired=4 }
"####,
        holds: &[],
    },
    Type {
        name: "CertificateQuery",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CertificateQuery {
    secret@1: SecretRef
    hostname@2: string
}
"####,
        holds: &["SecretRef"],
    },
    Type {
        name: "CertificateRequest",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CertificateRequest {
    certificate_request@1: bytes
    cluster_protocol_version@2: u32
    software_version@3: string
    // The control checkpoint the node starts from in place of genesis.
    checkpoint@4: ?CheckpointPin
}
"####,
        holds: &["CheckpointPin"],
    },
    Type {
        name: "CheckpointPin",
        entity: None,
        linked: false,
        split: false,
        text: r####"// What a participant that starts from a control checkpoint pinned.
type CheckpointPin {
    // control_seq of the checkpoint.
    control_seq@1: u32
    // SHA-256 of OpenDeploy/control-checkpoint/v1 and the canonical
    // control.ControlCheckpoint.
    digest@2: [32]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "ChunkLocation",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ChunkLocation {
    local@1: bool
    // A confirmed copy in the store of the archive and the settings that
    // locate it.
    archive@2: ?ChunkLocation.ChunkArchive
    law held_somewhere (Value)
}
"####,
        holds: &["ChunkLocation.ChunkArchive"],
    },
    Type {
        name: "ChunkLocation.ChunkArchive",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ChunkLocation.ChunkArchive {
    settings_version@1: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "ClusterBootstrap",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ClusterBootstrap {
    control@1: ControlSequence
    connectivity@2: ClusterConnectivity
    more@3: bool
    // Member greeting only. Last accepted route publication by this principal.
    publication@4: ?ClusterBootstrap.PublicationPosition
}
"####,
        holds: &[
            "ControlSequence",
            "ClusterConnectivity",
            "ClusterBootstrap.PublicationPosition",
        ],
    },
    Type {
        name: "ClusterBootstrap.PublicationPosition",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ClusterBootstrap.PublicationPosition {
    id@1: u64
    version@2: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "ClusterConnectivity",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Routes are discovery hints. Authenticating a role always requires control.
type ClusterConnectivity {
    public@1: []PublicEndpoint
    member@2: []MemberEndpoint
}
"####,
        holds: &["PublicEndpoint", "MemberEndpoint"],
    },
    Type {
        name: "ClusterGrant",
        entity: Some(56),
        linked: true,
        split: false,
        text: r####"type ClusterGrant {
    id@1: u64
    name@2: ?string
    disabled@3: bool
    builtin@4: ClusterGrant.ClusterGrantBuiltin
    subjects@5: oneof { AuthzExactUsers@1: AuthzExactUsers | AuthzAllUsers@2: AuthzAllUsers | AuthzExactClusterServiceAccounts@4: AuthzExactClusterServiceAccounts }
    terms@6: ClusterGrantTerms
    law builtin_reserved (Instance): Only bootstrap creates UserVisibility,
        enabled at ID 1. It grants user.view with delegation to all approved
        users.
    law builtin_fixed (Instance)
    law builtin_read_only (Instance)
    law builtin_undeletable (Instance)
    law grant_name (Entity)
    law scope (Global): Only users may hold cluster_access.manage or
        space_administration.recover, including through a template. Cluster
        account subjects and targets name live cluster accounts.
    law write (Access): A user requires cluster_access.manage to create a
        ClusterGrant and also cluster_access.view to update or delete one.
        AdmitAdmin creates the initial grant for its new administrator under
        root authority.
    law view (Access): A subject views each grant selecting it. Other reads
        require cluster_access.view.
}
"####,
        holds: &[
            "ClusterGrant.ClusterGrantBuiltin",
            "AuthzExactUsers",
            "AuthzAllUsers",
            "AuthzExactClusterServiceAccounts",
            "ClusterGrantTerms",
        ],
    },
    Type {
        name: "ClusterGrant.ClusterGrantBuiltin",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum ClusterGrant.ClusterGrantBuiltin { None=1, UserVisibility=2 }
"####,
        holds: &[],
    },
    Type {
        name: "ClusterGrantTemplate",
        entity: Some(58),
        linked: true,
        split: false,
        text: r####"// The built-in cluster_admin grants all cluster permissions to a
// person, including space_administration.recover. It grants no
// permissions directly over a space's contents.
type ClusterGrantTemplate {
    id@1: u64
    name@2: string
    builtin@3: ClusterGrantTemplate.ClusterTemplateBuiltin
    spec@4: ClusterRules
    law builtin_reserved (Instance): Only bootstrap creates ClusterAdmin at ID
        1. It allows all cluster permissions without delegation.
    law builtin_fixed (Instance)
    law builtin_read_only (Instance)
    law builtin_undeletable (Instance)
    law template_name (Entity)
    law retained (Global): No ClusterGrant binds this template.
    law permissions (Access): Viewing requires cluster_access.view or a
        visible binding. Creation requires cluster_access.manage. Changes to
        an existing template require both permissions.
}
"####,
        holds: &[
            "ClusterGrantTemplate.ClusterTemplateBuiltin",
            "ClusterRules",
        ],
    },
    Type {
        name: "ClusterGrantTemplate.ClusterTemplateBuiltin",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum ClusterGrantTemplate.ClusterTemplateBuiltin { None=1, ClusterAdmin=2 }
"####,
        holds: &[],
    },
    Type {
        name: "ClusterGrantTemplateWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ClusterGrantTemplateWrapper {
    metadata@1: WriteMetadata
    value@2: ClusterGrantTemplate
}
"####,
        holds: &["WriteMetadata", "ClusterGrantTemplate"],
    },
    Type {
        name: "ClusterGrantTerms",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ClusterGrantTerms {
    grant@1: oneof { ClusterRules@1: ClusterRules | ClusterGrantTemplateId@2: u64 }
}
"####,
        holds: &["ClusterRules"],
    },
    Type {
        name: "ClusterGrantWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ClusterGrantWrapper {
    metadata@1: WriteMetadata
    value@2: ClusterGrant
}
"####,
        holds: &["WriteMetadata", "ClusterGrant"],
    },
    Type {
        name: "ClusterIdentity",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The founding nonce of the cluster.
type ClusterIdentity {
    // Random bytes that make the cluster ID unique.
    nonce@2: [32]u8
    law fixed_nonce (Instance)
}
"####,
        holds: &[],
    },
    Type {
        name: "ClusterRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ClusterRule {
    effect@1: oneof { AuthzAllow@1: AuthzAllow | AuthzDeny@2: AuthzDeny }
    kind@2: oneof { AuthzNodeRule@7: AuthzNodeRule | AuthzSpaceRule@8: AuthzSpaceRule | AuthzNodeAccessPolicyRule@9: AuthzNodeAccessPolicyRule | AuthzDomainAllocationRule@10: AuthzDomainAllocationRule | AuthzClusterRule@11: AuthzClusterRule | AuthzUserRule@12: AuthzUserRule | AuthzClusterAccessRule@13: AuthzClusterAccessRule | AuthzClusterCustodyRule@16: AuthzClusterCustodyRule | AuthzClusterSourceRule@17: AuthzClusterSourceRule | AuthzSpaceAdministrationRule@20: AuthzSpaceAdministrationRule | AuthzClusterServiceAccountRule@21: AuthzClusterServiceAccountRule }
    law permissions_stated_once (Value): Each rule lists one or more distinct
        permissions.
    law administration (Value)
}
"####,
        holds: &[
            "AuthzAllow",
            "AuthzDeny",
            "AuthzNodeRule",
            "AuthzSpaceRule",
            "AuthzNodeAccessPolicyRule",
            "AuthzDomainAllocationRule",
            "AuthzClusterRule",
            "AuthzUserRule",
            "AuthzClusterAccessRule",
            "AuthzClusterCustodyRule",
            "AuthzClusterSourceRule",
            "AuthzSpaceAdministrationRule",
            "AuthzClusterServiceAccountRule",
        ],
    },
    Type {
        name: "ClusterRules",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ClusterRules {
    rules@1: []ClusterRule
    law rules_not_empty (Value)
}
"####,
        holds: &["ClusterRule"],
    },
    Type {
        name: "ClusterServiceAccount",
        entity: Some(62),
        linked: true,
        split: false,
        text: r####"type ClusterServiceAccount {
    id@1: u64
    name@2: string
    law service_account_name (Entity)
    law delete_needs_unused (Global): No Deployment in use, ClusterGrant,
        ClusterGrantTemplate or SpaceGrant names the account. Historical
        sessions do not prevent deletion.
    law permissions (Access): Viewing requires cluster_service_account.view.
        Creating requires cluster_service_account.manage. Updating or deleting
        requires both. An account can view itself. Running as the account
        always requires an explicit grant.
}
"####,
        holds: &[],
    },
    Type {
        name: "ClusterServiceAccountWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ClusterServiceAccountWrapper {
    metadata@1: WriteMetadata
    value@2: ClusterServiceAccount
}
"####,
        holds: &["WriteMetadata", "ClusterServiceAccount"],
    },
    Type {
        name: "CommittedHead",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Absent before the first commit.
type CommittedHead {
    seq@1: ?u64
}
"####,
        holds: &[],
    },
    Type {
        name: "CompressedPayload",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The encoded Result of this operation, compressed as a single stream.
type CompressedPayload {
    algorithm@1: Compression
    uncompressed_size@2: u32
    data@3: bytes
}
"####,
        holds: &["Compression"],
    },
    Type {
        name: "Compression",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Compression { Gzip=1 }
"####,
        holds: &[],
    },
    Type {
        name: "ControlChanges",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The ordered changes of one decision. The proposer, each signer and
// ControlWrite hold the same value, and its canonical encoding enters
// the control head.
type ControlChanges {
    mutations@1: []ControlMutation
    // The commitment to the operational mutations that follow the
    // ControlWrite mutation in the outer write: SHA-256 of
    // OpenDeploy/control-effects/v1, the big-endian u64 count of those
    // mutations and the accepted hash of each in order.
    effects@2: ?[32]u8
    // The operation of the decision, as a full operation ID.
    operation_id@3: u32
    law operation (Value)
    law changes (Value)
    law once (Value)
    law leader_replacement (Value): effects is present exactly in a leader
        replacement: a decision that updates LeaderAssignment and the
        principal that the update names.
}
"####,
        holds: &["ControlMutation"],
    },
    Type {
        name: "ControlCheckpoint",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A later starting point of replay. A participant trusts it by its
// digest, which it obtains independently of the history it checks. The
// decision that follows has control_seq + 1 and is verified against
// control_head_hash, state and history.
type ControlCheckpoint {
    // The control head at sequence 1.
    cluster_id@1: [32]u8
    control_seq@2: u32
    control_head_hash@3: [32]u8
    // The accepted block that holds the decision of control_seq.
    block@4: BlockReference
    state@5: ControlState
    history@6: ControlHistory
    law pinned (Value): The SHA-256 digest of OpenDeploy/control-checkpoint/v1
        and the canonical encoding of the checkpoint equals the digest that
        the participant pinned.
    law founding_head (Value)
}
"####,
        holds: &["BlockReference", "ControlState", "ControlHistory"],
    },
    Type {
        name: "ControlEntityType",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The number of each control entity type: the number of its root tag.
// Control numbers its types from 1001, apart from the types of
// entities/core and entities/reported.
enum ControlEntityType { Principal=1001, Recipient=1003, Grant=1004, Leader=1005, Standby=1006, Distributor=1007, Entitlement=1008, Signing=1009, Recovery=1010, Verification=1011, Identity=1012 }
"####,
        holds: &[],
    },
    Type {
        name: "ControlGrant",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The control decisions that one principal authorises alone.
type ControlGrant {
    id@1: u32
    principal_id@2: u32
    permissions@3: []ControlPermission
    law distinct_permissions (Value)
    law some_permission (Value)
    law fixed_principal (Instance)
    law one_per_principal (Entity)
}
"####,
        holds: &["ControlPermission"],
    },
    Type {
        name: "ControlHistory",
        entity: None,
        linked: false,
        split: false,
        text: r####"// What a control sequence has used up for good. Live entities cannot
// rebuild it, so a checkpoint carries it.
type ControlHistory {
    // Every signing key that a leader or standby had in the result of a
    // decision.
    seen_member_keys@1: []SigningKey
    // Every key of seen_member_keys that a later decision replaced on
    // its principal.
    retired_member_keys@2: []SigningKey
    // Every signing key of a root signer that a later decision replaced
    // or whose principal left RootSigning.
    retired_root_signers@3: []SigningKey
    // Every transport key fingerprint replaced or removed from a principal.
    retired_tls_fingerprints@4: [][32]u8
    law ordered (Value): Each list is in strictly increasing order: keys by
        scheme and then by the bytes of public_key, fingerprints by their
        bytes.
    law retired_were_seen (Value)
}
"####,
        holds: &["SigningKey"],
    },
    Type {
        name: "ControlMutation",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlMutation {
    header@1: ControlMutationHeader
    // The complete entity that results. A delete has none.
    body@2: ?oneof { ControlPrincipal@1001: ControlPrincipal | WrappingRecipient@1003: WrappingRecipient | ControlGrant@1004: ControlGrant | LeaderAssignment@1005: LeaderAssignment | StandbyAssignment@1006: StandbyAssignment | DistributorAssignment@1007: DistributorAssignment | CustodyEntitlement@1008: CustodyEntitlement | RootSigning@1009: RootSigning | RecoveryPolicy@1010: RecoveryPolicy | VerificationPolicy@1011: VerificationPolicy | ClusterIdentity@1012: ClusterIdentity }
    law payload (Value)
    law match_header (Value)
    law match_key (Value): The key of the body of an allocated entity equals
        header.entity_id.
}
"####,
        holds: &[
            "ControlMutationHeader",
            "ControlPrincipal",
            "WrappingRecipient",
            "ControlGrant",
            "LeaderAssignment",
            "StandbyAssignment",
            "DistributorAssignment",
            "CustodyEntitlement",
            "RootSigning",
            "RecoveryPolicy",
            "VerificationPolicy",
            "ClusterIdentity",
        ],
    },
    Type {
        name: "ControlMutationHeader",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlMutationHeader {
    entity_type@1: ControlEntityType
    kind@2: ControlMutationHeader.ControlMutationKind
    entity_id@3: u32
    // The version that results.
    version@4: u32
    law identity (Value)
    law initial_version (Value)
    law singleton (Value)
    law appointment (Value)
    law singleton_retained (Value)
}
"####,
        holds: &[
            "ControlEntityType",
            "ControlMutationHeader.ControlMutationKind",
        ],
    },
    Type {
        name: "ControlMutationHeader.ControlMutationKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum ControlMutationHeader.ControlMutationKind { Create=1, Update=2, Delete=3 }
"####,
        holds: &[],
    },
    Type {
        name: "ControlPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum ControlPermission { Promote=1, ManageStandbys=2, ManageCustodyEntitlements=3, ManageDistributors=4 }
"####,
        holds: &[],
    },
    Type {
        name: "ControlPosition",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlPosition {
    control_seq@1: u32
    control_head@2: [32]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "ControlPrincipal",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A stable identity in control. Assignments, entitlements, grants and
// root signing name it by ID. References survive independent rotations of
// the signing and transport keys.
type ControlPrincipal {
    id@1: u32
    keys@2: ParticipantKeys
}
"####,
        holds: &["ParticipantKeys"],
    },
    Type {
        name: "ControlQuery",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Send at most one position. Omit both to request genesis.
type ControlQuery {
    checkpoint@1: ?CheckpointPin
    // With a verified position, return only the suffix after that exact head.
    after@2: ?ControlPosition
}
"####,
        holds: &["CheckpointPin", "ControlPosition"],
    },
    Type {
        name: "ControlSequence",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A run of the control sequence for a reader that verifies it on its own:
// consecutive versions of core.ControlWrite from a stated sequence number.
// The reader applies them to the control state it already verified, to
// genesis under its pinned cluster ID, or to the checkpoint beside them.
//
// - Enrolment, rebases and root reads carry the sequence to the serving head.
// - Member greetings and public reads can page from a verified position.
// - A projection snapshot adds decisions since the member greeting.
// - A projection delta carries the decisions of its block.
// - A reader that pinned a checkpoint states the pin. The leader rebuilds
// the checkpoint at that sequence number by replay and sends it with the
// versions that follow. The reader checks the digest of the checkpoint
// against its pin before it trusts a field of it.
type ControlSequence {
    // Present when the sequence begins from a pinned checkpoint.
    checkpoint@1: ?ControlCheckpoint
    // control_seq of the first write.
    first@2: u32
    // One version of ControlWrite for each sequence number from first on,
    // with no gap.
    writes@3: []ControlWrite
    law after_checkpoint (Value)
}
"####,
        holds: &["ControlCheckpoint", "ControlWrite"],
    },
    Type {
        name: "ControlSignature",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlSignature {
    principal_id@1: u32
    role@2: ControlSignature.SignatureRole
    signature@3: [64]u8
}
"####,
        holds: &["ControlSignature.SignatureRole"],
    },
    Type {
        name: "ControlSignature.SignatureRole",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum ControlSignature.SignatureRole { Root=1, IncomingRoot=2, Grantee=3 }
"####,
        holds: &[],
    },
    Type {
        name: "ControlState",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The control state that replaying every version of ControlWrite
// produces: each live entity with its version, and the last allocated
// ID of each allocated type.
type ControlState {
    principals@1: []ControlState.PrincipalEntry
    root_signing@2: ControlState.SigningEntry
    grants@3: []ControlState.GrantEntry
    leader_assignment@4: ControlState.LeaderEntry
    wrapping_recipients@5: []ControlState.RecipientEntry
    recovery_policy@6: ControlState.RecoveryEntry
    custody_entitlements@7: []ControlState.EntitlementEntry
    distributor_assignments@8: []ControlState.DistributorEntry
    verification@9: ControlState.VerificationEntry
    cluster_identity@10: ControlState.IdentityEntry
    standby_assignments@11: []ControlState.StandbyEntry
    last_allocated@12: AllocationCounters
    law ordered (Value): Each list of entities is in strictly increasing order
        of the ID of its value.
    law allocated (Value): Every ID in a list is at least 1 and at most the
        last allocated ID of its type.
    law distinct_keys (Value)
    law leader (Value)
    law standby_principals (Value)
    law standby_not_leader (Value)
    law root_signers (Value)
    law grant_principals (Value)
    law entitlement_principals (Value)
    law distributor_principals (Value)
    law custody_recipient (Value)
    law guard_recipient (Value)
    law operational_keys (Value): The principal of LeaderAssignment, of each
        standby assignment, of each distributor assignment and of each custody
        entitlement has an Ed25519 signing key. The leader, every standby and
        every distributor also have a TLS key fingerprint.
    law entity_laws (Value): The entity laws of each entity type hold over its
        list.
}
"####,
        holds: &[
            "ControlState.PrincipalEntry",
            "ControlState.SigningEntry",
            "ControlState.GrantEntry",
            "ControlState.LeaderEntry",
            "ControlState.RecipientEntry",
            "ControlState.RecoveryEntry",
            "ControlState.EntitlementEntry",
            "ControlState.DistributorEntry",
            "ControlState.VerificationEntry",
            "ControlState.IdentityEntry",
            "ControlState.StandbyEntry",
            "AllocationCounters",
        ],
    },
    Type {
        name: "ControlState.DistributorEntry",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlState.DistributorEntry {
    version@1: u32
    value@2: DistributorAssignment
}
"####,
        holds: &["DistributorAssignment"],
    },
    Type {
        name: "ControlState.EntitlementEntry",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlState.EntitlementEntry {
    version@1: u32
    value@2: CustodyEntitlement
}
"####,
        holds: &["CustodyEntitlement"],
    },
    Type {
        name: "ControlState.GrantEntry",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlState.GrantEntry {
    version@1: u32
    value@2: ControlGrant
}
"####,
        holds: &["ControlGrant"],
    },
    Type {
        name: "ControlState.IdentityEntry",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlState.IdentityEntry {
    version@1: u32
    value@2: ClusterIdentity
}
"####,
        holds: &["ClusterIdentity"],
    },
    Type {
        name: "ControlState.LeaderEntry",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlState.LeaderEntry {
    version@1: u32
    value@2: LeaderAssignment
}
"####,
        holds: &["LeaderAssignment"],
    },
    Type {
        name: "ControlState.PrincipalEntry",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlState.PrincipalEntry {
    version@1: u32
    value@2: ControlPrincipal
}
"####,
        holds: &["ControlPrincipal"],
    },
    Type {
        name: "ControlState.RecipientEntry",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlState.RecipientEntry {
    version@1: u32
    value@2: WrappingRecipient
}
"####,
        holds: &["WrappingRecipient"],
    },
    Type {
        name: "ControlState.RecoveryEntry",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlState.RecoveryEntry {
    version@1: u32
    value@2: RecoveryPolicy
}
"####,
        holds: &["RecoveryPolicy"],
    },
    Type {
        name: "ControlState.SigningEntry",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlState.SigningEntry {
    version@1: u32
    value@2: RootSigning
}
"####,
        holds: &["RootSigning"],
    },
    Type {
        name: "ControlState.StandbyEntry",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlState.StandbyEntry {
    version@1: u32
    value@2: StandbyAssignment
}
"####,
        holds: &["StandbyAssignment"],
    },
    Type {
        name: "ControlState.VerificationEntry",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlState.VerificationEntry {
    version@1: u32
    value@2: VerificationPolicy
}
"####,
        holds: &["VerificationPolicy"],
    },
    Type {
        name: "ControlStatusReport",
        entity: None,
        linked: false,
        split: false,
        text: r####"// What a read session sees of control and custody.
type ControlStatusReport {
    control_seq@1: u32
    control_head@2: [32]u8
    state@3: ControlState
    coverage@4: RecoveryCoverage
    work@5: []KeyWork
}
"####,
        holds: &["ControlState", "RecoveryCoverage", "KeyWork"],
    },
    Type {
        name: "ControlSubmission",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A control decision as a caller relays it: what signers pass around as a
// file while they add their signatures. Relaying it confers no authority.
// The leader verifies the decision against its control state and applies
// it through System.ApplyControl.
type ControlSubmission {
    // The sequence number the decision takes: one above the control head
    // it was prepared on. Any other number is refused as stale, and the
    // proposer prepares the decision again.
    control_seq@1: u32
    write@2: ControlWrite
    // Optional admissions for the leader and standbys. Each supplied node
    // has ID zero, MemberActive status and the keys of its principal.
    nodes@3: []Node
}
"####,
        holds: &["ControlWrite", "Node"],
    },
    Type {
        name: "ControlWrite",
        entity: Some(53),
        linked: true,
        split: false,
        text: r####"// The control sequence in the core log. Each version holds one decision:
// its ordered changes and the signatures that authorise it. The version
// is control_seq. The control state is the result of applying the
// changes of every version in order under the laws of the control
// module. Neither the preceding control head nor the resulting state
// is stored: each reader derives both.
//
// The root is the signers of control.RootSigning. A grantee is a
// principal with a control.ControlGrant. The preceding state is the
// control state before the decision, the resulting state the one after
// it. A decision changes root signing when it updates control.RootSigning
// or the principal of a signer of the resulting control.RootSigning.
//
// The leader applies a decision through System.ApplyControl as the first
// write of a block, and the same write holds the operational effects of
// the decision. The proposed and the stored payload are the same bytes. A
// verifier checks the decisions and their signatures from the pinned
// cluster ID, or from a pinned control.ControlCheckpoint, without reading
// any other write. The place of a decision in its block is a law of
// block.Block.
type ControlWrite {
    changes@1: ControlChanges
    signatures@2: []ControlSignature
    law distinct_signers (Value)
    law one_grantee (Value)
    law authorising_signature (Value)
    law delegated_changes (Value)
    law retained (Instance)
    law unsigned_genesis (Instance)
    law signed_successor (Instance)
    law replay (Global): Each version applies to the control state of the
        version before it and yields a control state that satisfies the laws
        of the control module. The stored changes are the changes that the
        signers signed.
    law leadership (Global): A decision that updates control.LeaderAssignment
        opens a new leadership epoch. The incoming leader records it as the
        only write in the first block of that epoch. The resume_from of that
        update names the last block of the preceding epoch with its final
        write and both branch heads.
    law commitment (Global): The control head of a version is the SHA-256
        digest of OpenDeploy/control/v2, the control head of the version
        before it, control_seq as a big-endian u32, the canonical encoding of
        changes and the state digest: the SHA-256 digest of
        OpenDeploy/control-state/v1 and the canonical encoding of the
        resulting control.ControlState. Version 1 takes 32 zero bytes for the
        head before it, and its control head is the cluster ID that the
        verifier pinned.
    law retention (Global): Every version and its signatures outlive pruning
        and compaction.
    law effects (Global): A present changes.effects is the SHA-256 digest of
        OpenDeploy/control-effects/v1, the big-endian u64 count of the
        mutations that follow the ControlWrite mutation in its write and the
        accepted hash of each in order.
    law valid_signatures (Access): Each signature verifies over the control
        head of its version: a Root or Grantee signature under the signing key
        of its principal in the preceding state, an IncomingRoot signature
        under the signing key of its principal in the resulting state.
    law root_signature_needs_signer (Access): A Root signature requires its
        principal to be a signer of the preceding control.RootSigning.
    law root (Access): A decision with no Grantee signature requires Root
        signatures of at least the threshold of the preceding
        control.RootSigning. The root authorises every decision that the state
        laws allow, with no grant and without the consent of a grantee.
    law incoming_needs_root_change (Access): An IncomingRoot signature
        requires a decision that changes root signing.
    law incoming_needs_signer (Access): An IncomingRoot signature requires its
        principal to be a signer of the resulting control.RootSigning.
    law incoming_root (Access): A decision that changes root signing requires
        IncomingRoot signatures of at least the threshold of the resulting
        control.RootSigning. They count towards no other threshold.
    law grantee_needs_grant (Access): A principal may sign as Grantee for a
        single update replacing only its own TLS key fingerprint. Otherwise a
        Grantee signature requires a control.ControlGrant of its principal in
        the preceding state. The permissions of that grant are the whole
        authority of the grantee: an assignment or entitlement adds none, and
        no permission lets a grantee delegate.
    law promotion (Access): A grantee updating control.LeaderAssignment
        requires Promote and a standby assignment of the incoming leader in
        the preceding state. Promote covers that update, the delete of that
        standby assignment and the create of a standby assignment for the
        outgoing leader.
    law standby_needs_permission (Access): A grantee creating or deleting a
        standby assignment that Promote does not cover requires
        ManageStandbys. So does a grantee updating control.LeaderAssignment
        without creating a standby assignment for the outgoing leader.
    law distributor_needs_permission (Access): A grantee creating or deleting
        a distributor assignment requires ManageDistributors.
    law entitlement_needs_permission (Access): A grantee creating, updating or
        deleting a custody entitlement requires ManageCustodyEntitlements.
    law new_principal (Access): A grantee creating a principal requires, in
        the same decision, a create that its permissions cover of a standby
        assignment, distributor assignment or custody entitlement for that
        principal.
    law apply_control (Access): Writing ControlWrite requires
        System.ApplyControl. The author is Root with ID 0 at genesis and
        otherwise the control principal that the resulting LeaderAssignment
        names. The write carries no proposal signature and no nonce.
}
"####,
        holds: &["ControlChanges", "ControlSignature"],
    },
    Type {
        name: "CoreFrame",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The changes to ViewerCore, applied in order.
//
// CoreFrame and ReportedFrame hold the same fields, and each carries the
// changes of its own tree: a change of one cannot hold a leaf of the other.
type CoreFrame {
    changes@1: []CoreStateChange
}
"####,
        holds: &["CoreStateChange"],
    },
    Type {
        name: "CoreStateChange",
        entity: None,
        linked: false,
        split: false,
        text: r####"// One change to the core tree: the leaf now at a path, or the removal of a
// path. ReportedStateChange is the same for the reported tree.
type CoreStateChange {
    // The tag of each field and the id of each element on the way from the
    // top type of the tree to the leaf. The element of a list of versions
    // is the version. An ACME hostname group is keyed by the first 53 bits
    // of the SHA-256 of its hostname. Every element is below 2^53.
    path@1: []u64
    // the path is gone, with everything under it
    removed@2: bool
    // the leaf at the path, absent in a removal. A JSON response carries
    // entity_type, entity_id and version beside it
    leaf@3: ?CoreStateLeaf
    law a_change_sets_or_removes (Value)
}
"####,
        holds: &["CoreStateLeaf"],
    },
    Type {
        name: "CoreStateLeaf",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The core tree path determines the leaf kind. The frame also states it
// explicitly. Each tree numbers its own alternatives. A wrapped entity
// includes the metadata of its last write. Guard key records, custody
// records and instance credentials have no viewer leaves.
type CoreStateLeaf {
    value@1: oneof { SystemConfigWrapper@1: SystemConfigWrapper | NodeWrapper@2: NodeWrapper | NetworkPolicyWrapper@3: NetworkPolicyWrapper | DomainAllocationWrapper@4: DomainAllocationWrapper | NodeAccessPolicyWrapper@5: NodeAccessPolicyWrapper | ClusterGrantTemplateWrapper@6: ClusterGrantTemplateWrapper | ClusterGrantWrapper@7: ClusterGrantWrapper | NixStoreGenerationWrapper@8: NixStoreGenerationWrapper | AcmeIssuanceAttemptWrapper@9: AcmeIssuanceAttemptWrapper | SpaceWrapper@10: SpaceWrapper | OptionalDeploymentWrapper@11: OptionalDeploymentWrapper | InstanceWrapper@12: InstanceWrapper | SecretWrapper@13: SecretWrapper | PlainValueWrapper@14: PlainValueWrapper | VaultDirectoryWrapper@15: VaultDirectoryWrapper | AssetDirectoryWrapper@16: AssetDirectoryWrapper | UserWrapper@17: UserWrapper | AgentSessionWrapper@18: AgentSessionWrapper | UserSessionWrapper@19: UserSessionWrapper | u64@20: u64 | string@21: string | UserInviteWrapper@22: UserInviteWrapper | UserRecoveryWrapper@23: UserRecoveryWrapper | ListDescriptor@24: ListDescriptor | CoreEntityCounts@25: ViewerCore.CoreCounts.CoreEntityCounts | DeploymentCounts@26: ViewerCore.CoreCounts.DeploymentCounts | InstanceCounts@27: ViewerCore.CoreCounts.InstanceCounts | NodeCounts@28: ViewerCore.CoreCounts.NodeCounts | ValueCounts@29: ViewerCore.CoreCounts.ValueCounts | ReconcilingEntityCounts@30: ViewerCore.CoreCounts.ReconcilingEntityCounts | NodeInviteWrapper@31: NodeInviteWrapper | NodeProfileWrapper@32: NodeProfileWrapper | SpaceServiceAccountWrapper@33: SpaceServiceAccountWrapper | AgentSessionInviteWrapper@34: AgentSessionInviteWrapper | AssetViewWrapper@35: AssetViewWrapper | IngressWrapper@36: IngressWrapper | SpaceGrantTemplateWrapper@37: SpaceGrantTemplateWrapper | SpaceGrantWrapper@38: SpaceGrantWrapper | SourceWrapper@39: SourceWrapper | ClusterServiceAccountWrapper@40: ClusterServiceAccountWrapper | SecretPlacementWrapper@41: SecretPlacementWrapper | PlainValuePlacementWrapper@42: PlainValuePlacementWrapper | AssetPlacementWrapper@43: AssetPlacementWrapper | UserProfileWrapper@44: UserProfileWrapper }
}
"####,
        holds: &[
            "SystemConfigWrapper",
            "NodeWrapper",
            "NetworkPolicyWrapper",
            "DomainAllocationWrapper",
            "NodeAccessPolicyWrapper",
            "ClusterGrantTemplateWrapper",
            "ClusterGrantWrapper",
            "NixStoreGenerationWrapper",
            "AcmeIssuanceAttemptWrapper",
            "SpaceWrapper",
            "OptionalDeploymentWrapper",
            "InstanceWrapper",
            "SecretWrapper",
            "PlainValueWrapper",
            "VaultDirectoryWrapper",
            "AssetDirectoryWrapper",
            "UserWrapper",
            "AgentSessionWrapper",
            "UserSessionWrapper",
            "UserInviteWrapper",
            "UserRecoveryWrapper",
            "ListDescriptor",
            "ViewerCore.CoreCounts.CoreEntityCounts",
            "ViewerCore.CoreCounts.DeploymentCounts",
            "ViewerCore.CoreCounts.InstanceCounts",
            "ViewerCore.CoreCounts.NodeCounts",
            "ViewerCore.CoreCounts.ValueCounts",
            "ViewerCore.CoreCounts.ReconcilingEntityCounts",
            "NodeInviteWrapper",
            "NodeProfileWrapper",
            "SpaceServiceAccountWrapper",
            "AgentSessionInviteWrapper",
            "AssetViewWrapper",
            "IngressWrapper",
            "SpaceGrantTemplateWrapper",
            "SpaceGrantWrapper",
            "SourceWrapper",
            "ClusterServiceAccountWrapper",
            "SecretPlacementWrapper",
            "PlainValuePlacementWrapper",
            "AssetPlacementWrapper",
            "UserProfileWrapper",
        ],
    },
    Type {
        name: "Credential",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Credential {
    secret@1: bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "CustodialKey",
        entity: Some(37),
        linked: true,
        split: false,
        text: r####"// A scope key belongs to a scope and an epoch, not to a node. Custodians
// hold copies of it under Standard and shares of it under TDH2a.
//
// - A space scope protects the secrets of one space. It states the number
// of the space.
// - The ingress scope protects the certificate keys issued through ACME.
// - The leader scope protects the credentials of the cluster itself: the
// workload CA and the
// credentials in the settings. The leader and every standby hold it.
// No entitlement names it.
//
// Control states who may hold a key: a principal whose live
// CustodyEntitlement has a selector that covers the scope, where AllSpaces
// covers every space scope and not the ingress scope. This record states
// which keys exist.
//
// Reserve the ID and epoch before any exchange. The highest epoch
// is the only write target. While pending it accepts no encrypted values.
// Older established epochs remain usable for retained ciphertext.
type CustodialKey {
    id@1: u64
    scope@2: CustodyScopeId
    epoch@3: u64
    state@4: oneof { Pending@1: CustodialKey.Pending | Established@2: CustodialKey.Established }
    law establish_once (Instance)
    law pending_on_create (Instance)
    law fixed_scope (Instance)
    law space_epoch (Entity)
    law ingress_epoch (Entity)
    law leader_epoch (Entity)
    law atomic_establishment (Global): The leader establishes the key, its
        recovery copy and the initial TDH2a pair in one event immediately
        after the signed CustodianContribution for this pending key. Both
        events commit together. Loss of all holders requires recovery. The
        leader mints a key of the leader scope itself, at genesis in the block
        that founds the cluster.
    law rotation (Global): Each new key has a higher epoch than every earlier
        key in its scope.
    law retention (Global): Keep the current key of each existing scope and
        every key referenced by a retained Secret version, including a pinned
        version. Retire remaining pairs and remove recovery records and mint
        evidence when deleting the key.
    law space_exists (Global): Creating a CustodialKey of a space scope
        requires the Space of that number to exist.
    law rotate (Access): RotateCustodialKeys requires custody.rotate in the
        target space or cluster_custody.rotate for the ingress and leader
        scopes. The permission confers no access to key material or secret
        values.
}
"####,
        holds: &[
            "CustodyScopeId",
            "CustodialKey.Pending",
            "CustodialKey.Established",
        ],
    },
    Type {
        name: "CustodialKey.Established",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodialKey.Established {
    public_key@1: [32]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "CustodialKey.Pending",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodialKey.Pending {
}
"####,
        holds: &[],
    },
    Type {
        name: "CustodialKeyRecovery",
        entity: Some(38),
        linked: true,
        split: true,
        text: r####"// The copy of one established scope key for one version of one custody
// wrapping recipient. A new entitlement or operational pair needs no
// additional recovery copy. A change of the recipient or of its key takes
// effect with its decision and leaves every existing copy in place: the
// holders seal new copies for the current reference, and the root removes
// the old ones once those exist.
type CustodialKeyRecovery {
    id@1: u64
    key_id@2: u64
    // A custody recipient of the control state and the version of its key
    // that the copy is sealed to.
    recipient@3: WrappingKeyRef
    material@4: oneof { Standard@1: CustodialKeyRecovery.Standard | Threshold@2: CustodialKeyRecovery.Threshold }
    law never_updated (Instance)
    law one_per_key (Entity)
    law active_recipient (Global)
    law suite (Global)
    law binding (Global): Each wrap authenticates the cluster, the custody
        recipient and its version, the custodial key ID, scope, epoch, suite
        and contributor role. Threshold wraps also bind both original
        verification points. Their sum must equal the custodial public key.
    law original_wrap (Global): At establishment the recipient reference and
        the custodian wrap hash must match the immediately preceding
        CustodianContribution. Standard commits to wrapped_private_key. TDH2a
        commits to wrapped_custodian_share and the recovery points must match
        the first pair.
    law recovery (Global): Verify the recovered private key against the public
        key, or each share against its point and the pair against the public
        key. Test a retained value when available. Restore threshold service
        with fresh pairs. Never reinstall a retired pair or its shares.
    law rewrap_pair (Global): Creating a Threshold copy through
        Cluster.RewrapCustody requires its two points to be those of a live
        CustodianPair of the key that the author holds.
    law delete_needs_current_copy (Global): A CustodialKeyRecovery cannot be
        deleted while it names the custody recipient of RecoveryPolicy at its
        current version, or while no other copy of the same key names that
        reference.
    law copy (Access): Creating a CustodialKeyRecovery requires
        System.AcquireCustody in the establishment of its key,
        Cluster.RewrapCustody or Client.RewrapRecovery.
    law retire (Access): Deleting a CustodialKeyRecovery requires
        Client.RetireRecoveryCopies.
}
"####,
        holds: &[
            "WrappingKeyRef",
            "CustodialKeyRecovery.Standard",
            "CustodialKeyRecovery.Threshold",
        ],
    },
    Type {
        name: "CustodialKeyRecovery.Standard",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodialKeyRecovery.Standard {
    wrapped_private_key@1: SealedCopy  [redacted partition]
}
"####,
        holds: &["SealedCopy"],
    },
    Type {
        name: "CustodialKeyRecovery.Threshold",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodialKeyRecovery.Threshold {
    // These commitments survive retirement of the original pair.
    custodian_point@1: [32]u8
    leader_point@2: [32]u8
    // Each contributor independently wraps its part of one matched
    // pair to the same recipient version.
    // Tdh2a wraps both coordinates of each contributor together.
    wrapped_custodian_share@3: SealedCopy  [redacted partition]
    wrapped_leader_share@4: SealedCopy  [redacted partition]
}
"####,
        holds: &["SealedCopy"],
    },
    Type {
        name: "CustodialKeyRequest",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodialKeyRequest {
    scope@1: CustodyScopeId
}
"####,
        holds: &["CustodyScopeId"],
    },
    Type {
        name: "CustodialWriteParts",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Once the scope has a public key, writing needs no custodian online.
// The author signs the complete proposal, including the initial placement
// on creation or cloning and every change to a referring pin.
// For the first Secret, omit sealed from the proposal and
// commit to H(varint(key_id)), H(encrypted_value) and H(canonical DataKeyWrap).
// For the accepted mutation, derive the body commitment using the
// digest of the redacted partition followed by these three digests.
// Only the redacted core frame carries this list.
// The secret guard seals the wrap against the resolved ID and content hash.
type CustodialWriteParts {
    custody@1: CustodyKeyContext
    encrypted_value@2: bytes
    wrap@3: DataKeyWrap
}
"####,
        holds: &["CustodyKeyContext", "DataKeyWrap"],
    },
    Type {
        name: "CustodianContribution",
        entity: Some(41),
        linked: true,
        split: false,
        text: r####"// The first holder's public evidence for a mint, in either suite.
// Its event signature authenticates the holder. The possession proof
// establishes control of the private material behind custodian_point.
// The recovery ciphertext travels separately and is stored only once.
type CustodianContribution {
    id@1: u64
    offer@2: MintOffer
    // Standard uses the scope public key. TDH2a uses the holder's point.
    custodian_point@3: [32]u8
    proof@4: CustodianPair.ShareProof
    // SHA-256 of the canonical SealedCopy supplied with confirmation.
    recovery_hash@5: [32]u8
    law suite (Value)
    law immutable_evidence (Instance)
    law one_mint (Entity)
    law pending_epoch (Global)
    law establishment (Global): Accept the contribution and the immediately
        following establishment by the leader together in one core block.
        Verify possession against the offer. Standard establishes the
        custodian point as the public key. TDH2a establishes the sum of both
        points and records the matching proofs in the first pair. The holder's
        recovery wrap must match recovery_hash.
    law historical_evidence (Global): Retain the contribution with its key.
        Check the leader, the entitlement and the custody recovery recipient
        against the control state at the mint. A later change of leader,
        entitlement or recovery recipient or the retirement of a pair leaves
        the original evidence intact. It grants no current authority.
    law current_offer (Global): Creating a CustodianContribution requires
        offer.terms to state this cluster, the principal of the
        LeaderAssignment, the leadership epoch and the custody suite of the
        cluster.
    law offer_holder (Global): Creating a CustodianContribution requires
        offer.terms.holder to be LeaderAndStandbys for a key of the leader
        scope, and for any other key a live CustodyEntitlement that covers
        offer.terms.scope.
    law recovery_recipient (Global): Creating a CustodianContribution requires
        offer.terms.recovery_recipient to name the custody recipient of
        RecoveryPolicy at its current version, and recovery_key_hash to be the
        SHA-256 of the public key of that recipient.
    law mint (Access): Creating a CustodianContribution requires
        Cluster.AcquireCustody. The author is the principal of the entitlement
        that the offer names, and for a key of the leader scope the leader
        principal. The offer verifies under the signing key of the leader
        principal and the write under the signing key of the author. Both
        checks apply when the leader is also the custodian.
}
"####,
        holds: &["MintOffer", "CustodianPair.ShareProof"],
    },
    Type {
        name: "CustodianPair",
        entity: Some(40),
        linked: true,
        split: false,
        text: r####"// A completed two-party establishment for TDH2a. Both parties
// store their private shares locally by pair ID. Each standby acquires
// a copy of the existing leader share. Adding a standby creates no new
// pair. Only the points and proofs enter this record. Standard uses no
// operational pair.
//
// The holder of the custodian share is a custody entitlement, and the
// principal of that entitlement serves it. The leader scope has one pair
// for each epoch, held by the leader and the standbys. Each of them holds
// both halves of it.
type CustodianPair {
    id@1: u64
    key_id@2: u64
    holder@3: oneof { CustodyEntitlementId@1: u32 | LeaderAndStandbys@2: LeaderAndStandbys }
    custodian_point@4: [32]u8
    leader_point@5: [32]u8
    custodian_proof@6: CustodianPair.ShareProof
    leader_proof@7: CustodianPair.ShareProof
    law two_coordinates (Value)
    law never_updated (Instance)
    law one_per_entitlement (Entity)
    law one_leader_pair (Entity)
    law live_holder (Global): The entitlement that the pair names is live and
        covers the scope of the key of the pair.
    law leader_scope (Global)
    law established_key (Global)
    law verified_pair (Global): Verify both proofs of possession for this
        cluster, suite, key, holder and control head: the head current for the
        write, or for the pairs of a leader replacement the head before the
        decision. The points sum to the custodial public key. For each key a
        custodian point may appear in only one pair throughout history,
        including retired pairs. Commit the first pair with the key and its
        recovery copy.
    law authenticated_join (Global): An additional pair requires a fresh
        authenticated join. Only the joining holder receives the masked share,
        from an existing holder or from the root that opened a recovery copy.
        Erase the offsets after establishment.
    law retirement (Global): Stop serving this pair, including pending
        releases. The leader and every standby erase the leader share. A later
        entitlement establishes a fresh pair under a new ID. Retirement
        preserves the epoch's independent recovery path.
    law threshold_suite (Global)
}
"####,
        holds: &["LeaderAndStandbys", "CustodianPair.ShareProof"],
    },
    Type {
        name: "CustodianPair.ShareProof",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodianPair.ShareProof {
    challenge@1: [32]u8
    response@2: [32]u8
    // Required for both shares. Standard mints and joins use one response.
    second_response@3: ?[32]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "CustodyEntitlement",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The scopes whose keys a principal may hold, in every retained epoch.
type CustodyEntitlement {
    id@1: u32
    principal_id@2: u32
    selectors@3: []oneof { AllSpaces@1: CustodyEntitlement.AllSpaces | ExactScope@2: CustodyEntitlement.ExactScope }
    law selection (Value)
    law leader_by_role (Value)
    law no_overlap (Value)
    law distinct_selectors (Value)
    law fixed_principal (Instance)
    law one_per_principal (Entity)
}
"####,
        holds: &[
            "CustodyEntitlement.AllSpaces",
            "CustodyEntitlement.ExactScope",
        ],
    },
    Type {
        name: "CustodyEntitlement.AllSpaces",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodyEntitlement.AllSpaces {
}
"####,
        holds: &[],
    },
    Type {
        name: "CustodyEntitlement.ExactScope",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodyEntitlement.ExactScope {
    scope@1: CustodyScopeId
}
"####,
        holds: &["CustodyScopeId"],
    },
    Type {
        name: "CustodyKeyContext",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The exchange carries one established epoch with its cluster and suite.
// MintOffer identifies a pending epoch separately.
// For a write the key must match the current record in that scope.
// For a release it is the record named by the stored key_id.
type CustodyKeyContext {
    cluster@1: [32]u8
    suite@2: CustodySuite
    key@3: CustodialKey
}
"####,
        holds: &["CustodySuite", "CustodialKey"],
    },
    Type {
        name: "CustodyRestoreRequest",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The root answers only for keys that it opened from its own copies. A
// signer of the root signs SHA-256 of "OpenDeploy/custody-restore/v2", the
// cluster ID and this record with a signature of zeros.
type CustodyRestoreRequest {
    control_head@1: [32]u8
    // The principal whose requests the root answers.
    principal_id@2: u32
    transfers@3: []CustodyRestoreRequest.CustodyAnswer
    nonce@4: [32]u8
    signer_id@5: u32
    signature@6: [64]u8
}
"####,
        holds: &["CustodyRestoreRequest.CustodyAnswer"],
    },
    Type {
        name: "CustodyRestoreRequest.CustodyAnswer",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodyRestoreRequest.CustodyAnswer {
    // The join_id of a waiting TransferRequest.
    join_id@1: [32]u8
    transfer@2: CustodyTransfer
}
"####,
        holds: &["CustodyTransfer"],
    },
    Type {
        name: "CustodyRestoreStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodyRestoreStatus {
    // Requests of the custodian that no other holder can serve.
    waiting@1: []TransferRequest
    // The established keys of its entitlement that it does not hold yet.
    missing@2: []u64
}
"####,
        holds: &["TransferRequest"],
    },
    Type {
        name: "CustodyScopeId",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The scope of a custodial key. It is derived from the resource and has
// no entity of its own.
type CustodyScopeId {
    kind@1: oneof { SpaceScope@1: CustodyScopeId.SpaceScope | IngressScope@2: CustodyScopeId.IngressScope | LeaderScope@3: CustodyScopeId.LeaderScope }
}
"####,
        holds: &[
            "CustodyScopeId.SpaceScope",
            "CustodyScopeId.IngressScope",
            "CustodyScopeId.LeaderScope",
        ],
    },
    Type {
        name: "CustodyScopeId.IngressScope",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodyScopeId.IngressScope {
}
"####,
        holds: &[],
    },
    Type {
        name: "CustodyScopeId.LeaderScope",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodyScopeId.LeaderScope {
}
"####,
        holds: &[],
    },
    Type {
        name: "CustodyScopeId.SpaceScope",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodyScopeId.SpaceScope {
    id@1: u32
    law space_number (Value)
}
"####,
        holds: &[],
    },
    Type {
        name: "CustodySource",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Where a key or a share comes from, or where it went.
type CustodySource {
    holder@1: oneof { CustodyEntitlementId@1: u32 | CustodianPairId@2: u64 | LeaderAndStandbys@3: LeaderAndStandbys }
    law source (Value): Under Standard the holder is the live entitlement of
        the sending principal that covers the scope of the key, or
        LeaderAndStandbys for a key of the leader scope. Under Tdh2a the
        holder is a live CustodianPair of the key. Naming a source gives no
        authority to release.
}
"####,
        holds: &["LeaderAndStandbys"],
    },
    Type {
        name: "CustodySuite",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Standard uses one private key. TDH2a uses independent
// two-party shares.
enum CustodySuite { Standard=1, Tdh2a=2 }
"####,
        holds: &[],
    },
    Type {
        name: "CustodyTransfer",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodyTransfer {
    transfer@1: KeyTransfer
    // A fresh contribution to the leader's new pair, TDH2a only.
    mask@2: ?bytes
}
"####,
        holds: &["KeyTransfer"],
    },
    Type {
        name: "DataKeyWrap",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The writer creates this inner wrap using the scope's public key.
// Its ciphertext holds the encrypted DEK. The secret guard seals the whole
// encoded record before storage and opens that seal for a release.
type DataKeyWrap {
    point@1: [32]u8
    ciphertext@2: bytes
    challenge@3: [32]u8
    response@4: [32]u8
    // A second ephemeral point under the independent base for TDH2a.
    second@5: ?[32]u8
    // The proposed header and first mutation before assignment and sealing.
    // Include the initial placement mutation for a user-managed create or clone.
    origin@6: [32]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "DeletedFilter",
        entity: None,
        linked: false,
        split: false,
        text: r####"type DeletedFilter {
    limit@1: u32
    space_id@2: ?u64
    offset@3: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "DeletedPage",
        entity: None,
        linked: false,
        split: false,
        text: r####"type DeletedPage {
    total@1: u32
    items@2: []DeletedPage.DeletedDeployment
}
"####,
        holds: &["DeletedPage.DeletedDeployment"],
    },
    Type {
        name: "DeletedPage.DeletedDeployment",
        entity: None,
        linked: false,
        split: false,
        text: r####"type DeletedPage.DeletedDeployment {
    last@1: DeploymentWrapper
    deleted@2: WriteMetadata
}
"####,
        holds: &["DeploymentWrapper", "WriteMetadata"],
    },
    Type {
        name: "Deployment",
        entity: Some(1),
        linked: true,
        split: true,
        text: r####"// A version of a Deployment is in use when it is the current version of the
// deployment, or an Instance that is not Finalized runs it. A deleted
// deployment has no current version, and a version of it stays in use until
// its instances are Finalized.
type Deployment {
    id@1: u64
    name@2: string
    space_id@3: u64
    spec@4: oneof { ContainerSpec@1: Deployment.ContainerSpec }
    scheduling@5: Deployment.Scheduling
    // absent: the volume is named by this deployment's id
    volume_id@6: ?u64
    // The signed, exact requests for this version. Each private use is
    // a zero-based index in the corresponding list. Visit env_vars in
    // canonical EnvKey order, then cross_deployment_mounts and asset_mounts
    // in list order. Assign each distinct target the next index at first
    // use. ID substitution during a move never renumbers these slots.
    dependencies@7: Deployment.DeploymentDependencies
    law exact_dependencies (Value): Each dependency list is distinct. Each
        index is within its typed list. First uses are consecutive from zero
        in canonical traversal order and consume the entire list. A literal or
        own address has no dependency.
    law own_address_needs_virtual (Value)
    law running_needs_version (Value)
    law protected_host_paths_reserved (Value): No host mount is of a protected
        path of a node, of a path under one or of a parent of one.
    law fixed_after_creation (Instance)
    law delete_needs_stopped (Instance)
    law volume_from_move (Instance): A created Deployment states no volume_id.
        The clone of a move has the volume of its source: the volume_id of the
        source when it is present, the id of the source otherwise.
    law deployment_identity (Entity): Within a space each deployment has a
        unique DNS label derived from its name as specified by DeploymentName.
    law address_refs_resolve (Entity): An AddressEnv names another virtual
        deployment and its actual space. An unchanged reference may survive
        deletion as an unresolved dependency.
    law dynamic_storage (Entity): The initial dynamic placement form requires
        a stateless workload with no host or deployment volume mounts and no
        default volume.
    law cross_deployment_mounts_resolve (Entity)
    law address_refs_in_reach (Entity): Each AddressEnv must be covered by
        connects_to. OwnAddressEnv needs no entry. Supplying an address grants
        no connectivity.
    law mount_sources_in_reach (Entity): Every cross-deployment mount names a
        deployment in the space of this deployment or in the default space.
    law volume_held_once (Entity): No two deployments have the same volume:
        volume_id when it is present, the id otherwise.
    law host_port_forwarded_once (Entity): No two deployments on a node
        forward the same host port of a protocol.
    law declared_peers (Global): A new exact dependency names another live
        virtual deployment. Each assigned version retains its own
        declarations. A missing peer is unreachable. A connection to another
        space also requires a current matching NetworkPolicy in that
        destination space.
    law local_account (Global): A space service account belongs to the
        deployment space. A cluster service account can be used in any space.
    law authorised_origin (Global): For a new or changed executable input the
        source pin names the current version available to this space. The
        repository or image must exactly match its origin. Revalidate
        availability before every new assignment or fetch. Retain the
        definition and exact input for audit after withdrawal.
    law signed_input (Global): A running specification using SignedInput
        requires a valid signature by a listed key over the selected immutable
        input. A mutable image tag alone is insufficient. A remote image
        requires the exact artifact digest before execution.
    law placement_nodes_are_members (Global)
    law stopped_after_write_on_draining_node (Global): Creating or updating a
        dedicated Deployment whose node is draining requires the written
        deployment to be stopped.
    law pinned_values_in_reach (Global): Every secret, plain value and asset
        the spec pins is in the space of this deployment or in the default
        space.
    law resources_within_node_capacity (Global): For dedicated placement,
        creating a Deployment that states resources, or updating one so that
        they change, requires each to be no greater than the capacity its node
        states: memory_bytes its memory, cpu_millis 1000 times its CPUs, and
        the count of a kind its devices of the kind. A node that states no
        capacity takes no deployment that states resources.
    law delete_needs_unnamed (Global): A Deployment cannot be deleted while a
        mount, Ingress, destination policy, SpaceGrant or SpaceGrantTemplate
        names it. An external policy source, an address, a connectivity
        declaration or a surviving instance does not prevent deletion. A
        dangling connectivity reference permits nothing.
    law permissions (Access): Viewing a Deployment requires deployment.view.
        Creating one requires deployment.write. Updating one requires
        deployment.view and deployment.write. Deleting one requires
        deployment.view and deployment.delete.
    law host_features (Access): Creating or updating a Deployment requires the
        permission of each host feature it uses: deployment.use_host_mounts
        for a host mount, deployment.use_host_network for the Host networking
        mode, and outside that mode deployment.use_privileged_ports for a host
        port below 1024 in a port forward. An update requires them for the
        features of the stored deployment as well.
    law use_source (Access): Creating a deployment or writing a running
        version requires source.use and current availability for its source in
        the deployment space. A change of executable input also requires
        source.use. Stopping or deleting it remains possible after withdrawal.
    law runs_as (Access): Creating or updating a Deployment requires
        service_account.run_as for a local account or
        cluster_service_account.run_as for a cluster account. Check both the
        stored and proposed accounts on update. Deleting a deployment that
        uses a cluster account also requires cluster_service_account.run_as.
    law pins (Access): Creating or updating a Deployment requires the view
        permission for every file pinned by the proposed spec, including
        unchanged pins. Each Secret requires secret.view, each PlainValue
        requires plain_value.view and each Asset requires asset.view. Pinning
        requires no secret.reveal. Removing a pin requires no permission on
        the removed file.
    law mounts (Access): Creating or updating a Deployment requires
        deployment.write on every deployment named by a cross-deployment mount
        of the proposed spec, including unchanged mounts. Removing a mount
        requires no permission on the removed deployment.
}
"####,
        holds: &[
            "Deployment.ContainerSpec",
            "Deployment.Scheduling",
            "Deployment.DeploymentDependencies",
        ],
    },
    Type {
        name: "Deployment.ContainerSpec",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec {
    container@1: Deployment.ContainerSpec.Container  [redacted partition]
    upgrade_strategy@2: oneof { Recreate@1: Deployment.ContainerSpec.Recreate | Rollover@2: Deployment.ContainerSpec.Rollover }
    networking@3: Deployment.ContainerSpec.NetworkingConfig
    // The service account the workload acts on the cluster as. With
    // none, the workload is given no session. A write of a deployment
    // whose saved or stated spec names an account needs run_as on it.
    service_account@4: ?ServiceAccountRef
    // Allows the privilege check without disclosing host paths.
    uses_host_mounts@5: bool
    // Authorised origin and verification policy for the private input.
    source_ref@6: SourceRef
    // Digest of the exact executable artifact when available.
    artifact_sha256@7: ?[32]u8
    // Evidence for the exact input under SignedInput.
    input_signature@8: ?[64]u8
    // Digest of the canonical source input checked against the private partition.
    input_digest@9: [32]u8
    law host_mounts_disclosed (Value)
    law readiness_env_key_reserved (Value)
    law devices_need_recreate (Value): A ContainerSpec whose container states
        a device states the upgrade strategy Recreate.
}
"####,
        holds: &[
            "Deployment.ContainerSpec.Container",
            "Deployment.ContainerSpec.Recreate",
            "Deployment.ContainerSpec.Rollover",
            "Deployment.ContainerSpec.NetworkingConfig",
            "ServiceAccountRef",
            "SourceRef",
        ],
    },
    Type {
        name: "Deployment.ContainerSpec.Container",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container {
    source@1: oneof { NixImageBuild@1: Deployment.ContainerSpec.Container.NixImageBuild | RemoteImage@2: Deployment.ContainerSpec.Container.RemoteImage }
    runtime@2: Deployment.ContainerSpec.Container.ContainerRuntime
}
"####,
        holds: &[
            "Deployment.ContainerSpec.Container.NixImageBuild",
            "Deployment.ContainerSpec.Container.RemoteImage",
            "Deployment.ContainerSpec.Container.ContainerRuntime",
        ],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime {
    // absent: the user of the image
    user@1: ?string
    // AddressEnv is the primary way to identify a peer. The
    // worker derives its stable inbound IPv6 address for
    // ordinal zero, even before that peer serves. OwnAddressEnv
    // uses this instance's deployment, space and ordinal.
    env_vars@2: map<string, oneof { LiteralEnv@1: Deployment.ContainerSpec.Container.ContainerRuntime.LiteralEnv | SecretEnv@2: Deployment.ContainerSpec.Container.ContainerRuntime.SecretEnv | PlainValueEnv@3: Deployment.ContainerSpec.Container.ContainerRuntime.PlainValueEnv | AssetEnv@4: Deployment.ContainerSpec.Container.ContainerRuntime.AssetEnv | AddressEnv@5: Deployment.ContainerSpec.Container.ContainerRuntime.AddressEnv | OwnAddressEnv@6: Deployment.ContainerSpec.Container.ContainerRuntime.OwnAddressEnv }>
    override_command@3: []string
    // absent: the working directory of the image
    override_working_dir@4: ?string
    // Where the container mounts the volume of the
    // deployment. DefaultPath: /data.
    default_volume@5: oneof { NoVolume@1: Deployment.ContainerSpec.Container.ContainerRuntime.NoVolume | DefaultPath@2: Deployment.ContainerSpec.Container.ContainerRuntime.DefaultPath | AtPath@3: Deployment.ContainerSpec.Container.ContainerRuntime.AtPath }  [unredacted partition]
    cross_deployment_mounts@6: []Deployment.ContainerSpec.Container.ContainerRuntime.CrossDeploymentMount
    host_mounts@7: []Deployment.ContainerSpec.Container.ContainerRuntime.HostMount
    asset_mounts@8: []Deployment.ContainerSpec.Container.ContainerRuntime.AssetMount
    dev_shm_size_bytes@9: ?u64
    file_descriptor_limit@10: ?u32
    // What an instance reserves and is limited to. A runtime
    // that states none of it states no resources.
    resources@11: ?Deployment.ContainerSpec.Container.ContainerRuntime.ContainerResources  [unredacted partition]
    law command_args_normal (Value): The first element of override_command,
        the executable, is not empty and has no surrounding white space. Every
        later element is an argument and is taken as it is.
}
"####,
        holds: &[
            "Deployment.ContainerSpec.Container.ContainerRuntime.LiteralEnv",
            "Deployment.ContainerSpec.Container.ContainerRuntime.SecretEnv",
            "Deployment.ContainerSpec.Container.ContainerRuntime.PlainValueEnv",
            "Deployment.ContainerSpec.Container.ContainerRuntime.AssetEnv",
            "Deployment.ContainerSpec.Container.ContainerRuntime.AddressEnv",
            "Deployment.ContainerSpec.Container.ContainerRuntime.OwnAddressEnv",
            "Deployment.ContainerSpec.Container.ContainerRuntime.NoVolume",
            "Deployment.ContainerSpec.Container.ContainerRuntime.DefaultPath",
            "Deployment.ContainerSpec.Container.ContainerRuntime.AtPath",
            "Deployment.ContainerSpec.Container.ContainerRuntime.CrossDeploymentMount",
            "Deployment.ContainerSpec.Container.ContainerRuntime.HostMount",
            "Deployment.ContainerSpec.Container.ContainerRuntime.AssetMount",
            "Deployment.ContainerSpec.Container.ContainerRuntime.ContainerResources",
        ],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.AddressEnv",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.AddressEnv {
    address_index@1: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.AssetEnv",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.AssetEnv {
    asset_index@1: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.AssetMount",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.AssetMount {
    asset_index@1: u32
    container_path@2: string
    permission@3: FilePermission
    law permission_read_only_or_execute (Value)
}
"####,
        holds: &["FilePermission"],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.AtPath",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.AtPath {
    container_path@1: string  [redacted partition]
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.ContainerResources",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.ContainerResources {
    // the reservation, which is also the limit
    memory_bytes@1: ?u64
    // the reservation, in thousandths of a CPU
    cpu_millis@2: ?u32
    // the hard limit, in thousandths of a CPU
    cpu_limit_millis@3: ?u32
    devices@4: []Deployment.ContainerSpec.Container.ContainerRuntime.ContainerResources.DeviceRequest
    law states_a_resource (Value): memory_bytes, cpu_millis or
        cpu_limit_millis is present, or devices is not empty.
    law memory_at_least_4_mib (Value): memory_bytes is absent or at least
        4194304.
    law cpu_limit_at_least_reservation (Value): A cpu_limit_millis stated
        together with cpu_millis is at least cpu_millis.
    law devices_sorted_unique (Value): devices are in ascending order of kind,
        and no kind is there twice.
}
"####,
        holds: &[
            "Deployment.ContainerSpec.Container.ContainerRuntime.ContainerResources.DeviceRequest",
        ],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.ContainerResources.DeviceRequest",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.ContainerResources.DeviceRequest {
    kind@1: DeviceKind
    count@2: u32
}
"####,
        holds: &["DeviceKind"],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.CrossDeploymentMount",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.CrossDeploymentMount {
    volume_index@1: u32
    container_path@2: string
    permission@3: FilePermission
    law permission_read_write_or_read_only (Value)
}
"####,
        holds: &["FilePermission"],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.DefaultPath",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.DefaultPath {
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.HostMount",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.HostMount {
    host_path@1: string
    container_path@2: string
    permission@3: FilePermission
    law permission_read_write_or_read_only (Value)
}
"####,
        holds: &["FilePermission"],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.LiteralEnv",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.LiteralEnv {
    value@1: string
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.NoVolume",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.NoVolume {
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.OwnAddressEnv",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.OwnAddressEnv {
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.PlainValueEnv",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.PlainValueEnv {
    plain_value_index@1: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.ContainerRuntime.SecretEnv",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.ContainerRuntime.SecretEnv {
    secret_index@1: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.NixImageBuild",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.NixImageBuild {
    repo@1: string
    flake@2: string
    // absent: the flake is built with no target stated
    target@3: ?string
    // the commit to build. absent: none is chosen yet
    version@4: ?string
    law flake_path (Value): flake is a clean path relative to the repository,
        with no NUL and no line break, whose last component is flake.nix.
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.Container.RemoteImage",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Container.RemoteImage {
    image@1: string
    // the version of the image to run. absent: none is
    // chosen yet
    version@2: ?string
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.NetworkingConfig",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.NetworkingConfig {
    mode@1: Deployment.ContainerSpec.NetworkingConfig.NetworkingMode
    port_forwarding@2: []Deployment.ContainerSpec.NetworkingConfig.PortForward
    // Applies to virtual workload traffic for this pinned version.
    connects_to@3: []oneof { DeploymentTarget@1: Deployment.ContainerSpec.NetworkingConfig.DeploymentTarget | OwnSpace@2: Deployment.ContainerSpec.NetworkingConfig.OwnSpace }
    law explicit_dependencies (Value): The list is empty for host networking.
        Entries are distinct. OwnSpace covers every current and future virtual
        deployment in this space. Empty permits no connections to other
        deployments.
    law port_forwarding_needs_virtual (Value)
    law port_forwards_distinct (Value): No two entries of port_forwarding have
        the same protocol and host_port.
}
"####,
        holds: &[
            "Deployment.ContainerSpec.NetworkingConfig.NetworkingMode",
            "Deployment.ContainerSpec.NetworkingConfig.PortForward",
            "Deployment.ContainerSpec.NetworkingConfig.DeploymentTarget",
            "Deployment.ContainerSpec.NetworkingConfig.OwnSpace",
        ],
    },
    Type {
        name: "Deployment.ContainerSpec.NetworkingConfig.DeploymentTarget",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.NetworkingConfig.DeploymentTarget {
    deployment_id@1: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.NetworkingConfig.NetworkingMode",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Deployment.ContainerSpec.NetworkingConfig.NetworkingMode { Virtual=1, Host=2 }
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.NetworkingConfig.OwnSpace",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.NetworkingConfig.OwnSpace {
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.NetworkingConfig.PortForward",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.NetworkingConfig.PortForward {
    protocol@1: Deployment.ContainerSpec.NetworkingConfig.PortForward.PortForwardProtocol
    host_port@2: u32
    container_port@3: u32
    ip_filter@4: []Deployment.ContainerSpec.NetworkingConfig.PortForward.IpFilter
    law ip_filter_distinct (Value): No entry of ip_filter is there twice.
}
"####,
        holds: &[
            "Deployment.ContainerSpec.NetworkingConfig.PortForward.PortForwardProtocol",
            "Deployment.ContainerSpec.NetworkingConfig.PortForward.IpFilter",
        ],
    },
    Type {
        name: "Deployment.ContainerSpec.NetworkingConfig.PortForward.IpFilter",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.NetworkingConfig.PortForward.IpFilter {
    mode@1: Deployment.ContainerSpec.NetworkingConfig.PortForward.IpFilter.IpFilterMode
    prefix@2: oneof { IPv4Prefix@1: IPv4Prefix | IPv6Prefix@2: IPv6Prefix }
    law deny_not_supported (Value)
}
"####,
        holds: &[
            "Deployment.ContainerSpec.NetworkingConfig.PortForward.IpFilter.IpFilterMode",
            "IPv4Prefix",
            "IPv6Prefix",
        ],
    },
    Type {
        name: "Deployment.ContainerSpec.NetworkingConfig.PortForward.IpFilter.IpFilterMode",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Deployment.ContainerSpec.NetworkingConfig.PortForward.IpFilter.IpFilterMode { Allow=1, Deny=2 }
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.NetworkingConfig.PortForward.PortForwardProtocol",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Deployment.ContainerSpec.NetworkingConfig.PortForward.PortForwardProtocol { Tcp=1, Udp=2 }
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.Recreate",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Recreate {
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.ContainerSpec.Rollover",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Rollover {
    readiness_signal@1: ?Deployment.ContainerSpec.Rollover.ContainerReadinessSignal
}
"####,
        holds: &["Deployment.ContainerSpec.Rollover.ContainerReadinessSignal"],
    },
    Type {
        name: "Deployment.ContainerSpec.Rollover.ContainerReadinessSignal",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.ContainerSpec.Rollover.ContainerReadinessSignal {
    timeout_seconds@1: ?u32
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.DeploymentDependencies",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.DeploymentDependencies {
    secrets@1: []SecretRef
    plain_values@2: []PlainValueRef
    assets@3: []AssetRef
    // A pinned configuration can still need the stable peer address
    // after the peer was removed from the current projection.
    addresses@4: []Deployment.DeploymentDependencies.DeploymentAddress
    volumes@5: []Deployment.DeploymentDependencies.DeploymentVolume
}
"####,
        holds: &[
            "SecretRef",
            "PlainValueRef",
            "AssetRef",
            "Deployment.DeploymentDependencies.DeploymentAddress",
            "Deployment.DeploymentDependencies.DeploymentVolume",
        ],
    },
    Type {
        name: "Deployment.DeploymentDependencies.DeploymentAddress",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.DeploymentDependencies.DeploymentAddress {
    deployment_id@1: u64
    space_id@2: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.DeploymentDependencies.DeploymentVolume",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.DeploymentDependencies.DeploymentVolume {
    deployment_id@1: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.Scheduling",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.Scheduling {
    running@1: bool
    // Dynamic placement selects an eligible worker at assignment time.
    // Moving a replica creates a new Instance with its own immutable node.
    placement@2: oneof { DedicatedNodesScheduling@1: Deployment.Scheduling.DedicatedNodesScheduling | DynamicScheduling@2: Deployment.Scheduling.DynamicScheduling }
    restart_generation@3: u32
    law placement_kind_fixed (Instance): Changing between dedicated and
        dynamic placement requires a new deployment.
    law restart_moves_by_one (Instance)
    law restart_needs_running (Instance)
}
"####,
        holds: &[
            "Deployment.Scheduling.DedicatedNodesScheduling",
            "Deployment.Scheduling.DynamicScheduling",
        ],
    },
    Type {
        name: "Deployment.Scheduling.DedicatedNodesScheduling",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.Scheduling.DedicatedNodesScheduling {
    nodes@1: []u64
    law exactly_one_node (Value)
    law fixed_after_creation (Instance)
}
"####,
        holds: &[],
    },
    Type {
        name: "Deployment.Scheduling.DynamicScheduling",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Deployment.Scheduling.DynamicScheduling {
}
"####,
        holds: &[],
    },
    Type {
        name: "DeploymentChanges",
        entity: None,
        linked: false,
        split: false,
        text: r####"type DeploymentChanges {
    entries@1: []oneof { InstanceStatusWrapper@1: InstanceStatusWrapper | DeploymentWrapper@2: DeploymentWrapper }
    instances@2: []Instance
}
"####,
        holds: &["InstanceStatusWrapper", "DeploymentWrapper", "Instance"],
    },
    Type {
        name: "DeploymentMetricsChunk",
        entity: Some(24),
        linked: true,
        split: true,
        text: r####"type DeploymentMetricsChunk {
    id@1: u64
    deployment_id@2: u64
    node_id@3: u64
    day@4: u32
    seq@5: u32
    min_time@6: i64
    max_time@7: i64
    row_count@8: u64
    size_bytes@9: u64
    sha256@10: [32]u8
    location@11: ChunkLocation  [redacted partition]
    law deployment_metrics_chunk_time_range (Value)
    law deployment_id_fits_31_bits (Value)
    law deployment_metrics_chunk_file (Entity)
    law unarchived_per_node (Entity): One node has at most 100,000
        DeploymentMetricsChunk without an archive copy.
}
"####,
        holds: &["ChunkLocation"],
    },
    Type {
        name: "DeploymentVersion",
        entity: None,
        linked: false,
        split: false,
        text: r####"type DeploymentVersion {
    deployment_id@1: u64
    version@2: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "DeploymentWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type DeploymentWrapper {
    metadata@1: WriteMetadata
    value@2: Deployment
}
"####,
        holds: &["WriteMetadata", "Deployment"],
    },
    Type {
        name: "DeviceKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A kind of device of a node that a deployment may ask for.
enum DeviceKind { NvidiaGpu=1 }
"####,
        holds: &[],
    },
    Type {
        name: "Discovery",
        entity: None,
        linked: false,
        split: false,
        text: r####"// An external route takes precedence over direct addresses on that listener.
type Discovery {
    routing@1: Routing
}
"####,
        holds: &["Routing"],
    },
    Type {
        name: "DistributorAssignment",
        entity: None,
        linked: false,
        split: false,
        text: r####"type DistributorAssignment {
    id@1: u32
    principal_id@2: u32
    law fixed_principal (Instance)
    law one_per_principal (Entity)
}
"####,
        holds: &[],
    },
    Type {
        name: "DomainAllocation",
        entity: Some(60),
        linked: true,
        split: false,
        text: r####"// A cluster allocation reserves names for one space. It gives no
// user permission to publish them and creates no listener.
type DomainAllocation {
    id@1: u64
    space_id@2: u64
    domains@3: []string
    law nonempty (Value)
    law patterns (Value): Patterns are distinct and sorted. An exact hostname
        matches itself. A leading *. matches one or more complete labels
        before the suffix and excludes the suffix itself.
    law fixed_space (Instance)
    law exclusive (Global): No hostname may match allocations for different
        spaces. A wildcard and any covered exact name or nested wildcard
        overlap. No allocation means no publication.
    law permissions (Access): Creation requires domain_allocation.manage.
        Updates and deletes also require domain_allocation.view. A viewer with
        domain_allocation.view or deployment.manage_ingress in the allocated
        space can see the allocation.
}
"####,
        holds: &[],
    },
    Type {
        name: "DomainAllocationWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type DomainAllocationWrapper {
    metadata@1: WriteMetadata
    value@2: DomainAllocation
}
"####,
        holds: &["WriteMetadata", "DomainAllocation"],
    },
    Type {
        name: "Empty",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A case that carries no additional data.
type Empty {
}
"####,
        holds: &[],
    },
    Type {
        name: "Enrollment",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The common name of the signed request is the lowercase hexadecimal form
// of the proposed node's reported.tls_key_fingerprint, the SHA-256 digest
// of its ECDSA P-256 public key encoded as DER SubjectPublicKeyInfo. The
// node proves its signing key by Node.enrollment_signature, which enters
// the log with the request.
type Enrollment {
    write@2: ProposedWrite
    certificate_request@3: bytes
    cluster_protocol_version@4: u32
}
"####,
        holds: &["ProposedWrite"],
    },
    Type {
        name: "EnrollmentAccepted",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The enrollee verifies control against its installed anchor before dialling.
type EnrollmentAccepted {
    node_id@1: u64
    control@2: ControlSequence
    node_name@3: string
    connectivity@4: ClusterConnectivity
}
"####,
        holds: &["ControlSequence", "ClusterConnectivity"],
    },
    Type {
        name: "Failure",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The reason is stable. Detail is for display and must be safe to disclose.
type Failure {
    reason@1: Failure.Reason
    detail@2: string
}
"####,
        holds: &["Failure.Reason"],
    },
    Type {
        name: "Failure.Reason",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Failure.Reason { Invalid=1, Denied=2, Missing=3, Conflict=4, Expired=5, Unavailable=6, Busy=7, Stale=8 }
"####,
        holds: &[],
    },
    Type {
        name: "FilePermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum FilePermission { ReadWrite=1, ReadOnly=2, ReadExecute=3 }
"####,
        holds: &[],
    },
    Type {
        name: "Follow",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Omit series to follow every commit.
type Follow {
    series@1: ?u32
}
"####,
        holds: &[],
    },
    Type {
        name: "GuardKey",
        entity: Some(51),
        linked: true,
        split: false,
        text: r####"// One version of the symmetric key that seals every wrapped data key. The
// leader and each standby hold every retained version in their local
// stores. The highest established version is current.
type GuardKey {
    id@1: u64
    version@2: u32
    // SHA-256 of "OpenDeploy/guard-key/v1" and the key. A receiver checks
    // the material against it. Absent on a version that RotateGuardKey
    // reserved and the leader has not generated yet.
    commitment@3: ?[32]u8
    law fixed_version (Instance)
    law established_once (Instance)
    law retained (Instance)
    law one_per_version (Entity)
    law next_version (Global): The first version is 1 and is established in
        the founding block. Each later version is one above the highest and is
        created pending. No version is created while another is pending.
    law recovery (Global): The write that establishes a version creates one
        GuardKeyRecovery of it, for the guard recipient of RecoveryPolicy at
        its current version.
    law rotation (Access): A user or an agent with cluster_custody.rotate
        creates the next version through RotateGuardKey. System.ApplyControl
        creates it for a decision after which a leader or standby principal
        holds neither assignment. Only the leader establishes a version, as a
        consequence.
}
"####,
        holds: &[],
    },
    Type {
        name: "GuardKeyRecovery",
        entity: Some(52),
        linked: true,
        split: true,
        text: r####"// The copy of one guard version for one version of one guard wrapping
// recipient. The leader seals one at establishment for the current
// reference, and one more for each later reference of the recovery
// policy. An earlier copy stays until the root removes it.
type GuardKeyRecovery {
    id@1: u64
    guard_key_id@2: u64
    // A guard recipient of the control state and the version of its key
    // that the copy is sealed to.
    recipient@3: WrappingKeyRef
    wrap@4: SealedCopy  [redacted partition]
    law never_updated (Instance)
    law one_per_key (Entity)
    law established_version (Global)
    law binding (Global): The copy authenticates the cluster, the guard
        recipient and its version and the guard version. Verify the recovered
        key against GuardKey.commitment.
    law delete_needs_current_copy (Global): A GuardKeyRecovery cannot be
        deleted while it names the guard recipient of RecoveryPolicy at its
        current version, or while no other copy of the same guard version
        names that reference.
    law copy (Access): Creating a GuardKeyRecovery requires
        System.BootstrapAccess at genesis, System.EstablishGuardKey in the
        establishment of its version, System.RewrapGuardKey or
        Client.RewrapRecovery.
    law retire (Access): Deleting a GuardKeyRecovery requires
        Client.RetireRecoveryCopies.
}
"####,
        holds: &["WrappingKeyRef", "SealedCopy"],
    },
    Type {
        name: "HostStore",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A managed host provides its own storage. A self-hosted cluster uses
// the backup bucket while backup is on. With backup off, HostStore keeps
// assets on the primary and logs and metrics on their producing nodes.
// No chunks are transferred to the primary for storage. An explicit S3Target
// for assets or an enabled archive works independently of backup.
type HostStore {
}
"####,
        holds: &[],
    },
    Type {
        name: "IPv4Address",
        entity: None,
        linked: false,
        split: false,
        text: r####"type IPv4Address {
    octets@1: [4]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "IPv4Prefix",
        entity: None,
        linked: false,
        split: false,
        text: r####"type IPv4Prefix {
    address@1: IPv4Address
    prefix_length@2: u8
    law prefix_length_max (Value)
    law no_host_bits (Value): Every bit of the address beyond prefix_length is
        zero.
}
"####,
        holds: &["IPv4Address"],
    },
    Type {
        name: "IPv6Address",
        entity: None,
        linked: false,
        split: false,
        text: r####"type IPv6Address {
    octets@1: [16]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "IPv6Prefix",
        entity: None,
        linked: false,
        split: false,
        text: r####"type IPv6Prefix {
    address@1: IPv6Address
    prefix_length@2: u8
    law prefix_length_max (Value)
    law no_host_bits (Value): Every bit of the address beyond prefix_length is
        zero.
    law not_ipv4_mapped (Value): The address is not an IPv4-mapped IPv6
        address.
}
"####,
        holds: &["IPv6Address"],
    },
    Type {
        name: "Ingress",
        entity: Some(43),
        linked: true,
        split: false,
        text: r####"// One publication per hostname, independent of deployment versions.
// The targets determine the space. All routes currently name one
// deployment. Retargeting within the same space leaves the publication
// ID and hostname unchanged. The publication survives a restart or
// stop of its deployment. Serving instances supply the backends.
type Ingress {
    id@1: u64
    hostname@2: string
    // Only placement nodes may listen. With no
    // selectors NetProxy listens on all its addresses. A selector with
    // no address prefixes also matches all addresses. Otherwise take
    // the union of matching reported host addresses. With no match the
    // node does not publish this hostname or qualify for its certificate.
    listen@3: []Ingress.IngressListen
    config@4: oneof { TlsPassthroughConfig@1: Ingress.TlsPassthroughConfig | HttpsConfig@2: Ingress.HttpsConfig }
    law hostname_fixed (Instance)
    law space_fixed (Instance): The space derived from the targets cannot
        change.
    law hostname_unique (Entity)
    law local_listener (Global): For dedicated placement a listener may omit
        its node selector or name the placement node. Dynamic placement omits
        the selector and uses the serving assignments. Recheck listener
        conflicts on promotion.
    law certificate_in_reach (Global): The exact version of a pinned
        certificate secret exists in the target space or the default space.
    law existing_targets (Global): Each target deployment exists before the
        write. A write cannot create a deployment and refer to it from an
        Ingress.
    law shared_port_selectors (Global): All Ingress records claiming the same
        host port on a node must select the same address prefixes. Compare the
        combined prefix sets, ignoring order, repeated prefixes across
        selectors and whether the placement node is explicit. No selectors or
        a selector with no prefixes means all addresses. Comparing only the
        addresses that happen to match today is insufficient.
    law view (Access): Viewing an Ingress requires deployment.view on every
        target deployment.
    law manage (Access): Creating, updating or deleting an Ingress requires
        deployment.view and deployment.manage_ingress on every deployment
        named before or after the write.
    law privileged_ports (Access): A TLS passthrough port below 1024 other
        than 443 in the stored or proposed configuration requires
        deployment.use_privileged_ports on its deployment.
    law certificate (Access): Creating or updating an Ingress requires
        secret.view on the certificate secret in the proposed configuration,
        even when its pin is unchanged.
}
"####,
        holds: &[
            "Ingress.IngressListen",
            "Ingress.TlsPassthroughConfig",
            "Ingress.HttpsConfig",
        ],
    },
    Type {
        name: "Ingress.HttpsConfig",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Ingress.HttpsConfig {
    // HTTPS claims ports 443 and 80.
    // One source for the hostname. Defaults to ACME HTTP-01.
    cert_source@1: ?oneof { AcmeCertSource@1: Ingress.HttpsConfig.AcmeCertSource | SecretCertSource@2: Ingress.HttpsConfig.SecretCertSource }
    routes@2: []Ingress.HttpsConfig.HttpsRoute
    law routes_required (Value)
    law distinct_prefixes (Value)
    law single_deployment (Value)
}
"####,
        holds: &[
            "Ingress.HttpsConfig.AcmeCertSource",
            "Ingress.HttpsConfig.SecretCertSource",
            "Ingress.HttpsConfig.HttpsRoute",
        ],
    },
    Type {
        name: "Ingress.HttpsConfig.AcmeCertSource",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Ingress.HttpsConfig.AcmeCertSource {
    challenge@1: Ingress.HttpsConfig.AcmeCertSource.AcmeChallenge
}
"####,
        holds: &["Ingress.HttpsConfig.AcmeCertSource.AcmeChallenge"],
    },
    Type {
        name: "Ingress.HttpsConfig.AcmeCertSource.AcmeChallenge",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Ingress.HttpsConfig.AcmeCertSource.AcmeChallenge { Http01=1, TlsAlpn01=2 }
"####,
        holds: &[],
    },
    Type {
        name: "Ingress.HttpsConfig.HttpsRoute",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Ingress.HttpsConfig.HttpsRoute {
    path_prefix@1: string
    target@2: IngressTarget
    strip_prefix@3: bool
    backend_protocol@4: Ingress.HttpsConfig.HttpsRoute.HttpBackendProtocol
    max_request_body_bytes@5: ?u64
    flush_interval_ms@6: ?u32
    law path_prefix_normal (Value): path_prefix is /, or a clean absolute path
        with no trailing slash, query, fragment, backslash, white space or
        control character.
}
"####,
        holds: &[
            "IngressTarget",
            "Ingress.HttpsConfig.HttpsRoute.HttpBackendProtocol",
        ],
    },
    Type {
        name: "Ingress.HttpsConfig.HttpsRoute.HttpBackendProtocol",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Ingress.HttpsConfig.HttpsRoute.HttpBackendProtocol { H2c=1, Http1=2 }
"####,
        holds: &[],
    },
    Type {
        name: "Ingress.HttpsConfig.SecretCertSource",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Ingress.HttpsConfig.SecretCertSource {
    secret@1: SecretRef
}
"####,
        holds: &["SecretRef"],
    },
    Type {
        name: "Ingress.IngressListen",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Ingress.IngressListen {
    node@1: ?oneof { AnyNode@1: Ingress.IngressListen.AnyNode | SpecificNode@2: Ingress.IngressListen.SpecificNode }
    addresses@2: []oneof { IPv4Prefix@1: IPv4Prefix | IPv6Prefix@2: IPv6Prefix }
    law addresses_distinct (Value): No entry of addresses is there twice.
    law placement_only (Value)
}
"####,
        holds: &[
            "Ingress.IngressListen.AnyNode",
            "Ingress.IngressListen.SpecificNode",
            "IPv4Prefix",
            "IPv6Prefix",
        ],
    },
    Type {
        name: "Ingress.IngressListen.AnyNode",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Ingress.IngressListen.AnyNode {
}
"####,
        holds: &[],
    },
    Type {
        name: "Ingress.IngressListen.SpecificNode",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Ingress.IngressListen.SpecificNode {
    node_id@1: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "Ingress.TlsPassthroughConfig",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Ingress.TlsPassthroughConfig {
    // Defaults to 443.
    host_port@1: ?u32
    target@2: IngressTarget
    law host_port_not_reserved (Value)
}
"####,
        holds: &["IngressTarget"],
    },
    Type {
        name: "IngressTarget",
        entity: None,
        linked: false,
        split: false,
        text: r####"type IngressTarget {
    deployment_id@1: u64
    container_port@2: u32
    law virtual_target (Global)
}
"####,
        holds: &[],
    },
    Type {
        name: "IngressWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type IngressWrapper {
    metadata@1: WriteMetadata
    value@2: Ingress
}
"####,
        holds: &["WriteMetadata", "Ingress"],
    },
    Type {
        name: "Instance",
        entity: Some(2),
        linked: true,
        split: false,
        text: r####"type Instance {
    id@1: u64
    node_id@2: u64
    instance_ordinal@3: u32
    state@4: Instance.InstanceTarget
    // A deployment and one of its versions. A stopped deployment may be
    // deleted while an instance of it has not ended, and the instance keeps
    // naming it: the two global laws below say what holds of this field.
    deployment@5: Instance.DeploymentRef
    // The resource a Pending instance waits for.
    pending_resource@6: ?Instance.PendingResource
    // How a Finalized instance ended.
    ending@7: ?Instance.InstanceEnding
    law pending_states_its_resource (Value): pending_resource is present
        exactly when state is Pending.
    law final_states_its_ending (Value): ending is present exactly when state
        is Finalized.
    law fixed_after_creation (Instance)
    law serving_slot (Entity)
    law deployment_live_at_creation (Global): Creating an Instance requires
        its Deployment to exist and to hold the version that the instance
        names.
    law eligible_host (Global): When creating an assignment or starting a
        Pending instance, use the declared dedicated node or select an
        eligible active worker for dynamic placement. Check node policy,
        listener conflicts and host port claims. Insufficient capacity permits
        only Pending. Reassignment creates a new instance.
    law available_source (Global): On creation and when leaving Pending to
        run, require a source currently available to the deployment space.
        Withdrawal prevents a new start even from a cached artifact. It does
        not prevent draining or termination.
    law deployment_version_resolvable (Global): The version that an Instance
        which is not Finalized names can be read: of its deployment, or of
        that deployment as it was before its deletion.
    law permissions (Access): Viewing an Instance requires deployment.view on
        its Deployment.
}
"####,
        holds: &[
            "Instance.InstanceTarget",
            "Instance.DeploymentRef",
            "Instance.PendingResource",
            "Instance.InstanceEnding",
        ],
    },
    Type {
        name: "Instance.DeploymentRef",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Instance.DeploymentRef {
    deployment_id@1: u64
    version@2: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "Instance.InstanceEnding",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Instance.InstanceEnding { Confirmed=1, NeverPlaced=2, NodeEvicted=3 }
"####,
        holds: &[],
    },
    Type {
        name: "Instance.InstanceTarget",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Instance.InstanceTarget { RunServing=1, Terminate=2, Finalized=3, RunStandby=4, RunDraining=5, Pending=6 }
"####,
        holds: &[],
    },
    Type {
        name: "Instance.PendingResource",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Instance.PendingResource { Memory=1, Cpu=2, NvidiaGpu=3 }
"####,
        holds: &[],
    },
    Type {
        name: "InstanceSession",
        entity: Some(33),
        linked: true,
        split: true,
        text: r####"// A container generates a secret and gives its node the SHA-256 digest.
// The node submits that digest in Cluster.InstanceSession. The instance
// must belong to the node, target RunServing, RunStandby or RunDraining
// and pin a deployment version that names the service account.
//
// The container combines the assigned ID with its secret as "s_<id>.<secret>".
// Sessions expire after 12 hours on the primary clock. An existing session
// remains usable during Terminate and ends at Finalized. Evicting the node
// or deleting the service account ends the session. A historical session does
// not prevent deletion of its service account. No viewer receives the session.
type InstanceSession {
    id@1: u64
    service_account@2: ServiceAccountRef
    instance_id@3: u64
    node_id@4: u64
    secret_hash@5: [32]u8  [redacted partition]
    // Ed25519 write key supplied by the instance and endorsed by its node.
    // Required for new sessions. Older records may lack a key.
    signing_public_key@6: ?[32]u8
    law never_updated (Instance)
    law end_on_upgrade (Instance): Only System.ApplyControl entering
        VerifiedWrites can delete an instance session.
}
"####,
        holds: &["ServiceAccountRef"],
    },
    Type {
        name: "InstanceStatus",
        entity: Some(15),
        linked: true,
        split: true,
        text: r####"type InstanceStatus {
    instance_id@1: u64
    // The time the node observed the status. It orders nothing: a status is
    // a version of the statuses of its instance, and the write states it.
    updated_at@2: i64
    preparer@3: ?InstanceStatus.PreparerStatus  [redacted partition]
    // Tag 6 of RunnerStatus used to carry network_diagnostics, a list of
    // texts no node ever filled.
    runner@4: ?InstanceStatus.RunnerStatus
    law permissions (Access): Viewing an InstanceStatus requires
        deployment.view on the Deployment of its instance.
}
"####,
        holds: &[
            "InstanceStatus.PreparerStatus",
            "InstanceStatus.RunnerStatus",
        ],
    },
    Type {
        name: "InstanceStatus.PreparerStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"type InstanceStatus.PreparerStatus {
    // absent until the image is ready
    artifact@1: ?string
    inputs@2: InstanceStatus.PreparerStatus.InputsStatus
    image@3: ?InstanceStatus.PreparerStatus.ImageStatus
}
"####,
        holds: &[
            "InstanceStatus.PreparerStatus.InputsStatus",
            "InstanceStatus.PreparerStatus.ImageStatus",
        ],
    },
    Type {
        name: "InstanceStatus.PreparerStatus.ImageStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum InstanceStatus.PreparerStatus.ImageStatus { Building=1, Pulling=2, Downloading=3, Ready=4, Failed=5 }
"####,
        holds: &[],
    },
    Type {
        name: "InstanceStatus.PreparerStatus.InputsStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum InstanceStatus.PreparerStatus.InputsStatus { Resolving=1, Ready=2, Failed=3 }
"####,
        holds: &[],
    },
    Type {
        name: "InstanceStatus.RunnerStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"type InstanceStatus.RunnerStatus {
    running_pid@1: ?u32  [redacted partition]
    running_artifact@2: ?string  [redacted partition]
    status@3: InstanceStatus.RunnerStatus.RunningStatus
    number_of_restarts@4: u32
    last_restart_at@5: ?i64
    exit_code@7: ?i32  [redacted partition]
    // Set on a crashed status that the agent caused, by ending the
    // container itself or by failing to start it, and on one the kernel
    // caused by an OOM kill. A container that exited on its own has
    // none: exit_code says how it ended.
    crash_reason@8: ?InstanceStatus.RunnerStatus.CrashReason  [redacted partition]
    // The ids of the devices of the node the run holds, as the capacity
    // of the node states them.
    devices@9: []string  [redacted partition]
    law devices_max (Value)
}
"####,
        holds: &[
            "InstanceStatus.RunnerStatus.RunningStatus",
            "InstanceStatus.RunnerStatus.CrashReason",
        ],
    },
    Type {
        name: "InstanceStatus.RunnerStatus.CrashReason",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum InstanceStatus.RunnerStatus.CrashReason { NetworkRecoveryFailed=1, NetworkPublishFailed=2, ReadinessListenerFailed=3, ReadinessTimedOut=4, StartFailed=5, OomKilled=6, NodeOutOfMemory=7, DeviceUnavailable=8 }
"####,
        holds: &[],
    },
    Type {
        name: "InstanceStatus.RunnerStatus.RunningStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum InstanceStatus.RunnerStatus.RunningStatus { NoDeployment=1, Running=2, Stopped=3, Starting=4, Crashed=5 }
"####,
        holds: &[],
    },
    Type {
        name: "InstanceStatusWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type InstanceStatusWrapper {
    metadata@1: WriteMetadata
    value@2: InstanceStatus
}
"####,
        holds: &["WriteMetadata", "InstanceStatus"],
    },
    Type {
        name: "InstanceWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type InstanceWrapper {
    metadata@1: WriteMetadata
    value@2: Instance
}
"####,
        holds: &["WriteMetadata", "Instance"],
    },
    Type {
        name: "KeyAssertion",
        entity: None,
        linked: false,
        split: false,
        text: r####"type KeyAssertion {
    username@1: string
    // Ed25519 or an uncompressed P-256 point.
    public_key@2: bytes
    signature@3: bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "KeyChallenge",
        entity: None,
        linked: false,
        split: false,
        text: r####"// An ephemeral challenge scoped to a connection and operation.
type KeyChallenge {
    tenant@1: [32]u8
    challenge@2: [32]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "KeyMaterialStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"type KeyMaterialStatus {
    // The guard versions this principal holds in its local store.
    guard_keys@1: []u64
    // Standard custody. Each ID names an established key held locally.
    private_keys@2: []u64
    // The leader and each standby need the leader share of every
    // live TDH2a pair. A custodian share requires an entitlement.
    leader_shares@3: []u64
    custodian_shares@4: []u64
    law sorted_unique (Value): Each list holds its IDs in strictly increasing
        order.
}
"####,
        holds: &[],
    },
    Type {
        name: "KeyRequest",
        entity: None,
        linked: false,
        split: false,
        text: r####"// What a principal asks a holder of key material for. The receiver makes
// a fresh X-Wing key pair for each request and signs SHA-256 of
// "OpenDeploy/key-request/v2", the cluster ID and this record with a
// signature of zeros. The key is the Ed25519 key of the principal. A sender checks the signature
// against the principal in its own verified control state, that the request
// names the control head it holds, and that the appointment gives the
// principal the material. Authority is checked on receipt and again before
// completion. A request under another head is refused as stale, and the
// receiver signs a new one.
type KeyRequest {
    // The control head as the receiver holds it.
    control_head@1: [32]u8
    principal_id@2: u32
    // ScopeShare is the key or share of an entitled custodian, under the
    // entitlement it names. The others are for a standby: a version of the
    // guard key, the leader share of a live pair, and what the leader and
    // the standbys hold of a key of the leader scope, which is the private
    // key under Standard and the custodian share of its pair under TDH2a.
    material@3: oneof { ScopeShare@1: KeyRequest.ScopeShare | GuardKeyId@2: u64 | CustodianPairId@3: u64 | LeaderScopeKey@4: KeyRequest.LeaderScopeKey }
    // The appointment of a standby, for every material but a ScopeShare.
    standby_assignment_id@4: ?u32
    recipient@5: bytes
    signature@6: [64]u8
    law appointment (Value)
    law authority (Value): The request names the current control head. The
        appointment it names is live and belongs to principal_id: an
        entitlement that covers the scope of the key of a ScopeShare, or the
        StandbyAssignment for any other material. A ScopeShare for a space
        requires that space to be live. The signature verifies under the
        Ed25519 key of that principal.
}
"####,
        holds: &["KeyRequest.ScopeShare", "KeyRequest.LeaderScopeKey"],
    },
    Type {
        name: "KeyRequest.LeaderScopeKey",
        entity: None,
        linked: false,
        split: false,
        text: r####"type KeyRequest.LeaderScopeKey {
    key_id@1: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "KeyRequest.ScopeShare",
        entity: None,
        linked: false,
        split: false,
        text: r####"type KeyRequest.ScopeShare {
    entitlement_id@1: u32
    key_id@2: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "KeyTransfer",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The material of one request, sealed to its one-time key and bound to
// the digest of the request. A principal that sends names itself and signs
// SHA-256 of "OpenDeploy/key-transfer/v2" and this record without its
// signature, with its Ed25519 key. A holder of a recovery key has no
// signature: the receiver checks the material against its public key,
// point or commitment.
type KeyTransfer {
    request_hash@1: [32]u8
    sender@2: ?u32
    encapsulation@3: bytes
    ciphertext@4: bytes
    signature@5: ?[64]u8
    law signed_sender (Value)
}
"####,
        holds: &[],
    },
    Type {
        name: "KeyWork",
        entity: None,
        linked: false,
        split: false,
        text: r####"// One item of pending work of the key reconciler: what the control state
// and the retained keys call for and the reported holdings and the stored
// copies do not show yet. It is derived at the block of the answer and
// held nowhere as state. A principal inventory can prompt work. It cannot
// authorise it.
type KeyWork {
    kind@1: KeyWork.KeyWorkKind
    // The principal that lacks the material, for Acquire and
    // ProvisionStandby. For a recovery copy this names the first eligible
    // source by principal ID. The leader may use another eligible holder.
    principal_id@2: ?u32
    // A pair names its leader share.
    material@3: oneof { CustodialKeyId@1: u64 | GuardKeyId@2: u64 | CustodianPairId@3: u64 }
}
"####,
        holds: &["KeyWork.KeyWorkKind"],
    },
    Type {
        name: "KeyWork.KeyWorkKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum KeyWork.KeyWorkKind { Acquire=1, ProvisionStandby=2, RewrapCustody=3, RewrapGuard=4, NeedsOperator=5 }
"####,
        holds: &[],
    },
    Type {
        name: "LawIdentity",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The identity of a law as numbers. n is the tag of a written law, the tag
// of the field for an exists law, and 0 for a key or a transitions law.
type LawIdentity {
    module@1: u32
    level@2: LawLevel
    owner@3: LawOwnerKind
    owner_n@4: u32
    kind@5: LawKind
    n@6: u32
}
"####,
        holds: &["LawLevel", "LawOwnerKind", "LawKind"],
    },
    Type {
        name: "LawKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum LawKind { Written=1, Key=2, Exists=3, Transitions=4 }
"####,
        holds: &[],
    },
    Type {
        name: "LawLevel",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum LawLevel { Value=1, Instance=2, Entity=3, Global=4 }
"####,
        holds: &[],
    },
    Type {
        name: "LawOwnerKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The kind of what declares a law: the letter of its tag.
enum LawOwnerKind { Root=1, Child=2, Mat=3, Scalar=4, Enum=5, Group=6 }
"####,
        holds: &[],
    },
    Type {
        name: "LawViolations",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A complete report lists violations for each mutation in write order.
// A truncated report may omit violations or mutation positions.
type LawViolations {
    mutations@1: []LawViolations.MutationViolations
    truncated@2: bool
}
"####,
        holds: &["LawViolations.MutationViolations"],
    },
    Type {
        name: "LawViolations.MutationViolations",
        entity: None,
        linked: false,
        split: false,
        text: r####"type LawViolations.MutationViolations {
    violations@1: []Violation
}
"####,
        holds: &["Violation"],
    },
    Type {
        name: "LeaderAndStandbys",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The leader and the standbys as one holder, by role. They hold the keys
// of the leader scope, every guard version and the leader share of every
// live pair. No entitlement states it.
type LeaderAndStandbys {
}
"####,
        holds: &[],
    },
    Type {
        name: "LeaderAssignment",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The principal that leads the cluster. Its version is the leadership
// epoch.
type LeaderAssignment {
    principal_id@1: u32
    // The last block of the preceding leadership epoch, with its final
    // write and both branch heads. The first epoch has none.
    resume_from@2: ?BlockReference
    law first_epoch (Instance)
    law later_epoch (Instance)
    law update_needs_leader_change (Global): Updating LeaderAssignment
        requires a change of leader: the update names another principal, or
        the same decision updates the principal it names.
    law leader_rekey_needs_update (Global): Replacing the signing key of the
        principal that LeaderAssignment names requires an update of
        LeaderAssignment in the same decision.
}
"####,
        holds: &["BlockReference"],
    },
    Type {
        name: "ListDescriptor",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The descriptor at a list path counts its elements. A deployment's
// versions use tag 2 and its instances use tag 3. A version leaf adds
// the version number to the list path.
type ListDescriptor {
    count@1: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "ListenAddress",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The address and port a listener binds on the machine of the primary.
// AnyAddress: every address of either family that the machine has. An
// IPv4Address of 0.0.0.0 is every IPv4 address, and an IPv6Address of :: is
// every IPv6 address. Any other address is that address alone. A write that
// states an address the machine cannot bind is refused (SettingsListeners).
type ListenAddress {
    address@1: oneof { AnyAddress@1: ListenAddress.AnyAddress | IPv4Address@2: IPv4Address | IPv6Address@3: IPv6Address }
    port@2: u32
    law not_ipv4_mapped (Value): An IPv6Address is not an IPv4-mapped address
        (::ffff:0:0/96).
    law not_link_local (Value): An IPv6Address is not a link-local address
        (fe80::/10).
}
"####,
        holds: &["ListenAddress.AnyAddress", "IPv4Address", "IPv6Address"],
    },
    Type {
        name: "ListenAddress.AnyAddress",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ListenAddress.AnyAddress {
}
"####,
        holds: &[],
    },
    Type {
        name: "LogChunk",
        entity: Some(23),
        linked: true,
        split: true,
        text: r####"type LogChunk {
    id@1: u64
    deployment_id@2: u64
    node_id@3: u64
    day@4: u32
    level@5: u32
    seq@6: i64
    min_time@7: i64
    max_time@8: i64
    row_count@9: u64
    size_bytes@10: u64
    sha256@11: [32]u8
    location@12: ChunkLocation  [redacted partition]
    law log_chunk_time_range (Value)
    law level_range (Value)
    law deployment_id_fits_31_bits (Value)
    law log_chunk_file (Entity)
    law unarchived_per_node (Entity): One node has at most 100,000 LogChunk
        without an archive copy.
}
"####,
        holds: &["ChunkLocation"],
    },
    Type {
        name: "LogQuery",
        entity: None,
        linked: false,
        split: false,
        text: r####"type LogQuery {
    scope@1: WorkloadFilter
    time@2: TimeRange
    filters@3: []LogQuery.Filter
    limit@4: u32
    histogram_buckets@5: u32
    include_raw@6: bool
    newest_first@7: bool
    // Absent for callers that require an ordinary Result.
    accept_compression@8: ?Compression
}
"####,
        holds: &[
            "WorkloadFilter",
            "TimeRange",
            "LogQuery.Filter",
            "Compression",
        ],
    },
    Type {
        name: "LogQuery.Filter",
        entity: None,
        linked: false,
        split: false,
        text: r####"type LogQuery.Filter {
    field@1: string
    operator@2: string
    values@3: []string
    text@4: bool
}
"####,
        holds: &[],
    },
    Type {
        name: "LogResults",
        entity: None,
        linked: false,
        split: false,
        text: r####"type LogResults {
    records@1: []LogResults.LogRecord
    stats@2: LogResults.Stats
    histogram@3: ?LogResults.Histogram
    fields@4: []LogResults.FieldStats
    warnings@5: []string
}
"####,
        holds: &[
            "LogResults.LogRecord",
            "LogResults.Stats",
            "LogResults.Histogram",
            "LogResults.FieldStats",
        ],
    },
    Type {
        name: "LogResults.FieldStats",
        entity: None,
        linked: false,
        split: false,
        text: r####"type LogResults.FieldStats {
    name@1: string
    coverage@2: f64
    distinct@3: u64
    top@4: map<string, u64>
    other@5: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "LogResults.Histogram",
        entity: None,
        linked: false,
        split: false,
        text: r####"type LogResults.Histogram {
    start@1: i64
    bucket_ms@2: u64
    counts_by_level@3: map<string, []u64>
}
"####,
        holds: &[],
    },
    Type {
        name: "LogResults.LogRecord",
        entity: None,
        linked: false,
        split: false,
        text: r####"type LogResults.LogRecord {
    time@1: i64
    level@2: string
    message@3: string
    fields@4: map<string, string>
    raw@5: ?bytes
    version@6: u32
    stream@7: i32
    ordinal@8: u32
    run@9: u32
    node_id@10: u64
    seq@11: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "LogResults.Stats",
        entity: None,
        linked: false,
        split: false,
        text: r####"type LogResults.Stats {
    start@1: i64
    end@2: i64
    scanned@3: u64
    matched@4: u64
    sampled@5: u64
    truncated@6: bool
    took_ms@7: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "LoginMethods",
        entity: None,
        linked: false,
        split: false,
        text: r####"type LoginMethods {
    passkey_enabled@1: bool
    local_ca_available@3: bool
    admin@4: ?AdminContext
}
"####,
        holds: &["AdminContext"],
    },
    Type {
        name: "Malformed",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Malformed {
    reason@1: Malformed.MalformedReason
    at@2: []MutationPaths
}
"####,
        holds: &["Malformed.MalformedReason", "MutationPaths"],
    },
    Type {
        name: "Malformed.MalformedReason",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Malformed.MalformedReason { OperationUnknown=1, NoMutations=2, Header=3, Body=4, EntityTwice=5, ValueType=6, TooManyMutations=7 }
"####,
        holds: &[],
    },
    Type {
        name: "MemberEndpoint",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MemberEndpoint {
    address@1: string
    principal_id@2: ?u32
}
"####,
        holds: &[],
    },
    Type {
        name: "MetricResults",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MetricResults {
    data@1: oneof { Latest@1: MetricResults.Latest | Range@2: MetricResults.Range }
    warnings@2: []string
}
"####,
        holds: &["MetricResults.Latest", "MetricResults.Range"],
    },
    Type {
        name: "MetricResults.Latest",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MetricResults.Latest {
    samples@1: []MetricResults.Latest.Sample
    volumes@2: []MetricResults.Latest.Volume
}
"####,
        holds: &["MetricResults.Latest.Sample", "MetricResults.Latest.Volume"],
    },
    Type {
        name: "MetricResults.Latest.Sample",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MetricResults.Latest.Sample {
    source@1: MetricSource
    time@2: i64
    terminal@3: bool
    counters@4: map<string, i64>
    gauges@5: map<string, f64>
    rates_per_second@6: map<string, f64>
}
"####,
        holds: &["MetricSource"],
    },
    Type {
        name: "MetricResults.Latest.Volume",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MetricResults.Latest.Volume {
    deployment_id@1: u64
    node_id@2: u64
    time@3: i64
    size_bytes@4: u64
    inodes@5: u64
    walk_ms@6: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "MetricResults.Range",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MetricResults.Range {
    start@1: i64
    step_ms@2: u64
    buckets@3: u32
    series@4: []MetricResults.Range.Series
    scanned_rows@5: u64
    took_ms@6: u32
}
"####,
        holds: &["MetricResults.Range.Series"],
    },
    Type {
        name: "MetricResults.Range.Series",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MetricResults.Range.Series {
    source@1: MetricSource
    field@2: string
    kind@3: i32
    values@4: []?f64
}
"####,
        holds: &["MetricSource"],
    },
    Type {
        name: "MetricSource",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MetricSource {
    node_id@1: u64
    instance@2: ?MetricSource.Instance
}
"####,
        holds: &["MetricSource.Instance"],
    },
    Type {
        name: "MetricSource.Instance",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MetricSource.Instance {
    deployment@1: DeploymentVersion
    id@2: u64
    ordinal@3: u32
    run@4: u32
}
"####,
        holds: &["DeploymentVersion"],
    },
    Type {
        name: "MetricsQuery",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MetricsQuery {
    scope@1: oneof { WorkloadFilter@1: WorkloadFilter | Nodes@2: MetricsQuery.Nodes }
    mode@2: oneof { Latest@1: MetricsQuery.Latest | Range@2: MetricsQuery.Range }
    fields@3: []string
}
"####,
        holds: &[
            "WorkloadFilter",
            "MetricsQuery.Nodes",
            "MetricsQuery.Latest",
            "MetricsQuery.Range",
        ],
    },
    Type {
        name: "MetricsQuery.Latest",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MetricsQuery.Latest {
}
"####,
        holds: &[],
    },
    Type {
        name: "MetricsQuery.Nodes",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MetricsQuery.Nodes {
    node_id@1: ?u64
}
"####,
        holds: &[],
    },
    Type {
        name: "MetricsQuery.Range",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MetricsQuery.Range {
    time@1: TimeRange
    step_ms@2: u64
}
"####,
        holds: &["TimeRange"],
    },
    Type {
        name: "MintOffer",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Sign SHA-256 over the UTF-8 domain OpenDeploy/custody-mint/v2
// followed by the canonical MintTerms in tag order. The signer is the
// principal that terms.leader names, with its Ed25519 key at the
// leadership epoch stated.
type MintOffer {
    terms@1: MintOffer.MintTerms
    signature@2: [64]u8
}
"####,
        holds: &["MintOffer.MintTerms"],
    },
    Type {
        name: "MintOffer.MintTerms",
        entity: None,
        linked: false,
        split: false,
        text: r####"type MintOffer.MintTerms {
    cluster@1: [32]u8
    leader@2: u32
    // The version of LeaderAssignment at the offer.
    leadership_epoch@3: u32
    holder@4: oneof { CustodyEntitlementId@1: u32 | LeaderAndStandbys@2: LeaderAndStandbys }
    suite@5: CustodySuite
    key_id@6: u64
    scope@7: CustodyScopeId
    key_epoch@8: u64
    // The custody recipient of RecoveryPolicy at the mint.
    recovery_recipient@9: WrappingKeyRef
    // SHA-256 of the public key of that recipient.
    recovery_key_hash@10: [32]u8
    leader_point@11: ?[32]u8
    // Fresh random challenge for this single reservation.
    attempt@12: [32]u8
}
"####,
        holds: &[
            "LeaderAndStandbys",
            "CustodySuite",
            "CustodyScopeId",
            "WrappingKeyRef",
        ],
    },
    Type {
        name: "MutationBody",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The complete entity at this stage of the write, absent on delete.
// Proposals encode this record directly. Blocks use EncodedMutation.
// Redacted delivery uses wire.CoreMutation.
type MutationBody {
    payload@1: ?bytes
    law complete_pair (Value): A present payload must contain either the
        complete unsplit record or both partitions of a split record, as
        determined by the entity type. Preserve empty partitions.
}
"####,
        holds: &[],
    },
    Type {
        name: "MutationHeader",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Proposed and stored mutations share this header structure. For a
// leader-allocated create or clone, entity_id is zero in the proposal
// and the assigned ID in the block. Only a clone names an original in source_id.
type MutationHeader {
    // Global entity tag.
    entity_type@1: u32
    kind@2: MutationKind
    entity_id@3: u64
    // Create and Clone start at 1. Update and Delete add 1.
    version@4: u32
    source_id@5: u64
    law clone_kind_has_source_set (Value)
}
"####,
        holds: &["MutationKind"],
    },
    Type {
        name: "MutationKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum MutationKind { Create=1, Update=2, Delete=3, Clone=4 }
"####,
        holds: &[],
    },
    Type {
        name: "MutationPaths",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A mutation of the write by its position, and paths into its entity.
type MutationPaths {
    mutation@1: u32
    paths@2: []Path
}
"####,
        holds: &["Path"],
    },
    Type {
        name: "NetworkPolicy",
        entity: Some(7),
        linked: true,
        split: false,
        text: r####"type NetworkPolicy {
    id@1: u64
    action@2: NetworkPolicy.NetworkPolicyAction
    source@3: NetworkPolicy.NetworkPolicyPeer
    destination@4: NetworkPolicy.NetworkPolicyPeer
    ports@5: []NetworkPolicy.NetPortMatch
    space_id@6: u64
    law destination_scope (Instance)
    law local_destination (Global): The destination is the owning space or a
        deployment in it. The source is external. An absent or deleted source
        matches nothing. A policy never changes the source declaration.
    law connectivity (Global): The current union of matching policies permits
        only declared paths. Empty ports covers all ports. Withdrawing the
        last match removes permission for new connections on every pinned
        version. No source mutation is required.
    law peers_in_different_spaces (Global): For a live source the space of the
        source differs from the space of the destination, where the space of a
        deployment peer is the space of its deployment.
    law permissions (Access): Viewing a NetworkPolicy requires
        network_policy.view. Creating one requires network_policy.manage.
        Updating or deleting one requires both. All checks use the destination
        space.
}
"####,
        holds: &[
            "NetworkPolicy.NetworkPolicyAction",
            "NetworkPolicy.NetworkPolicyPeer",
            "NetworkPolicy.NetPortMatch",
        ],
    },
    Type {
        name: "NetworkPolicy.NetPortMatch",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NetworkPolicy.NetPortMatch {
    protocol@1: NetworkPolicy.NetPortMatch.NetProtocol
    range@2: NetworkPolicy.NetPortMatch.PortRange
}
"####,
        holds: &[
            "NetworkPolicy.NetPortMatch.NetProtocol",
            "NetworkPolicy.NetPortMatch.PortRange",
        ],
    },
    Type {
        name: "NetworkPolicy.NetPortMatch.NetProtocol",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NetworkPolicy.NetPortMatch.NetProtocol { Tcp=1, Udp=2 }
"####,
        holds: &[],
    },
    Type {
        name: "NetworkPolicy.NetPortMatch.PortRange",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NetworkPolicy.NetPortMatch.PortRange {
    start@1: u32
    end@2: u32
    law ordered (Value)
}
"####,
        holds: &[],
    },
    Type {
        name: "NetworkPolicy.NetworkPolicyAction",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NetworkPolicy.NetworkPolicyAction { Allow=1 }
"####,
        holds: &[],
    },
    Type {
        name: "NetworkPolicy.NetworkPolicyPeer",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NetworkPolicy.NetworkPolicyPeer {
    target@1: oneof { SpacePeer@1: NetworkPolicy.NetworkPolicyPeer.SpacePeer | DeploymentPeer@2: NetworkPolicy.NetworkPolicyPeer.DeploymentPeer }
}
"####,
        holds: &[
            "NetworkPolicy.NetworkPolicyPeer.SpacePeer",
            "NetworkPolicy.NetworkPolicyPeer.DeploymentPeer",
        ],
    },
    Type {
        name: "NetworkPolicy.NetworkPolicyPeer.DeploymentPeer",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NetworkPolicy.NetworkPolicyPeer.DeploymentPeer {
    deployment_id@1: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "NetworkPolicy.NetworkPolicyPeer.SpacePeer",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NetworkPolicy.NetworkPolicyPeer.SpacePeer {
    space_id@1: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "NetworkPolicyWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NetworkPolicyWrapper {
    metadata@1: WriteMetadata
    value@2: NetworkPolicy
}
"####,
        holds: &["WriteMetadata", "NetworkPolicy"],
    },
    Type {
        name: "NixStoreGeneration",
        entity: Some(19),
        linked: true,
        split: false,
        text: r####"// One record per repository. Its entity version is the desired generation.
// Each accepted reset advances the version even when the body is unchanged.
// A worker that reconnects can reconcile directly to the latest generation.
type NixStoreGeneration {
    id@1: u64
    repo@2: string
    law repo_max_length (Value)
    law never_deleted (Instance)
    law fixed_after_creation (Instance)
    law nix_store_generation_repo (Entity)
    law permissions (Access): Viewing a NixStoreGeneration requires
        cluster.view. Only ResetNixStore creates or advances a generation. It
        requires cluster.configure.
}
"####,
        holds: &[],
    },
    Type {
        name: "NixStoreGenerationWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NixStoreGenerationWrapper {
    metadata@1: WriteMetadata
    value@2: NixStoreGeneration
}
"####,
        holds: &["WriteMetadata", "NixStoreGeneration"],
    },
    Type {
        name: "Node",
        entity: Some(3),
        linked: true,
        split: true,
        text: r####"// A worker joins by enrolment. The founding decision can admit the
// initial worker. Leadership and custody require no worker record.
//
// - The request is a write of the operation of enrolment requests,
// authored by the node invite whose link the machine followed. It states
// the node whole, in the status EnrollmentRequested.
// - The machine holds separate signing, TLS and WireGuard keys. A
// control decision can rotate shared keys. reported.tls_key_fingerprint
// is the SHA-256 digest of the TLS public key
// in DER SubjectPublicKeyInfo and serves to recognise a connection.
// - enrollment_signature is by signing_key over the SHA-256 of
// OpenDeploy/node-enrolment/v1, the cluster ID, the big-endian u64 ID of
// the invite, the canonical signing_key, the TLS key fingerprint and the
// WireGuard public key. The operator compares the fingerprint of the
// signing key, so one comparison vouches for all three keys.
// - A user accepts a request, which names the node, states the time it was
// enrolled and makes it a member, or rejects it, which leaves it
// EnrollmentCancelled for good. Each is an update of the node through the
// one write.
// - Health and connectivity are observations. Losing contact does not
// change membership, placement eligibility or draining status.
// - reported holds the machine's own facts. The worker preserves facts
// it cannot read. Usage belongs in metrics, release, proxy and profile outcomes
// in reported.NodeReportedStatus and connectivity in
// reported.NodeObservedStatus.
// - A device is listed once, by its kind and the stable id its vendor gives
// it, so an index that changes after a restart is no change. The count of
// a kind is the number of its devices.
// - The installer reads architecture and capacity for worker enrolment.
// A control-only member has no worker capacity requirement.
// - capabilities is what the node is equipped to run, and is fixed when
// the node is admitted. containers makes the node a worker: workloads are
// placed on it, and it runs the container runtime and the proxy. A
// control-only member has no capability. The control state names the
// principals of the leader and the standbys, which run the secret guard.
// - A member is bound to the principal with the same signing key.
// The binding is derived from current state. Appointments and grants
// do not rewrite a member unless its keys or membership change.
// Enrolment grants no control role and no custody.
// - release pins the release a member runs, whatever its capabilities: the
// Rust agent and its Go reconciler, which the node installs together and
// restarts into. A member with no release runs what it was installed
// with. release.time is when the write stated the release.
// - reported.release names the running Rust binary. external_time is when
// an installer that ran on the machine put that binary there. The node
// states it while it runs that install, and states none once it runs a
// release it installed from the state.
// - A node installs the stated release once release.time is greater than
// reported.release.external_time. Until then it keeps the external install
// and reconciles everything else.
// - capabilities.containers.proxy is the release whose reconciler binary
// supplies the proxy container image. A change of it restarts the proxy
// and leaves the agent, and a change of release leaves the proxy running.
// With none, the node runs the proxy of the release it runs. Enrollment
// requests state no release and no proxy.
// - profile is the configuration the node applies to its machine: a shared
// NodeProfile the node references by id and version, or one stated inline.
// An inline profile has the shape of a NodeProfile without the id and the
// name. A write that updates a shared profile updates every node that
// references it, so the version of a node covers its profile. With none,
// the node configures nothing beyond itself. A member applies its profile
// whatever its capabilities.
// - Whether the node runs the release and the proxy and applied the
// profile is in its reported status, which names the version of this
// entity it is of.
type Node {
    id@1: u64
    status@2: Node.NodeLifecycleStatus
    operator@3: Node.NodeOperator
    reported@4: Node.NodeReported
    // the invite whose link the request of the node followed
    invite@5: ?u64
    // The agent and the reconciler of one release. The two hashes pin its
    // binaries of the architecture of the node.
    release@6: ?Node.NodeRelease
    profile@7: ?oneof { NodeProfileReference@1: Node.NodeProfileReference | InlineNodeProfile@2: Node.InlineNodeProfile }
    // Public key for node-authored events and mint offers. A verifier
    // uses the key from the accepted node history. Certificate renewal
    // preserves it.
    signing_key@8: NodeSigningKey
    capabilities@9: Node.NodeCapabilities
    // Present on a node that followed an invite, and fixed from its request.
    enrollment_signature@10: ?[64]u8
    law id_range (Value): A node ID must fit in the low 63 bits of its
        unsigned integer.
    law enrollment_signed (Value)
    law enrollment_is_worker (Value)
    law control_only (Value)
    law host_addresses_max (Value)
    law one_reconciler_of_a_release (Value)
    law capabilities_fixed (Instance)
    law release_needs_current_time (Instance): Stating a new value of release
        requires release.time to be within 300000 milliseconds of the time of
        the block that holds the write.
    law signing_identity (Instance): signing_key,
        reported.tls_key_fingerprint, reported.wg_public_key, invite and
        enrollment_signature are fixed. System.ApplyControl may update the
        signing or transport key of a bound member or replace all keys on
        leader replacement.
    law profile_from_entity_write (Instance): Changing profile requires a
        Client.EntityWrites write. A report of the node and a write of the
        leader keep the profile. A member has the full body of each version of
        its own node and refuses a profile that changed in another write.
    law node_name (Entity)
    law tls_key (Entity): No two nodes state the same
        reported.tls_key_fingerprint. An evicted node’s pin cannot
        authenticate a principal with a current leadership, standby,
        distributor or custody role.
    law member_wg_public_key (Entity): No two nodes whose status is
        MemberActive or MemberDraining report the same wg_public_key.
    law one_node_per_principal (Entity): Active and draining members have
        distinct signing keys.
    law control_member_active (Global): A leader or standby that also has a
        member node keeps that node active.
    law profile_reference_current (Global): Every Node that references a
        NodeProfile states the current version of that profile.
    law enrollment_proof (Global): enrollment_signature verifies under
        signing_key for this cluster, invite, signing_key,
        reported.tls_key_fingerprint and reported.wg_public_key. The writer,
        every verifier and the client that accepts the request check it.
    law membership (Global): Every MemberActive Node with no capability is
        bound to a principal that the LeaderAssignment or a StandbyAssignment
        names. Its admission creates no worker, grant or entitlement.
    law node_identity (Global): A member is bound to its principal by signing
        key. Any transport pin on the principal must match the TLS key of the
        member.
    law eviction_needs_no_appointment (Global): A Node cannot become
        MemberEvicted while the principal bound to it holds the
        LeaderAssignment, a StandbyAssignment, a DistributorAssignment or a
        CustodyEntitlement.
    law permissions (Access): Viewing the Node requires node.view or effective
        deployment.view in a space eligible to run there, including on an
        exact deployment. An update also requires visibility. A worker
        dependency alone supplies only the required connectivity facts.
    law changes (Access): Admitting and evicting a control-only node requires
        System.ApplyControl. For ordinary worker writes accepting or rejecting
        an enrolment request requires node.enrol. Evicting a worker requires
        node.evict. Any other update requires node.update. Changing its
        release or the proxy of its containers capability also requires
        node.upgrade. Changing its profile also requires cluster.configure.
}
"####,
        holds: &[
            "Node.NodeLifecycleStatus",
            "Node.NodeOperator",
            "Node.NodeReported",
            "Node.NodeRelease",
            "Node.NodeProfileReference",
            "Node.InlineNodeProfile",
            "NodeSigningKey",
            "Node.NodeCapabilities",
        ],
    },
    Type {
        name: "Node.InlineNodeProfile",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Node.InlineNodeProfile {
    ssh@3: ?NodeProfile.SshServer  [redacted partition]
    sudo@4: ?NodeProfile.Sudo  [redacted partition]
}
"####,
        holds: &["NodeProfile.SshServer", "NodeProfile.Sudo"],
    },
    Type {
        name: "Node.NodeCapabilities",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Node.NodeCapabilities {
    // The node runs containers and the proxy that serves them.
    containers@1: ?Node.NodeCapabilities.ContainerCapability
}
"####,
        holds: &["Node.NodeCapabilities.ContainerCapability"],
    },
    Type {
        name: "Node.NodeCapabilities.ContainerCapability",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Node.NodeCapabilities.ContainerCapability {
    proxy@1: ?Node.NodeCapabilities.ContainerCapability.ProxyRelease
}
"####,
        holds: &["Node.NodeCapabilities.ContainerCapability.ProxyRelease"],
    },
    Type {
        name: "Node.NodeCapabilities.ContainerCapability.ProxyRelease",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Node.NodeCapabilities.ContainerCapability.ProxyRelease {
    version@1: string
    // of the reconciler binary of that release, of the
    // architecture of the node
    sha256@2: [32]u8
    law release_version (Value): version starts with an ASCII letter or digit
        and holds ASCII letters, digits, '+', '-', '.' and '_' alone.
}
"####,
        holds: &[],
    },
    Type {
        name: "Node.NodeLifecycleStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Node.NodeLifecycleStatus { EnrollmentRequested=1, EnrollmentCancelled=2, MemberActive=3, MemberDraining=4, MemberEvicted=5 }
"####,
        holds: &[],
    },
    Type {
        name: "Node.NodeOperator",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Node.NodeOperator {
    name@1: string
    enrolled_time@2: ?i64
}
"####,
        holds: &[],
    },
    Type {
        name: "Node.NodeProfileReference",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Node.NodeProfileReference {
    profile_id@1: u64
    // the version of the profile, which is its current version
    version@2: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "Node.NodeRelease",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Node.NodeRelease {
    version@1: string
    agent_sha256@2: [32]u8
    reconciler_sha256@3: [32]u8
    // when the write stated this release, in milliseconds, by the
    // clock of its author
    time@4: i64
    law release_version (Value): version starts with an ASCII letter or digit
        and holds ASCII letters, digits, '+', '-', '.' and '_' alone.
}
"####,
        holds: &[],
    },
    Type {
        name: "Node.NodeReported",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Node.NodeReported {
    tls_key_fingerprint@1: [32]u8
    underlay_address@2: oneof { IPv4Address@1: IPv4Address | IPv6Address@2: IPv6Address }
    wg_public_key@3: [32]u8
    host_addresses@4: []oneof { IPv4Address@1: IPv4Address | IPv6Address@2: IPv6Address }
    architecture@5: ?Node.NodeReported.CpuArchitecture
    capacity@6: ?Node.NodeReported.NodeCapacity
    // the release of the agent that runs
    release@7: ?Node.NodeReported.RunningRelease
}
"####,
        holds: &[
            "IPv4Address",
            "IPv6Address",
            "Node.NodeReported.CpuArchitecture",
            "Node.NodeReported.NodeCapacity",
            "Node.NodeReported.RunningRelease",
        ],
    },
    Type {
        name: "Node.NodeReported.CpuArchitecture",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Node.NodeReported.CpuArchitecture { Amd64=1, Arm64=2 }
"####,
        holds: &[],
    },
    Type {
        name: "Node.NodeReported.NodeCapacity",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Node.NodeReported.NodeCapacity {
    // the logical CPUs online
    cpu_count@1: u32
    // MemTotal of /proc/meminfo
    memory_bytes@2: u64
    // the size of the filesystem that holds the data directory
    disk_bytes@3: u64
    devices@4: []Node.NodeReported.NodeCapacity.NodeDevice
    law devices_sorted_unique (Value): devices are in ascending order of kind
        and then id, and no kind and id are there twice.
    law devices_max (Value)
}
"####,
        holds: &["Node.NodeReported.NodeCapacity.NodeDevice"],
    },
    Type {
        name: "Node.NodeReported.NodeCapacity.NodeDevice",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Node.NodeReported.NodeCapacity.NodeDevice {
    kind@1: DeviceKind
    // the UUID of an NVIDIA GPU
    id@2: string
    model@3: string
    // absent when the node cannot read it
    memory_bytes@4: ?u64
}
"####,
        holds: &["DeviceKind"],
    },
    Type {
        name: "Node.NodeReported.RunningRelease",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Node.NodeReported.RunningRelease {
    version@1: string
    // of the binary that runs
    sha256@2: [32]u8
    // when an installer that ran on the machine installed this
    // binary, in milliseconds; absent on a release the node
    // installed from the state
    external_time@3: ?i64
}
"####,
        holds: &[],
    },
    Type {
        name: "NodeAccessPolicy",
        entity: Some(22),
        linked: true,
        split: false,
        text: r####"// A space may run deployments on a worker when at least one enabled
// policy allows it and no enabled policy denies it. Placement checks
// and viewer projections apply the same rule.
type NodeAccessPolicy {
    id@1: u64
    name@2: string
    disabled@3: bool
    builtin@4: NodeAccessPolicy.NodeAccessBuiltin
    nodes@5: oneof { ExactNodes@1: NodeAccessPolicy.ExactNodes | AllNodes@2: NodeAccessPolicy.AllNodes }
    rule@6: NodeAccessPolicy.NodeAccessRule
    law builtin_reserved (Instance): Outside genesis, a new NodeAccessPolicy
        has builtin set to None.
    law initial_placement (Instance): The Default policy created at genesis
        allows only RunDeployments on all workers for all spaces. Additional
        capabilities require an explicit infrastructure policy.
    law builtin_read_only (Instance)
    law builtin_undeletable (Instance)
    law fixed_after_creation (Instance)
    law node_access_policy_name (Entity)
    law permissions (Access): Viewing a NodeAccessPolicy requires
        node_access_policy.view. Creating one requires
        node_access_policy.manage. Updating or deleting one requires both.
}
"####,
        holds: &[
            "NodeAccessPolicy.NodeAccessBuiltin",
            "NodeAccessPolicy.ExactNodes",
            "NodeAccessPolicy.AllNodes",
            "NodeAccessPolicy.NodeAccessRule",
        ],
    },
    Type {
        name: "NodeAccessPolicy.AllNodes",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeAccessPolicy.AllNodes {
    // Every node, those enrolled later too, but these.
    excluding@1: []u64
    law max_256_values (Value)
    law sorted_unique (Value): excluding is in ascending order and holds no
        value twice.
}
"####,
        holds: &[],
    },
    Type {
        name: "NodeAccessPolicy.ExactNodes",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeAccessPolicy.ExactNodes {
    nodes@1: []u64
    law not_empty (Value)
    law max_256_values (Value)
    law sorted_unique (Value): nodes is in ascending order and holds no value
        twice.
}
"####,
        holds: &[],
    },
    Type {
        name: "NodeAccessPolicy.NodeAccessBuiltin",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NodeAccessPolicy.NodeAccessBuiltin { Default=1, None=2 }
"####,
        holds: &[],
    },
    Type {
        name: "NodeAccessPolicy.NodeAccessRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeAccessPolicy.NodeAccessRule {
    effect@1: NodeAccessPolicy.NodeAccessRule.NodeAccessEffect
    selector@2: NodeAccessPolicy.NodeAccessRule.NodeAccessSelector
}
"####,
        holds: &[
            "NodeAccessPolicy.NodeAccessRule.NodeAccessEffect",
            "NodeAccessPolicy.NodeAccessRule.NodeAccessSelector",
        ],
    },
    Type {
        name: "NodeAccessPolicy.NodeAccessRule.NodeAccessEffect",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NodeAccessPolicy.NodeAccessRule.NodeAccessEffect { Allow=1, Deny=2 }
"####,
        holds: &[],
    },
    Type {
        name: "NodeAccessPolicy.NodeAccessRule.NodeAccessSelector",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeAccessPolicy.NodeAccessRule.NodeAccessSelector {
    permissions@1: oneof { ExactNodePermissions@1: NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.ExactNodePermissions | AllNodePermissions@2: NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.AllNodePermissions }
    spaces@2: oneof { AuthzSpaceValues@1: AuthzSpaceValues | AuthzAllSpaces@2: AuthzAllSpaces }
    law spaces_max_256_values (Value): The list of spaces holds no more than
        256 values.
    law spaces_sorted_unique (Value): The list of spaces is in ascending order
        and holds no value twice.
}
"####,
        holds: &[
            "NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.ExactNodePermissions",
            "NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.AllNodePermissions",
            "AuthzSpaceValues",
            "AuthzAllSpaces",
        ],
    },
    Type {
        name: "NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.AllNodePermissions",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.AllNodePermissions {
    // Every permission, those added later too, but these.
    excluding@1: []NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.ExactNodePermissions.NodePermission
    law sorted_unique (Value): excluding is in ascending order and holds no
        value twice.
}
"####,
        holds: &[
            "NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.ExactNodePermissions.NodePermission",
        ],
    },
    Type {
        name: "NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.ExactNodePermissions",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.ExactNodePermissions {
    permissions@1: []NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.ExactNodePermissions.NodePermission
    law not_empty (Value)
    law sorted_unique (Value): permissions is in ascending order and holds no
        value twice.
}
"####,
        holds: &[
            "NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.ExactNodePermissions.NodePermission",
        ],
    },
    Type {
        name: "NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.ExactNodePermissions.NodePermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.ExactNodePermissions.NodePermission { RunDeployments=1, UseHostMounts=2, UseHostNetwork=3, UsePrivilegedPorts=4 }
"####,
        holds: &[],
    },
    Type {
        name: "NodeAccessPolicyWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeAccessPolicyWrapper {
    metadata@1: WriteMetadata
    value@2: NodeAccessPolicy
}
"####,
        holds: &["WriteMetadata", "NodeAccessPolicy"],
    },
    Type {
        name: "NodeInvite",
        entity: Some(29),
        linked: true,
        split: true,
        text: r####"// A shared policy for signed links that let machines request enrolment.
// See docs/engineering/api.md, Node enrolment.
//
// - A user with node.enrol creates an invite. Each copy registers
// a NodeInviteKey. All copies share this record's use limit.
// The secret seed stays with the installer.
// - A request for enrolment is the create of a node, authored by the invite.
// The next primary event counts the use in the same block.
// - An invite gives no membership. The node it creates waits for a user to
// accept it.
// - max_uses is the budget of the invite: it bounds the nodes a holder of
// the link can create. A node that is rejected stays counted. A create
// states 1 to 1000, as a rule of the create.
// - max_uses, expires_at and status are checked by the rule that accepts
// the create of a node, so every holder of core enforces them.
type NodeInvite {
    id@1: u64
    label@2: ?string  [redacted partition]
    // absent on an invite of a release up to v0.0.644
    max_uses@3: ?u32
    // the nodes created with the invite
    uses@4: u32
    // absent: until it is revoked
    expires_at@5: ?i64
    status@6: NodeInvite.NodeInviteStatus
    law uses_within_limit (Value)
    law uses_only_grow (Instance)
    law revoked_once (Instance)
    law never_deleted (Instance)
    law fixed_after_creation (Instance)
    law permissions (Access): Creating a NodeInvite requires node.enrol.
        Viewing or revoking one requires node.view and node.enrol.
}
"####,
        holds: &["NodeInvite.NodeInviteStatus"],
    },
    Type {
        name: "NodeInvite.NodeInviteStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NodeInvite.NodeInviteStatus { Active=1, Revoked=2 }
"####,
        holds: &[],
    },
    Type {
        name: "NodeInviteKey",
        entity: Some(49),
        linked: true,
        split: false,
        text: r####"// One copy of a NodeInvite link. The issuer registers the public key before sharing the URL.
// Expiry or revocation of the temporary signing key leaves copies valid.
// Each use requires the active permanent credential, active user and open parent.
type NodeInviteKey {
    id@1: u64
    invite_id@2: u64
    issuer_signing_key_id@3: u64
    public_key@4: [32]u8
    law issuer (Access): Only a live UserSigningKey belonging to a user with
        node.enrol can sign this create. Each use rechecks the user’s current
        authority and the parent policy.
    law unique_copy (Global): The public key must be unique across
        UserInviteKey, UserRecoveryKey, NodeInviteKey and
        AgentSessionInviteKey records, including spent and expired copies.
    law immutable_key (Instance)
    law permanent (Instance)
}
"####,
        holds: &[],
    },
    Type {
        name: "NodeInviteWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeInviteWrapper {
    metadata@1: WriteMetadata
    value@2: NodeInvite
}
"####,
        holds: &["WriteMetadata", "NodeInvite"],
    },
    Type {
        name: "NodeMetricsChunk",
        entity: Some(25),
        linked: true,
        split: true,
        text: r####"type NodeMetricsChunk {
    id@1: u64
    node_id@2: u64
    day@3: u32
    seq@4: u32
    min_time@5: i64
    max_time@6: i64
    row_count@7: u64
    size_bytes@8: u64
    sha256@9: [32]u8
    location@10: ChunkLocation  [redacted partition]
    law node_metrics_chunk_time_range (Value)
    law node_metrics_chunk_file (Entity)
    law unarchived_per_node (Entity): One node has at most 100,000
        NodeMetricsChunk without an archive copy.
}
"####,
        holds: &["ChunkLocation"],
    },
    Type {
        name: "NodeObservedStatus",
        entity: Some(16),
        linked: true,
        split: true,
        text: r####"// What the primary observes of a node: its connection. The primary writes
// it, as a version of the statuses it observed of the node, when a session
// of the node opens or ends and when a machine asks for enrolment.
//
// - A node the primary observed nothing of has none.
// - What a node states of itself is in core.Node.reported, and what it
// states of its reconciliation in NodeReportedStatus.
type NodeObservedStatus {
    node_id@1: u64
    // The time the status was observed. It orders nothing: a status is a
    // version of the statuses of its node, and the write states it.
    updated_at@2: i64
    is_connected@3: bool
    last_connected_at@4: ?i64
    // the address the session of the node, or its request for enrolment,
    // came from
    remote_address@5: string  [redacted partition]
    law permissions (Access): Viewing a NodeObservedStatus requires its node
        to be visible.
}
"####,
        holds: &[],
    },
    Type {
        name: "NodeProfile",
        entity: Some(30),
        linked: true,
        split: true,
        text: r####"// A node profile is the configuration of the machine that a node applies
// when the node references the profile. A node may instead state the same
// sections inline (Node, InlineNodeProfile).
//
// - A node references a profile by id and version. A write that updates a
// profile also updates every node that references it to the new version,
// in the same block (Node, profile_reference_current). See docs/engineering/engine.md,
// Node profiles.
//
// - A profile is in no space. A cluster admin writes it.
// - A section that is absent is not managed: the node leaves that part of
// the machine as it is. A section that is present is owned whole by the
// node.
// - ssh is the OpenSSH server: whether it accepts passwords, and the keys
// the accounts of the machine accept. The profile creates no account.
// - sudo is the accounts that run any command with sudo without a password.
type NodeProfile {
    id@1: u64
    name@2: string  [redacted partition]
    ssh@3: ?NodeProfile.SshServer  [redacted partition]
    sudo@4: ?NodeProfile.Sudo  [redacted partition]
    law node_profile_name (Entity)
    law delete_needs_unused (Global): A NodeProfile cannot be deleted while a
        Node has it.
    law permissions (Access): Viewing a NodeProfile requires cluster.view.
        Creating one requires cluster.configure. Updating or deleting one
        requires both.
}
"####,
        holds: &["NodeProfile.SshServer", "NodeProfile.Sudo"],
    },
    Type {
        name: "NodeProfile.SshServer",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeProfile.SshServer {
    password_authentication@1: bool
    // Added: the keys of the profile are accepted beside the keys in
    // the account's own ~/.ssh/authorized_keys. Exact: the keys of the
    // profile are the only keys sshd accepts, and an account the
    // profile does not list accepts none.
    mode@2: NodeProfile.SshServer.SshKeysMode
    // a group of keys and the accounts that accept them; an account
    // that several groups list accepts the keys of each
    access@3: []NodeProfile.SshServer.SshAccess
    law exact_needs_a_way_in (Value)
}
"####,
        holds: &[
            "NodeProfile.SshServer.SshKeysMode",
            "NodeProfile.SshServer.SshAccess",
        ],
    },
    Type {
        name: "NodeProfile.SshServer.SshAccess",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeProfile.SshServer.SshAccess {
    // the names of accounts of the machine. Up to v0.0.647 this was
    // one name, user: a list of one name is the same bytes.
    users@1: []string
    authorized_keys@2: []NodeProfile.SshServer.SshAccess.AuthorizedKey
    law user_is_an_account_name (Value): Each user is a POSIX account name: a
        lowercase letter or an underscore, then lowercase letters, digits,
        underscores or hyphens, at most 32 in all.
    law keys_unique (Value): No key is listed twice, the comment left out.
    law has_a_key (Value)
    law keys_one_line (Value): No key and no comment holds a line break or
        another control character.
    law has_a_user (Value)
    law users_unique (Value): No user is listed twice.
}
"####,
        holds: &["NodeProfile.SshServer.SshAccess.AuthorizedKey"],
    },
    Type {
        name: "NodeProfile.SshServer.SshAccess.AuthorizedKey",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeProfile.SshServer.SshAccess.AuthorizedKey {
    // an OpenSSH public key line: the type and the key
    key@1: string
    comment@2: string
}
"####,
        holds: &[],
    },
    Type {
        name: "NodeProfile.SshServer.SshKeysMode",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NodeProfile.SshServer.SshKeysMode { Added=1, Exact=2 }
"####,
        holds: &[],
    },
    Type {
        name: "NodeProfile.Sudo",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeProfile.Sudo {
    // the accounts that run any command with sudo without a password
    passwordless_users@1: []string
    law user_is_an_account_name (Value): Each user is a POSIX account name.
    law users_unique (Value): No user is listed twice.
}
"####,
        holds: &[],
    },
    Type {
        name: "NodeProfileWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeProfileWrapper {
    metadata@1: WriteMetadata
    value@2: NodeProfile
}
"####,
        holds: &["WriteMetadata", "NodeProfile"],
    },
    Type {
        name: "NodeReportedStatus",
        entity: Some(31),
        linked: true,
        split: true,
        text: r####"// What a node states of its reconciliation: how the machine stands against
// the node entity, the release, the proxy and the profile the state holds for it. The
// node writes it over its session, as a version of the statuses it stated,
// through the operation of the status of a node.
//
// - A node states a status once every part has an outcome: its agent runs
// the wanted release, failed to install it or keeps an external install
// (core.Node, reported.release.external_time), its proxy runs the wanted
// release, crashed or could not be prepared, the profile is applied or a
// section of it failed, and the machine holds what the capabilities of the
// node run on or could not be given it. It states nothing while a part is
// in progress, so the latest status is the last outcome. A node with no
// containers capability has no proxy part.
// - node_version is the version of core.Node the outcome is of. A write of
// the node is applied once the latest status states the version of that
// write and states no failure. A node reads the version from the entity of
// its projection.
// - failures states the cause of each part that failed. The status holds
// no text and no time: the write of the status states when it was made.
// - node_version covers the profile, shared or inline, since a write of a
// shared profile updates every node that references it. The profile is
// applied unless failures states a section of it.
// - A node of a release up to v0.0.643 states none, and a node has none
// until its first outcome.
type NodeReportedStatus {
    node_id@1: u64
    node_version@2: u32
    // the accounts the profile lists that the machine does not have; what
    // the profile states of them is written and gives nothing until the
    // account exists. A node states the first 256 of them.
    missing_accounts@3: []string  [redacted partition]
    // The parts that failed, each with its cause. A part that is absent
    // did not fail. The cause Unknown stands for every other failure, and
    // the log of the agent of the node holds its error.
    failures@4: NodeReportedStatus.ReconcileFailures  [redacted partition]
    // the last status of the instance of the proxy, with the release it is
    // of; absent on a node that is told no proxy release
    proxy@5: ?NodeReportedStatus.ProxyStatus  [redacted partition]
    // The version of each runtime the machine has installed, absent for
    // one it has not.
    runtime_versions@6: NodeReportedStatus.RuntimeVersions  [redacted partition]
    // the version of the NVIDIA driver of the machine; absent on a machine
    // that has none
    nvidia_driver_version@7: ?string  [redacted partition]
    // the version of the NVIDIA Container Toolkit of the machine; absent
    // on a machine that has none
    nvidia_container_toolkit_version@8: ?string  [redacted partition]
    law missing_accounts_sorted_unique (Value): missing_accounts are in
        ascending order and none is there twice.
    law missing_accounts_max (Value)
    law permissions (Access): Viewing a NodeReportedStatus requires its node
        to be visible.
}
"####,
        holds: &[
            "NodeReportedStatus.ReconcileFailures",
            "NodeReportedStatus.ProxyStatus",
            "NodeReportedStatus.RuntimeVersions",
        ],
    },
    Type {
        name: "NodeReportedStatus.ProxyStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeReportedStatus.ProxyStatus {
    version@1: string
    preparer@2: ?InstanceStatus.PreparerStatus
    runner@3: ?InstanceStatus.RunnerStatus
}
"####,
        holds: &[
            "InstanceStatus.PreparerStatus",
            "InstanceStatus.RunnerStatus",
        ],
    },
    Type {
        name: "NodeReportedStatus.ReconcileFailures",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeReportedStatus.ReconcileFailures {
    // the install of the wanted release
    release@1: ?NodeReportedStatus.ReconcileFailures.ReleaseFailure
    // the proxy of the wanted release
    proxy@2: ?NodeReportedStatus.ReconcileFailures.ProxyFailure
    // the SSH section of the profile
    profile_ssh@3: ?NodeReportedStatus.ReconcileFailures.ProfileSshFailure
    // the sudo section of the profile
    profile_sudo@4: ?NodeReportedStatus.ReconcileFailures.ProfileSudoFailure
    // What a capability of the node runs on could not be installed on
    // the machine: the container runtime of the containers capability.
    dependencies@5: ?NodeReportedStatus.ReconcileFailures.DependenciesFailure
}
"####,
        holds: &[
            "NodeReportedStatus.ReconcileFailures.ReleaseFailure",
            "NodeReportedStatus.ReconcileFailures.ProxyFailure",
            "NodeReportedStatus.ReconcileFailures.ProfileSshFailure",
            "NodeReportedStatus.ReconcileFailures.ProfileSudoFailure",
            "NodeReportedStatus.ReconcileFailures.DependenciesFailure",
        ],
    },
    Type {
        name: "NodeReportedStatus.ReconcileFailures.DependenciesFailure",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NodeReportedStatus.ReconcileFailures.DependenciesFailure { Unknown=1, DownloadFailed=2, HashMismatch=3, InstallFailed=4, StartFailed=5 }
"####,
        holds: &[],
    },
    Type {
        name: "NodeReportedStatus.ReconcileFailures.ProfileSshFailure",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NodeReportedStatus.ReconcileFailures.ProfileSshFailure { Unknown=1, NoMainConfig=2, NoInclude=3, WriteFailed=4, CheckFailed=5, Overridden=6, ReloadFailed=7 }
"####,
        holds: &[],
    },
    Type {
        name: "NodeReportedStatus.ReconcileFailures.ProfileSudoFailure",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NodeReportedStatus.ReconcileFailures.ProfileSudoFailure { Unknown=1, NoMainConfig=2, NoInclude=3, WriteFailed=4, CheckFailed=5 }
"####,
        holds: &[],
    },
    Type {
        name: "NodeReportedStatus.ReconcileFailures.ProxyFailure",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NodeReportedStatus.ReconcileFailures.ProxyFailure { Unknown=1, NotFound=2, DownloadFailed=3, HashMismatch=4, InstallFailed=5, ImageFailed=6, Crashed=7 }
"####,
        holds: &[],
    },
    Type {
        name: "NodeReportedStatus.ReconcileFailures.ReleaseFailure",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NodeReportedStatus.ReconcileFailures.ReleaseFailure { Unknown=1, NotFound=2, DownloadFailed=3, HashMismatch=4, VersionMismatch=5, InstallFailed=6 }
"####,
        holds: &[],
    },
    Type {
        name: "NodeReportedStatus.RuntimeVersions",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeReportedStatus.RuntimeVersions {
    containerd@1: ?string
    runc@2: ?string
}
"####,
        holds: &[],
    },
    Type {
        name: "NodeSigningKey",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The scheme is stated so that a later scheme can sit beside it.
type NodeSigningKey {
    scheme@1: NodeSigningKey.NodeSignatureScheme
    public_key@2: bytes
    law key_length (Value): An Ed25519 public key holds 32 bytes.
}
"####,
        holds: &["NodeSigningKey.NodeSignatureScheme"],
    },
    Type {
        name: "NodeSigningKey.NodeSignatureScheme",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NodeSigningKey.NodeSignatureScheme { Ed25519=1 }
"####,
        holds: &[],
    },
    Type {
        name: "NodeWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeWrapper {
    metadata@1: WriteMetadata
    value@2: Node
}
"####,
        holds: &["WriteMetadata", "Node"],
    },
    Type {
        name: "OperationError",
        entity: None,
        linked: true,
        split: false,
        text: r####"// A refusal reports one applicable class. No part of the write was applied.
// If several rules fail, the leader may report any applicable violation.
// The order of checks and the amount of diagnostic detail may vary.
type OperationError {
    rejection@1: oneof { Malformed@1: Malformed | RuleRejection@2: RuleRejection | AccessRejection@3: AccessRejection | Stale@4: Stale | LawViolations@5: LawViolations | Busy@6: Busy }
}
"####,
        holds: &[
            "Malformed",
            "RuleRejection",
            "AccessRejection",
            "Stale",
            "LawViolations",
            "Busy",
        ],
    },
    Type {
        name: "OptionalDeploymentWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type OptionalDeploymentWrapper {
    metadata@1: WriteMetadata
    value@2: ?Deployment
}
"####,
        holds: &["WriteMetadata", "Deployment"],
    },
    Type {
        name: "ParticipantConnectivity",
        entity: Some(55),
        linked: true,
        split: false,
        text: r####"// The principal publishes its own addresses through an ordinary signed write.
// Empty lists withdraw the routes while retaining the version.
type ParticipantConnectivity {
    id@1: u64
    principal_id@2: u32
    public@3: []PublicEndpoint
    member@4: []string
    law identity (Instance)
    law never_deleted (Instance)
    law one_per_principal (Entity)
}
"####,
        holds: &["PublicEndpoint"],
    },
    Type {
        name: "ParticipantKeys",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The transport pin is SHA-256 over the DER SubjectPublicKeyInfo.
type ParticipantKeys {
    signing_key@1: SigningKey
    tls_key_fingerprint@2: ?[32]u8
}
"####,
        holds: &["SigningKey"],
    },
    Type {
        name: "PasskeyAssertion",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Preserve the signed client data exactly as supplied by the authenticator API.
type PasskeyAssertion {
    credential_id@1: bytes
    client_data_json@2: bytes
    authenticator_data@3: bytes
    signature@4: bytes
    user_handle@5: ?bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "PasskeyOptions",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Each fresh challenge belongs to this invocation alone.
type PasskeyOptions {
    challenge@1: [32]u8
    relying_party_id@2: string
    require_user_verification@3: bool
}
"####,
        holds: &[],
    },
    Type {
        name: "Path",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Where a value sits in the entity of a mutation. It names nothing in
// stored state.
type Path {
    steps@1: []Path.PathStep
}
"####,
        holds: &["Path.PathStep"],
    },
    Type {
        name: "Path.PathStep",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Path.PathStep {
    kind@1: Path.PathStep.PathStepKind
    // The tag of a field or of an alternative, the position in a list,
    // or an integer key of a map.
    n@2: u64
    // Any other key of a map.
    key@3: bytes
}
"####,
        holds: &["Path.PathStep.PathStepKind"],
    },
    Type {
        name: "Path.PathStep.PathStepKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum Path.PathStep.PathStepKind { Field=1, Index=2, MapKey=3, Alternative=4 }
"####,
        holds: &[],
    },
    Type {
        name: "PlainValue",
        entity: Some(5),
        linked: true,
        split: true,
        text: r####"type PlainValue {
    id@1: u64
    space_id@3: u64
    value@4: string  [redacted partition]
    law fixed_after_creation (Instance)
    law delete_needs_unused (Global): A PlainValue cannot be deleted while a
        Deployment version in use pins it or the SystemConfig names it.
    law permissions (Access): Viewing a PlainValue requires plain_value.view.
        Creating one requires plain_value.write. Updating one requires
        plain_value.view and plain_value.write. Deleting one requires
        plain_value.view and plain_value.delete.
}
"####,
        holds: &[],
    },
    Type {
        name: "PlainValuePlacement",
        entity: Some(64),
        linked: true,
        split: true,
        text: r####"type PlainValuePlacement {
    plain_value_id@1: u64
    space_id@2: u64
    key@3: string  [redacted partition]
    directory_id@4: ?u64
    law fixed_after_creation (Instance)
    law plain_value_sibling_key (Entity)
    law directory_in_space (Global)
    law paired (Global): Each PlainValue has exactly one placement in its own
        scope. Create the placement immediately after creating or cloning the
        resource, using its assigned ID. Delete it immediately before deleting
        the resource. Placement changes leave content versions unchanged.
    law permissions (Access): The placement uses the access rules of its
        PlainValue for each action.
}
"####,
        holds: &[],
    },
    Type {
        name: "PlainValuePlacementWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type PlainValuePlacementWrapper {
    metadata@1: WriteMetadata
    value@2: PlainValuePlacement
}
"####,
        holds: &["WriteMetadata", "PlainValuePlacement"],
    },
    Type {
        name: "PlainValueRef",
        entity: None,
        linked: false,
        split: false,
        text: r####"type PlainValueRef {
    plain_value_id@1: u64
    version@2: u32
    law version_exists (Global): version is a version the plain value holds.
}
"####,
        holds: &[],
    },
    Type {
        name: "PlainValueWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type PlainValueWrapper {
    metadata@1: WriteMetadata
    value@2: PlainValue
}
"####,
        holds: &["WriteMetadata", "PlainValue"],
    },
    Type {
        name: "PrincipalInventory",
        entity: Some(54),
        linked: true,
        split: true,
        text: r####"// The last complete inventory reported under this participant key.
type PrincipalInventory {
    id@1: u64
    principal_id@2: u32
    signing_key@3: SigningKey
    material@4: KeyMaterialStatus  [redacted partition]
    law identity (Instance)
    law one_per_principal (Entity)
}
"####,
        holds: &["SigningKey", "KeyMaterialStatus"],
    },
    Type {
        name: "ProposalHeader",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A submitted proposal always carries a nonce. The corresponding
// block.EventHeader also permits leader-generated events without one.
type ProposalHeader {
    author_kind@1: AuthorKind
    author@2: u64
    // Only workloads supply a session in new proposals.
    session@3: ?oneof { UserSessionId@1: u64 | AgentSessionId@2: u64 | InstanceSessionId@3: u64 }
    author_time@4: i64
    // Full partition and operation number of the proposed change.
    operation_id@5: u32
    // Fresh for each proposal. Preserve on retry with the same author_time.
    nonce@6: [8]u8
}
"####,
        holds: &["AuthorKind"],
    },
    Type {
        name: "ProposedMutation",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The entity and header use the proposed ID, including zero where
// the leader assigns the ID. A clone keeps its source ID.
type ProposedMutation {
    header@1: MutationHeader
    body@2: MutationBody
    law payload_of_a_change (Value)
    law proposed_ids (Value): For a leader-allocated create or clone,
        header.entity_id and the entity key must both be zero. Only operations
        permitting references to earlier mutations may use placeholders for
        those references.
}
"####,
        holds: &["MutationHeader", "MutationBody"],
    },
    Type {
        name: "ProposedWrite",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A request carries a ProposedWrite directly or alongside operation-specific
// inputs. Check the header operation ID against the requested action,
// including for unsigned proposals. The ordered mutations may
// target both partitions. A proposal has no assigned write sequence number.
// Where required, sign before acceptance. Exclude signature itself.
// Ordinary proofs cover the header, the derived signing context and
// every proposed mutation in order.
// Encode these proofs as wire.WriteProof. Cluster.AcquireCustody
// uses the node signature described in block.WriteEvent.
//
// When the leader allocates an ID, set the create or clone ID to 0
// in both the header and the entity. Keep the clone's source_id.
// Where the operation allows a reference to a preceding create or clone,
// use 2^52 + its zero-based position among all mutations in this write.
// The target type must match. EntityWrites forbids such references.
// The leader assigns consecutive IDs per type in order and resolves
// references. Verify the assignments and reverse them before checking
// the signature. Other fields change only as the operation specifies.
type ProposedWrite {
    header@1: ProposalHeader
    mutations@2: []ProposedMutation
    signature@3: ?bytes
    // Optional digest for detecting stale submissions. Never
    // copied to the log. Verifiers derive the signing context independently.
    signing_context_hint@4: ?[32]u8
}
"####,
        holds: &["ProposalHeader", "ProposedMutation"],
    },
    Type {
        name: "PublicEndpoint",
        entity: None,
        linked: false,
        split: false,
        text: r####"type PublicEndpoint {
    address@1: string
}
"####,
        holds: &[],
    },
    Type {
        name: "RecoveryCopiesRequest",
        entity: None,
        linked: false,
        split: false,
        text: r####"// What one signer of the root asks for: the copies of the named material
// that are sealed to one recipient reference, whose private key the
// recovery client holds.
type RecoveryCopiesRequest {
    proof@1: RootSignerAnswer
    recipient@2: WrappingKeyRef
    keys@3: []u64
    guard_keys@4: []u64
}
"####,
        holds: &["RootSignerAnswer", "WrappingKeyRef"],
    },
    Type {
        name: "RecoveryCopyList",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The stored copies, whole. A material with no copy for the recipient
// reference has no entry.
type RecoveryCopyList {
    keys@1: []CustodialKeyRecovery
    guard_keys@2: []GuardKeyRecovery
}
"####,
        holds: &["CustodialKeyRecovery", "GuardKeyRecovery"],
    },
    Type {
        name: "RecoveryCoverage",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The recovery copies that exist, against the recipients that
// RecoveryPolicy selects now. Coverage of the current recipients is the
// target of the key reconciler and no law of the state.
type RecoveryCoverage {
    // The custody recipient of RecoveryPolicy at its current version.
    custody@1: WrappingKeyRef
    // The guard recipient of RecoveryPolicy at its current version.
    guard@2: WrappingKeyRef
    // One entry for each Established CustodialKey, in ascending ID.
    keys@3: []RecoveryCoverage.KeyCoverage
    // One entry for each GuardKey with a commitment, in ascending ID.
    guard_keys@4: []RecoveryCoverage.GuardCoverage
}
"####,
        holds: &[
            "WrappingKeyRef",
            "RecoveryCoverage.KeyCoverage",
            "RecoveryCoverage.GuardCoverage",
        ],
    },
    Type {
        name: "RecoveryCoverage.GuardCoverage",
        entity: None,
        linked: false,
        split: false,
        text: r####"type RecoveryCoverage.GuardCoverage {
    guard_key_id@1: u64
    // The recipient reference of each GuardKeyRecovery of the version,
    // in ascending recipient ID and then version.
    copies@2: []WrappingKeyRef
    // A copy names the current guard reference.
    current@3: bool
}
"####,
        holds: &["WrappingKeyRef"],
    },
    Type {
        name: "RecoveryCoverage.KeyCoverage",
        entity: None,
        linked: false,
        split: false,
        text: r####"type RecoveryCoverage.KeyCoverage {
    key_id@1: u64
    // The recipient reference of each CustodialKeyRecovery of the key,
    // in ascending recipient ID and then version.
    copies@2: []WrappingKeyRef
    // A copy names the current custody reference.
    current@3: bool
}
"####,
        holds: &["WrappingKeyRef"],
    },
    Type {
        name: "RecoveryInventory",
        entity: None,
        linked: false,
        split: false,
        text: r####"// What a signer of the root needs to prepare a request. It holds no key
// material. The signer verifies the control sequence from its pin and
// takes the control state, the root signers and the current recovery
// recipients from it.
type RecoveryInventory {
    control@1: ControlSequence
    head@2: BlockReference
    // The seal signature of the head block. Its digest takes the current
    // leadership epoch.
    seal_signature@3: bytes
    suite@4: CustodySuite
    keys@5: []CustodialKey
    guard_keys@6: []GuardKey
    coverage@7: RecoveryCoverage
    work@8: []KeyWork
    cluster_authorisation@9: SigningContext.AuthorisationHead
    anchor@10: AuthorisationAnchor
}
"####,
        holds: &[
            "ControlSequence",
            "BlockReference",
            "CustodySuite",
            "CustodialKey",
            "GuardKey",
            "RecoveryCoverage",
            "KeyWork",
            "SigningContext.AuthorisationHead",
            "AuthorisationAnchor",
        ],
    },
    Type {
        name: "RecoveryPolicy",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The recipient of the recovery copies of custodial keys and the
// recipient of those of guard keys.
type RecoveryPolicy {
    custody@1: u32
    guard@2: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "RedemptionContext",
        entity: None,
        linked: false,
        split: false,
        text: r####"type RedemptionContext {
    tenant@1: [32]u8
    copy_key@2: oneof { UserInviteKey@1: UserInviteKey | UserRecoveryKey@2: UserRecoveryKey | NodeInviteKey@3: NodeInviteKey | AgentSessionInviteKey@4: AgentSessionInviteKey }
    issued_at@3: i64
    relying_party_id@4: string
    recovery@5: ?RedemptionContext.RecoveryPlan
}
"####,
        holds: &[
            "UserInviteKey",
            "UserRecoveryKey",
            "NodeInviteKey",
            "AgentSessionInviteKey",
            "RedemptionContext.RecoveryPlan",
        ],
    },
    Type {
        name: "RedemptionContext.RecoveryPlan",
        entity: None,
        linked: false,
        split: false,
        text: r####"type RedemptionContext.RecoveryPlan {
    record@1: UserRecovery
    user_version@2: u32
    user@3: User
    credentials@4: []UserKey
    // Current display name for the registration prompt.
    name@5: ?string
}
"####,
        holds: &["UserRecovery", "User", "UserKey"],
    },
    Type {
        name: "Release",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Release {
    version@1: Version
    binaries@2: []Release.Binary
}
"####,
        holds: &["Version", "Release.Binary"],
    },
    Type {
        name: "Release.Binary",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Release.Binary {
    architecture@1: Node.NodeReported.CpuArchitecture
    sha256@2: [32]u8
    reconciler_sha256@3: [32]u8
}
"####,
        holds: &["Node.NodeReported.CpuArchitecture"],
    },
    Type {
        name: "ReleaseContext",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ReleaseContext {
    cluster@1: [32]u8
    requester@2: ReleaseContext.Requester
    requester_id@3: u64
    reference@4: SecretRef
    expires_at@6: i64
    observed_block@7: u64
    purpose@8: ReleaseContext.ReleasePurpose
    control_head@9: [32]u8
    // Present exactly for SourceFetch. The assignment identifies the
    // pinned deployment version, its source and its consuming space.
    instance_id@10: ?u64
    law requester_for_purpose (Value): SourceFetch requires a Node and one
        instance ID. RuntimeInput requires a Node and no instance ID.
        SessionReveal requires a non-node requester and no instance ID. The
        purpose must match the exchange.
}
"####,
        holds: &[
            "ReleaseContext.Requester",
            "SecretRef",
            "ReleaseContext.ReleasePurpose",
        ],
    },
    Type {
        name: "ReleaseContext.ReleasePurpose",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum ReleaseContext.ReleasePurpose { SessionReveal=1, RuntimeInput=2, SourceFetch=3 }
"####,
        holds: &[],
    },
    Type {
        name: "ReleaseContext.Requester",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum ReleaseContext.Requester { InstanceSession=3, Node=4, UserSigningKey=5, AgentSigningKey=6 }
"####,
        holds: &[],
    },
    Type {
        name: "ReleaseContribution",
        entity: None,
        linked: false,
        split: false,
        text: r####"// One side's part of a release, sealed to the recipient key of the
// request. The author is the principal that contributes, and the source
// says which key or pair it serves. The author signs the contribution with
// its Ed25519 key: the signature covers the request hash, the source, the
// role, the author and the sealed result. The requester checks these
// bindings before it decrypts.
type ReleaseContribution {
    request_hash@1: [32]u8
    // Standard identifies the holder's entitlement, or the leader and the
    // standbys for a key of the leader scope. Both threshold contributions
    // name the same committed pair.
    source@2: CustodySource
    role@3: ReleaseContribution.ShareRole
    ephemeral@4: [32]u8
    ciphertext@5: bytes
    // The public verification point for this holder.
    verification@6: [32]u8
    author@7: u32
    signature@8: [64]u8
    law authority (Value): The signature verifies under the Ed25519 key of
        author. A Leader contribution is by the principal of the
        LeaderAssignment. A Custodian contribution is by the principal of the
        entitlement that the source names, directly or as the holder of its
        pair, and by the principal of the LeaderAssignment for a key of the
        leader scope.
}
"####,
        holds: &["CustodySource", "ReleaseContribution.ShareRole"],
    },
    Type {
        name: "ReleaseContribution.ShareRole",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum ReleaseContribution.ShareRole { Leader=1, Custodian=2 }
"####,
        holds: &[],
    },
    Type {
        name: "ReleaseRecipient",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ReleaseRecipient {
    public_key@1: [32]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "ReleaseRequest",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ReleaseRequest {
    context@1: ReleaseContext
    recipient@2: ReleaseRecipient
    signature@3: [64]u8
}
"####,
        holds: &["ReleaseContext", "ReleaseRecipient"],
    },
    Type {
        name: "ReleasedValue",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ReleasedValue {
    content@1: ReleasedValue.CustodialRelease
}
"####,
        holds: &["ReleasedValue.CustodialRelease"],
    },
    Type {
        name: "ReleasedValue.CustodialRelease",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ReleasedValue.CustodialRelease {
    parts@1: CustodialWriteParts
    // Standard custody returns only a recipient-encrypted value.
    // TDH2a returns two proof-bearing partials.
    leader@2: ?ReleaseContribution
    custodian@3: ReleaseContribution
}
"####,
        holds: &["CustodialWriteParts", "ReleaseContribution"],
    },
    Type {
        name: "Report",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Report {
    deployment@1: DeploymentVersion
    node_id@2: u64
    instance_ordinal@3: u32
    run@4: u32
    started_at@5: i64
    stopped_at@6: ?i64
    exit_code@7: ?i32
    log_lines@8: []string
    warnings@9: []string
    status@10: InstanceStatus.RunnerStatus.RunningStatus
    crash_reason@11: ?InstanceStatus.RunnerStatus.CrashReason
}
"####,
        holds: &[
            "DeploymentVersion",
            "InstanceStatus.RunnerStatus.RunningStatus",
            "InstanceStatus.RunnerStatus.CrashReason",
        ],
    },
    Type {
        name: "ReportedFrame",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The changes to ViewerReported, applied in order.
type ReportedFrame {
    changes@1: []ReportedStateChange
}
"####,
        holds: &["ReportedStateChange"],
    },
    Type {
        name: "ReportedStateChange",
        entity: None,
        linked: false,
        split: false,
        text: r####"// One change to the reported tree: the leaf now at a path, or the removal
// of a path.
type ReportedStateChange {
    // The tag of each field and the id of each element on the way from the
    // top type of the tree to the leaf. The element of a list of versions
    // is the version. Every element is below 2^53.
    path@1: []u64
    // the path is gone, with everything under it
    removed@2: bool
    // the leaf at the path, absent in a removal. A JSON response carries
    // entity_type, entity_id and version beside it
    leaf@3: ?ReportedStateLeaf
    law a_change_sets_or_removes (Value)
}
"####,
        holds: &["ReportedStateLeaf"],
    },
    Type {
        name: "ReportedStateLeaf",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The reported tree carries the latest visible status of each instance
// or node at its actual version. Reported entities have no write wrapper.
type ReportedStateLeaf {
    value@1: oneof { InstanceStatus@1: InstanceStatus | NodeObservedStatus@2: NodeObservedStatus | u64@3: u64 | ListDescriptor@4: ListDescriptor | ReportedEntityCounts@5: ViewerReported.ReportedCounts.ReportedEntityCounts | InstanceStatusCounts@6: ViewerReported.ReportedCounts.InstanceStatusCounts | NodeStatusCounts@7: ViewerReported.ReportedCounts.NodeStatusCounts | NodeReportedStatus@8: NodeReportedStatus }
}
"####,
        holds: &[
            "InstanceStatus",
            "NodeObservedStatus",
            "ListDescriptor",
            "ViewerReported.ReportedCounts.ReportedEntityCounts",
            "ViewerReported.ReportedCounts.InstanceStatusCounts",
            "ViewerReported.ReportedCounts.NodeStatusCounts",
            "NodeReportedStatus",
        ],
    },
    Type {
        name: "Retention",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A minimum age for pruning. Protocol dependencies can keep a record longer.
type Retention {
    keep@1: oneof { Forever@1: Retention.Forever | Days@2: Retention.Days }
}
"####,
        holds: &["Retention.Forever", "Retention.Days"],
    },
    Type {
        name: "Retention.Days",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Retention.Days {
    days@1: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "Retention.Forever",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Retention.Forever {
}
"####,
        holds: &[],
    },
    Type {
        name: "RetentionPolicy",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Provisioning defaults each class to Forever. For a settings version
// written before this field existed, read all five as Forever.
type RetentionPolicy {
    configuration@1: Retention
    instances@2: Retention
    statuses@3: Retention
    logs@4: Retention
    metrics@5: Retention
}
"####,
        holds: &["Retention"],
    },
    Type {
        name: "RootAdmin",
        entity: None,
        linked: false,
        split: false,
        text: r####"type RootAdmin {
    user_id@1: u64
    name@2: string
    status@3: User.UserStatus
    user@4: User
    user_version@5: u32
    credentials@6: []UserKey
}
"####,
        holds: &["User.UserStatus", "User", "UserKey"],
    },
    Type {
        name: "RootSignerAnswer",
        entity: None,
        linked: false,
        split: false,
        text: r####"// One signer of the root answers a challenge.
type RootSignerAnswer {
    signer_id@1: u32
    signature@2: [64]u8
    // The control checkpoint the signer starts from in place of genesis.
    checkpoint@3: ?CheckpointPin
}
"####,
        holds: &["CheckpointPin"],
    },
    Type {
        name: "RootSigning",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The signers of the root and how many of them authorise a decision.
type RootSigning {
    signers@1: []u32
    threshold@2: u64
    law reachable (Value)
    law distinct_signers (Value)
}
"####,
        holds: &[],
    },
    Type {
        name: "Routing",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Routing {
    public@1: ?Routing.ExternalPublic
    member@2: ?Routing.ExternalMember
}
"####,
        holds: &["Routing.ExternalPublic", "Routing.ExternalMember"],
    },
    Type {
        name: "Routing.ExternalMember",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Routing.ExternalMember {
    endpoints@1: []string
}
"####,
        holds: &[],
    },
    Type {
        name: "Routing.ExternalPublic",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Routing.ExternalPublic {
    endpoints@1: []PublicEndpoint
}
"####,
        holds: &["PublicEndpoint"],
    },
    Type {
        name: "RuleRejection",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The write violates a rule specific to its operation. These rules apply
// in addition to state laws. entities lists the stored
// entities that stand in the way, which no other class names. Rule 25 was
// the move of a system deployment, which storage format 7 removed.
type RuleRejection {
    // The same ID as in the proposed event header.
    operation_id@1: u32
    rule@2: RuleRejection.OperationRule
    mutations@3: []u32
    entities@4: []RuleRejection.EntityRef
}
"####,
        holds: &["RuleRejection.OperationRule", "RuleRejection.EntityRef"],
    },
    Type {
        name: "RuleRejection.EntityRef",
        entity: None,
        linked: false,
        split: false,
        text: r####"type RuleRejection.EntityRef {
    entity_type@1: u32
    entity_id@2: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "RuleRejection.OperationRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum RuleRejection.OperationRule { NotWritable=1, BuiltinStated=2, VolumeIdStated=3, Unchanged=4, AssetContentNotStored=5, NodeFieldsFixed=6, NodeStatusChange=7, DeploymentNotStopped=8, NodeInviteForm=9, NodeHasDeployments=10, NodeRelease=11, AgentSessionInviteForm=12, MoveShape=13, MoveSameSpace=14, MoveReferrersDiffer=15, MoveMutationsDiffer=16, MoveToSystemSecret=17, MoveNotStopped=18, MoveReferrerPinsOldVersion=19, MoveNamedBySettings=20, MoveContentNotLocal=21, MoveOfSystemSecret=22, SettingsLargeAssetsNotLocal=23, SecretsLocked=24, SettingsWebCertificate=25, SettingsListeners=26, StatusVersionsNotInOrder=27, AcmeFailureShape=28, AcmeFailureChangesMore=29, AcmeReportShape=30, AcmeReportChangesMore=31, AcmeReportRetryTooLate=32, AcmeCertificateShape=33, AcmeCertificateChangesMore=34, AcmeCertificateInvalid=35, NodeEnrollmentShape=36, NodeEnrollmentForm=37, NodeEnrollmentInviteClosed=38, NodeEnrollmentUnderlayFamily=39, SecretValueShape=40, ViewedUpdatesShape=42, ViewedUpdateChangesMore=43, ViewedUpdateForm=44, AgentSessionRequestExpired=45, UserApprovalShape=46, UserApprovalChangesMore=47, NodeReportShape=48, NodeReportChangesMore=49, NodeReportForm=50, NodeReportUnderlayFamily=51, NodeStatusShape=52, InstanceSessionShape=54, InstanceSessionAccount=55, AgentSessionRequestShape=56, AgentSessionRequestForm=57, AgentSessionRequestInviteClosed=58, AgentSessionRequestPending=59 }
"####,
        holds: &[],
    },
    Type {
        name: "Run",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Run {
    instance_id@1: u64
    run@2: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "S3Target",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A bucket that the cluster names itself.
type S3Target {
    access_key_id@1: StringSetting
    secret_access_key@2: ?SecretRef
    bucket@3: StringSetting
    // prefix of the objects in the bucket
    path@4: StringSetting
    region@5: StringSetting
    endpoint@6: StringSetting
}
"####,
        holds: &["StringSetting", "SecretRef"],
    },
    Type {
        name: "SealedCopy",
        entity: None,
        linked: false,
        split: false,
        text: r####"// One copy of key material for one wrapping recipient. The sender
// encapsulates to the public key and encrypts the material with the shared
// secret. Authenticate the cluster, the recipient and its version, the
// key it holds and the additional context that the enclosing record
// states.
type SealedCopy {
    encapsulation@1: bytes
    nonce@2: bytes
    ciphertext@3: bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "Secret",
        entity: Some(4),
        linked: true,
        split: true,
        text: r####"// A space secret belongs to that space. A system secret has an immutable
// purpose. Only certificates issued for ingress have a hostname.
// A pin identifies one value independently of its current filename.
// Every value is encrypted with a fresh data key. The writer wraps that key
// to the public key of the scope, and the leader adds the guard seal before
// it records the write. No request carries a value in plain text.
type Secret {
    id@1: u64
    // absent: a system secret
    space_id@3: ?u64
    // Every stored version has a seal. Write requests and viewer records
    // omit it. A write supplies the encrypted parts beside the entity.
    sealed@4: ?Secret.CustodialSealed  [redacted partition]
    purpose@7: ?SystemSecretPurpose
    ingress_hostname@8: ?string
    law owner (Value): Exactly one of space_id and purpose is present. Only
        IngressCertificate carries a hostname, which it must supply. At most
        one live secret occupies each workload CA slot or ingress hostname.
    law fixed_after_creation (Instance)
    law delete_needs_unused (Global): A Secret cannot be deleted while a
        Deployment version in use or a current Ingress pins it, SystemConfig
        or a current Source names it, or an AcmeIssuanceAttempt names it as
        its certificate.
    law protection (Global): A stored secret is sealed to a key of its scope:
        a space secret to its space, an issued ingress private key to the
        ingress scope and every other system secret to the leader scope.
    law key_epoch (Global): For each new custodial value the writer generates
        a fresh DEK and wraps it using the highest epoch of the scope of the
        secret. That epoch must be Established. A Pending epoch blocks new
        values even if an earlier key is available.
    law permissions (Access): For secrets in a space, viewing requires
        secret.view, creation requires secret.write, updating requires
        secret.view and secret.write, and deletion requires secret.view and
        secret.delete.
    law internal_access (Access): The leader manages internal secrets. An ACME
        initiator may write only the certificate secret of its own attempt. No
        session or link may create, change, reveal or delete one.
        SystemConfig, Deployment and Ingress may never pin one.
    law system (Access): Viewing the metadata of any system secret requires
        cluster.view. Creating an administrator-managed system secret requires
        cluster.configure. Updating or deleting it requires cluster.view and
        cluster.configure. A cluster Source may pin only a SourceCredential.
        SystemConfig may pin only Administrator secrets for system
        credentials. No Deployment or Ingress may pin a system secret.
}
"####,
        holds: &["Secret.CustodialSealed", "SystemSecretPurpose"],
    },
    Type {
        name: "Secret.CustodialSealed",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Secret.CustodialSealed {
    // The writer wraps the data encryption key (DEK) using this public key.
    key_id@1: u64
    // The value encrypted with the DEK, including its nonce and tag.
    encrypted_value@2: bytes
    // SHA-256 of the canonical DataKeyWrap, including the writer's proof.
    wrap_hash@3: [32]u8
    // The secret guard encrypts the DataKeyWrap under a separate
    // symmetric key. Opening this seal yields the wrapped DEK.
    sealed_dek_wrap@4: Secret.CustodialSealed.GuardSeal
}
"####,
        holds: &["Secret.CustodialSealed.GuardSeal"],
    },
    Type {
        name: "Secret.CustodialSealed.GuardSeal",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Secret.CustodialSealed.GuardSeal {
    guard_key_version@1: u32
    ciphertext@2: bytes
    nonce@3: bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "SecretPlacement",
        entity: Some(63),
        linked: true,
        split: true,
        text: r####"type SecretPlacement {
    secret_id@1: u64
    space_id@2: ?u64
    key@3: string  [redacted partition]
    directory_id@4: ?u64
    law fixed_after_creation (Instance)
    law secret_sibling_key (Entity)
    law directory_in_space (Global)
    law paired (Global): Every secret in a space and every system secret with
        purpose Administrator or SourceCredential has exactly one placement in
        its own scope. Internal secrets have none. System placements have no
        directory. Create the placement immediately after creating or cloning
        the resource, using its assigned ID. Delete it immediately before
        deleting the resource. Placement changes leave content versions
        unchanged.
    law permissions (Access): The placement uses the access rules of its
        Secret for each action.
}
"####,
        holds: &[],
    },
    Type {
        name: "SecretPlacementWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SecretPlacementWrapper {
    metadata@1: WriteMetadata
    value@2: SecretPlacement
}
"####,
        holds: &["WriteMetadata", "SecretPlacement"],
    },
    Type {
        name: "SecretRef",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SecretRef {
    secret_id@1: u64
    version@2: u32
    law version_exists (Global): version is a version the secret holds.
}
"####,
        holds: &[],
    },
    Type {
        name: "SecretWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SecretWrapper {
    metadata@1: WriteMetadata
    value@2: Secret
}
"####,
        holds: &["WriteMetadata", "Secret"],
    },
    Type {
        name: "SecretWrite",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SecretWrite {
    write@1: ProposedWrite
    parts@2: CustodialWriteParts
}
"####,
        holds: &["ProposedWrite", "CustodialWriteParts"],
    },
    Type {
        name: "ServiceAccountRef",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The two account types allocate IDs independently.
type ServiceAccountRef {
    account@1: oneof { SpaceServiceAccountId@1: u64 | ClusterServiceAccountId@2: u64 }
}
"####,
        holds: &[],
    },
    Type {
        name: "SessionInfo",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SessionInfo {
    kind@1: SessionInfo.SessionKind
    session_id@2: u64
    expires_at@3: i64
    // User for User and Agent sessions, space account for Instance and cluster account for ClusterInstance.
    principal_id@4: u64
    // Use the cluster ID and the observed block for session releases.
    // Advance the observation as newer blocks arrive.
    cluster@5: [32]u8
    write_trust@6: VerificationPolicy.WriteTrust
    observed_block@7: u64
}
"####,
        holds: &["SessionInfo.SessionKind", "VerificationPolicy.WriteTrust"],
    },
    Type {
        name: "SessionInfo.SessionKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum SessionInfo.SessionKind { User=1, Agent=2, Instance=3, ClusterInstance=4 }
"####,
        holds: &[],
    },
    Type {
        name: "SignedIn",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Only fresh sign-ins issue a credential. ResumeSession never echoes it.
type SignedIn {
    session@1: SessionInfo
    credential@2: Credential
}
"####,
        holds: &["SessionInfo", "Credential"],
    },
    Type {
        name: "SignedLinkCheck",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The copy key signs the digest of the redemption operation and registered key ID.
// Possession must be checked before returning the recovery target.
type SignedLinkCheck {
    operation_id@1: u32
    proof@2: [64]u8
    key_id@3: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "SigningContext",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Fresh, connection-bound WebAuthn challenge material. Only the
// authenticated owner receives this context. Signing keys are public.
type SigningContext {
    tenant@1: [32]u8
    nonce@2: [16]u8
    relying_party_id@3: string
    credentials@4: []UserKey
    signing_keys@5: []UserSigningKey
    issued_at@6: i64
    agent_keys@7: []AgentSigningKey
    // Only cluster administrators receive candidate public credentials.
    pending_keys@8: []UserKey
    user_handle@11: bytes
    write_trust@12: VerificationPolicy.WriteTrust
    // Acceptance time of each signing_keys version, in the same order.
    signing_key_times@13: []i64
    // Acceptance time of each agent_keys version, in the same order.
    agent_key_times@14: []i64
    // Scope zero denotes cluster authorisation. Other IDs name visible spaces.
    authorisation@15: []SigningContext.AuthorisationHead
    anchor@16: AuthorisationAnchor
}
"####,
        holds: &[
            "UserKey",
            "UserSigningKey",
            "AgentSigningKey",
            "VerificationPolicy.WriteTrust",
            "SigningContext.AuthorisationHead",
            "AuthorisationAnchor",
        ],
    },
    Type {
        name: "SigningContext.AuthorisationHead",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SigningContext.AuthorisationHead {
    scope@1: u64
    seq@2: u64
    history@3: [32]u8
    state@4: [32]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "SigningKey",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SigningKey {
    scheme@1: SigningKey.SignatureScheme
    public_key@2: bytes
    law key_length (Value)
    law uncompressed_point (Value): The first byte of public_key is 4.
}
"####,
        holds: &["SigningKey.SignatureScheme"],
    },
    Type {
        name: "SigningKey.SignatureScheme",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum SigningKey.SignatureScheme { Ed25519=1, EcdsaP256=2 }
"####,
        holds: &[],
    },
    Type {
        name: "Source",
        entity: Some(61),
        linked: true,
        split: false,
        text: r####"// One origin per source. Its owner controls publication and the
// credential used to fetch from it. Deployments pin a definition.
// Availability and credential selection follow the current version.
type Source {
    id@1: u64
    name@2: string
    space_id@3: ?u64
    available_to@4: []u64
    origin@5: oneof { SourceRepository@1: Source.SourceRepository | SourceImage@2: Source.SourceImage }
    verification@6: oneof { PinnedInput@1: Source.PinnedInput | SignedInput@2: Source.SignedInput }
    credential@7: ?SecretRef
    law availability (Value): A local source has an empty available_to and
        serves only its owning space. A cluster source serves exactly the
        distinct spaces in available_to. An empty list shares it with none.
    law scope_fixed (Instance)
    law source_name (Entity)
    law credential_scope (Global): A local source pins a secret of its own
        space. A cluster source pins only a system secret with purpose
        SourceCredential dedicated to this origin.
    law dedicated_credential (Global): Two cluster sources pinning the same
        credential secret must have the same origin. A credential may be
        rotated without changing a deployment pin.
    law deletion (Global): No live deployment or active assignment pins this
        source and no grant or template names it.
    law administration (Access): Use cluster_source for a cluster source and
        space_source in the owning space otherwise. Creation requires manage.
        Update and delete require view and manage. A consumer with source.use
        in a space served by this source can also view the definition.
    law credential_access (Access): Attaching a credential requires
        secret.reveal in the owning space or cluster.configure for a system
        credential. No source permission conveys secret.reveal.
}
"####,
        holds: &[
            "Source.SourceRepository",
            "Source.SourceImage",
            "Source.PinnedInput",
            "Source.SignedInput",
            "SecretRef",
        ],
    },
    Type {
        name: "Source.PinnedInput",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Source.PinnedInput {
}
"####,
        holds: &[],
    },
    Type {
        name: "Source.SignedInput",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Source.SignedInput {
    // Ed25519 public keys accepted for this origin.
    signing_keys@1: [][32]u8
    law keys_required (Value)
}
"####,
        holds: &[],
    },
    Type {
        name: "Source.SourceImage",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Source.SourceImage {
    image@1: string
}
"####,
        holds: &[],
    },
    Type {
        name: "Source.SourceRepository",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Source.SourceRepository {
    repo@1: string
}
"####,
        holds: &[],
    },
    Type {
        name: "SourceCheck",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SourceCheck {
    source@1: oneof { Repository@1: SourceCheck.Repository | Image@2: SourceCheck.Image }
    space_id@2: u64
    definition@3: SourceRef
}
"####,
        holds: &["SourceCheck.Repository", "SourceCheck.Image", "SourceRef"],
    },
    Type {
        name: "SourceCheck.Image",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SourceCheck.Image {
    image@1: string
    list_tags@2: bool
}
"####,
        holds: &[],
    },
    Type {
        name: "SourceCheck.Repository",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SourceCheck.Repository {
    url@1: string
    branch@2: ?string
    commit@3: ?string
    flake_path@4: ?string
    list_branches@5: bool
    list_commits@6: bool
}
"####,
        holds: &[],
    },
    Type {
        name: "SourceFindings",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SourceFindings {
    checks@1: []SourceFindings.Finding
    branches@2: ?[]string
    versions@3: ?[]Version
}
"####,
        holds: &["SourceFindings.Finding", "Version"],
    },
    Type {
        name: "SourceFindings.Finding",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SourceFindings.Finding {
    field@1: string
    ok@2: bool
    message@3: string
}
"####,
        holds: &[],
    },
    Type {
        name: "SourceRef",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SourceRef {
    source_id@1: u64
    version@2: u32
    law version_exists (Global): The referenced version is a retained source
        definition.
}
"####,
        holds: &[],
    },
    Type {
        name: "SourceVersions",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SourceVersions {
    source@1: oneof { RepositoryVersions@1: SourceVersions.RepositoryVersions | ImageVersions@2: SourceVersions.ImageVersions }
}
"####,
        holds: &[
            "SourceVersions.RepositoryVersions",
            "SourceVersions.ImageVersions",
        ],
    },
    Type {
        name: "SourceVersions.ImageVersions",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SourceVersions.ImageVersions {
    tags@1: []Version
}
"####,
        holds: &["Version"],
    },
    Type {
        name: "SourceVersions.RepositoryVersions",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SourceVersions.RepositoryVersions {
    branches@1: []string
    selected_branch@2: string
    commits@3: []Version
}
"####,
        holds: &["Version"],
    },
    Type {
        name: "SourceWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SourceWrapper {
    metadata@1: WriteMetadata
    value@2: Source
}
"####,
        holds: &["WriteMetadata", "Source"],
    },
    Type {
        name: "Space",
        entity: Some(8),
        linked: true,
        split: false,
        text: r####"// There is no space 0. Cluster resources are in no space. Creation reserves the first pending CustodialKey
// in the same block. An entitled custodian initiates its mint later. A
// custody scope names the space by its number alone, so an entitlement of
// the control state can name a space that is gone, and then covers nothing.
type Space {
    id@1: u64
    name@2: string
    law builtin_space_not_updated (Instance): The default space (1) cannot be
        updated.
    law builtin_space_undeletable (Instance): The default space (1) cannot be
        deleted.
    law space_name (Entity)
    law delete_needs_unused (Global): Deletion requires the removal of local
        grants, templates, service accounts, sources, deployments,
        publications, network policies, files and directories. No
        DomainAllocation, NodeAccessPolicy or cluster Source may still select
        this space by ID. An external connectivity reference does not prevent
        deletion.
    law permissions (Access): A Space is visible to a viewer if and only if
        the viewer holds space.manage, holds space_administration.recover as a
        person or, after delegation and denies, holds at least one permission
        on an entity in that space. A permission covering future entities
        counts even when the space is empty. Visibility of the Space grants no
        access to its contents. The space register belongs to the cluster.
        Creating, updating or deleting a Space requires space.manage. The
        first administrator is appointed by a separate SpaceGrant.
}
"####,
        holds: &[],
    },
    Type {
        name: "SpaceGrant",
        entity: Some(57),
        linked: true,
        split: false,
        text: r####"type SpaceGrant {
    id@1: u64
    space_id@2: u64
    name@3: ?string
    disabled@4: bool
    subjects@5: oneof { AuthzExactUsers@1: AuthzExactUsers | AuthzAllUsers@2: AuthzAllUsers | AuthzExactServiceAccounts@3: AuthzExactServiceAccounts | AuthzExactClusterServiceAccounts@4: AuthzExactClusterServiceAccounts }
    terms@6: SpaceGrantTerms
    law one_space (Instance)
    law grant_name (Entity)
    law scope (Global): A cluster account may be a subject in any space. Every
        named space account and deployment belongs to the grant's space,
        including targets in a template binding. Each named source is local or
        cluster-owned. Adding an exact source target requires availability to
        this space. Withdrawal leaves an existing binding inactive for that
        source. Only a user may hold space_access.manage. A template must be
        shared or belong to this space.
    law write (Access): A user requires space_access.manage in this space to
        create a grant and also space_access.view there to update or delete
        one. The only exception is the appointment described by recovery.
    law recovery (Access): A user acting in person with
        space_administration.recover may create an enabled SpaceGrant for one
        approved user, including themselves, binding the built-in space_admin
        template without target restrictions. This grants no authority for
        other mutations in the same write.
    law view (Access): A subject views each grant selecting it. Other reads
        require space_access.view in this space.
}
"####,
        holds: &[
            "AuthzExactUsers",
            "AuthzAllUsers",
            "AuthzExactServiceAccounts",
            "AuthzExactClusterServiceAccounts",
            "SpaceGrantTerms",
        ],
    },
    Type {
        name: "SpaceGrantTemplate",
        entity: Some(59),
        linked: true,
        split: false,
        text: r####"// A shared definition is cluster-managed. A local definition is
// visible and bindable only in its own space. Only SpaceGrant binds
// either form. The binding always supplies exactly one space.
type SpaceGrantTemplate {
    id@1: u64
    space_id@2: ?u64
    name@3: string
    builtin@4: SpaceGrantTemplate.SpaceTemplateBuiltin
    spec@5: SpaceRules
    law builtin_reserved (Instance): Only bootstrap creates SpaceAdmin, the
        shared space_admin template at ID 1. It grants a person
        space_access.view and space_access.manage and all permissions of the
        network_policy, service_account, space_source, source, secret,
        plain_value and asset families plus deployment.view,
        deployment.view_logs, deployment.write, deployment.delete and
        deployment.manage_ingress in the binding space. None is delegated to
        agents.
    law fixed (Instance)
    law builtin_read_only (Instance)
    law builtin_undeletable (Instance)
    law template_name (Entity)
    law local_targets (Global): Shared templates have no exact target
        selectors. A local template can name only local deployments, local
        service accounts and local or cluster sources.
    law retained (Global): No SpaceGrant binds this template.
    law permissions (Access): Viewing requires the applicable access view
        permission or a visible binding. A person with
        space_administration.recover can also see the built-in SpaceAdmin
        definition. Creation requires manage and an update or deletion
        requires view and manage. Use cluster_access for shared definitions
        and space_access in the owning space otherwise.
}
"####,
        holds: &["SpaceGrantTemplate.SpaceTemplateBuiltin", "SpaceRules"],
    },
    Type {
        name: "SpaceGrantTemplate.SpaceTemplateBuiltin",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum SpaceGrantTemplate.SpaceTemplateBuiltin { None=1, SpaceAdmin=2 }
"####,
        holds: &[],
    },
    Type {
        name: "SpaceGrantTemplateWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SpaceGrantTemplateWrapper {
    metadata@1: WriteMetadata
    value@2: SpaceGrantTemplate
}
"####,
        holds: &["WriteMetadata", "SpaceGrantTemplate"],
    },
    Type {
        name: "SpaceGrantTerms",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SpaceGrantTerms {
    grant@1: oneof { SpaceRules@1: SpaceRules | SpaceTemplateBinding@2: SpaceTemplateBinding }
}
"####,
        holds: &["SpaceRules", "SpaceTemplateBinding"],
    },
    Type {
        name: "SpaceGrantWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SpaceGrantWrapper {
    metadata@1: WriteMetadata
    value@2: SpaceGrant
}
"####,
        holds: &["WriteMetadata", "SpaceGrant"],
    },
    Type {
        name: "SpaceRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SpaceRule {
    effect@1: oneof { AuthzAllow@1: AuthzAllow | AuthzDeny@2: AuthzDeny }
    kind@2: oneof { AuthzDeploymentRule@1: AuthzDeploymentRule | AuthzSecretRule@2: AuthzSecretRule | AuthzPlainValueRule@3: AuthzPlainValueRule | AuthzAssetRule@4: AuthzAssetRule | AuthzNetworkPolicyRule@5: AuthzNetworkPolicyRule | AuthzServiceAccountRule@6: AuthzServiceAccountRule | AuthzCustodyRule@14: AuthzCustodyRule | AuthzSpaceAccessRule@15: AuthzSpaceAccessRule | AuthzSpaceSourceRule@18: AuthzSpaceSourceRule | AuthzSourceRule@19: AuthzSourceRule }
    law permissions_stated_once (Value): Each rule lists one or more distinct
        permissions.
    law administration (Value)
}
"####,
        holds: &[
            "AuthzAllow",
            "AuthzDeny",
            "AuthzDeploymentRule",
            "AuthzSecretRule",
            "AuthzPlainValueRule",
            "AuthzAssetRule",
            "AuthzNetworkPolicyRule",
            "AuthzServiceAccountRule",
            "AuthzCustodyRule",
            "AuthzSpaceAccessRule",
            "AuthzSpaceSourceRule",
            "AuthzSourceRule",
        ],
    },
    Type {
        name: "SpaceRules",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SpaceRules {
    rules@1: []SpaceRule
    law rules_not_empty (Value)
}
"####,
        holds: &["SpaceRule"],
    },
    Type {
        name: "SpaceServiceAccount",
        entity: Some(32),
        linked: true,
        split: false,
        text: r####"// An instance acts as the account named by its pinned deployment
// version. The account has no independent credential.
type SpaceServiceAccount {
    id@1: u64
    name@2: string
    space_id@3: u64
    law fixed_space (Instance)
    law service_account_name (Entity)
    law delete_needs_unused (Global): No Deployment in use, SpaceGrant or
        local SpaceGrantTemplate names the account. Historical sessions do not
        prevent deletion.
    law permissions (Access): Viewing requires service_account.view. Creating
        requires service_account.manage. Updating or deleting requires both in
        the owning space. An account holds view and run_as on itself.
}
"####,
        holds: &[],
    },
    Type {
        name: "SpaceServiceAccountWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SpaceServiceAccountWrapper {
    metadata@1: WriteMetadata
    value@2: SpaceServiceAccount
}
"####,
        holds: &["WriteMetadata", "SpaceServiceAccount"],
    },
    Type {
        name: "SpaceTemplateBinding",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Optional target lists narrow the corresponding family of a reusable
// template to resources chosen in this binding's space.
type SpaceTemplateBinding {
    template_id@1: u64
    deployments@2: ?AuthzDeploymentValues
    service_accounts@3: ?AuthzServiceAccountValues
    sources@4: ?AuthzSourceValues
    law applicable_targets (Global): A target list is permitted only for a
        family present in the template. Intersect it with each rule's targets
        in that family. An empty intersection covers nothing.
}
"####,
        holds: &[
            "AuthzDeploymentValues",
            "AuthzServiceAccountValues",
            "AuthzSourceValues",
        ],
    },
    Type {
        name: "SpaceWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SpaceWrapper {
    metadata@1: WriteMetadata
    value@2: Space
}
"####,
        holds: &["WriteMetadata", "Space"],
    },
    Type {
        name: "Stale",
        entity: None,
        linked: false,
        split: false,
        text: r####"// An entity is not at the version before the one stated.
type Stale {
    mutations@1: []u32
}
"####,
        holds: &[],
    },
    Type {
        name: "StandbyAssignment",
        entity: None,
        linked: false,
        split: false,
        text: r####"type StandbyAssignment {
    id@1: u32
    principal_id@2: u32
    law fixed_principal (Instance)
    law one_per_principal (Entity)
}
"####,
        holds: &[],
    },
    Type {
        name: "StoredContent",
        entity: None,
        linked: false,
        split: false,
        text: r####"type StoredContent {
    sha256@1: [32]u8
    size_bytes@2: u64
    content_id@3: u64
    expires_at@4: i64
}
"####,
        holds: &[],
    },
    Type {
        name: "StreamHead",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A branch head commits to its ordered history and its materialised state.
// For the branch tag (core 3 or reported 4), select writes affecting it.
// Each selected write contributes its global position and the hash of
// the entire event, including the other partition in a mixed write.
// The history hash covers the previous hash, branch tag, block number,
// time and ordered contributions. See §8 of the protocol for the bytes.
// An untouched branch keeps its previous head.
type StreamHead {
    hash@2: [32]u8
    // Commits to retained versions, write metadata, next IDs and prune
    // counts. Projections have no separate root.
    state_root@3: [32]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "StringSetting",
        entity: None,
        linked: false,
        split: false,
        text: r####"type StringSetting {
    value@1: oneof { string@1: string | PlainValueRef@2: PlainValueRef }
}
"####,
        holds: &["PlainValueRef"],
    },
    Type {
        name: "SuggestedGrant",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Invitations suggest terms only. Every eventual grant is a separate
// create for the approved user, checked at the time of approval.
type SuggestedGrant {
    suggestion@1: oneof { ClusterGrantTerms@1: ClusterGrantTerms | SuggestedSpaceGrant@2: SuggestedGrant.SuggestedSpaceGrant }
}
"####,
        holds: &["ClusterGrantTerms", "SuggestedGrant.SuggestedSpaceGrant"],
    },
    Type {
        name: "SuggestedGrant.SuggestedSpaceGrant",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SuggestedGrant.SuggestedSpaceGrant {
    space_id@1: u64
    terms@2: SpaceGrantTerms
}
"####,
        holds: &["SpaceGrantTerms"],
    },
    Type {
        name: "SystemConfig",
        entity: Some(14),
        linked: true,
        split: true,
        text: r####"type SystemConfig {
    // Always 1. The singleton needs no key. The field stays so that the
    // stored bytes of a SystemConfig do not change.
    id@1: u8
    settings@2: SystemConfig.ClusterSettings
    network_ula_prefix@3: [6]u8
    // Selected at genesis for every scope.
    custody_suite@4: CustodySuite
    law listeners_disjoint (Value): The public and cluster listeners may use
        the same port only if their address sets are disjoint. AnyAddress
        overlaps both families. A wildcard of one family overlaps every
        address of that family. Two specific addresses overlap exactly when
        equal.
    law locally_assigned_ula (Value)
    law never_deleted (Instance)
    law fixed_after_creation (Instance)
    law host_kind_fixed (Instance): An update cannot change settings.host from
        one alternative to the other.
    law system_credentials (Global): SystemConfig may pin only system secrets
        with purpose Administrator. They are sealed to the leader scope, which
        the leader opens itself.
    law permissions (Access): Viewing SystemConfig requires cluster.view. A
        client update requires cluster.view and cluster.configure. This
        includes changing retention on a SelfHosted cluster.
    law managed_retention (Access): On ManagedHost the provider supplies
        retention at provisioning. Client writes must preserve it. Only the
        primary acting for the provider may change it, by a logged
        System.SetManagedRetention update that changes only
        settings.retention. Plans and service limits stay outside the cluster.
}
"####,
        holds: &["SystemConfig.ClusterSettings", "CustodySuite"],
    },
    Type {
        name: "SystemConfig.ClusterSettings",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings {
    // Where asset content is stored. An AssetContent states the version
    // of the settings that locates its copy.
    assets@2: oneof { HostStore@1: HostStore | S3Target@2: S3Target }  [redacted partition]
    auth@3: SystemConfig.ClusterSettings.AuthSettings
    // Logs and metrics stay on the producing node. With ArchiveOn a
    // node also sends sealed chunks to the selected store when it
    // provides an archive destination.
    archive@4: oneof { ArchiveOff@1: SystemConfig.ClusterSettings.ArchiveOff | ArchiveOn@2: SystemConfig.ClusterSettings.ArchiveOn }  [redacted partition]
    // Who runs the listeners, the Web UI certificate and the backup of
    // the cluster. ManagedHost: a service that hosts the cluster beside
    // others, from a configuration of its own that the cluster does not
    // hold. SelfHosted: the primary of the cluster, from the settings
    // stated here. Genesis states the alternative.
    host@5: oneof { ManagedHost@1: SystemConfig.ClusterSettings.ManagedHost | SelfHosted@2: SystemConfig.ClusterSettings.SelfHosted }
    // The effective policy for both hosting modes. Changing it affects
    // eligibility at the next System.Prune. See materialised/retention.dm.
    retention@6: RetentionPolicy
    discovery@7: ?Discovery
}
"####,
        holds: &[
            "HostStore",
            "S3Target",
            "SystemConfig.ClusterSettings.AuthSettings",
            "SystemConfig.ClusterSettings.ArchiveOff",
            "SystemConfig.ClusterSettings.ArchiveOn",
            "SystemConfig.ClusterSettings.ManagedHost",
            "SystemConfig.ClusterSettings.SelfHosted",
            "RetentionPolicy",
            "Discovery",
        ],
    },
    Type {
        name: "SystemConfig.ClusterSettings.ArchiveOff",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.ArchiveOff {
}
"####,
        holds: &[],
    },
    Type {
        name: "SystemConfig.ClusterSettings.ArchiveOn",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.ArchiveOn {
    // A chunk states the version of the settings that locates
    // its copy.
    store@1: oneof { HostStore@1: HostStore | S3Target@2: S3Target }
}
"####,
        holds: &["HostStore", "S3Target"],
    },
    Type {
        name: "SystemConfig.ClusterSettings.AuthSettings",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.AuthSettings {
    // Canonical browser origin, independent of proxy and listener
    // addresses. Its DNS hostname is the passkey relying party ID.
    // A change requires a permanent signing key in both modes
    // and revokes every live passkey. Absent disables passkeys.
    public_origin@2: ?string
}
"####,
        holds: &[],
    },
    Type {
        name: "SystemConfig.ClusterSettings.ManagedHost",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.ManagedHost {
}
"####,
        holds: &[],
    },
    Type {
        name: "SystemConfig.ClusterSettings.SelfHosted",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.SelfHosted {
    // The listener that everything outside the cluster
    // connects to: the browser and other clients, agents,
    // instance sessions, node enrolment and file transfers.
    public@1: SystemConfig.ClusterSettings.SelfHosted.PublicListener
    // The listener of the members of the cluster, with mutual
    // TLS.
    cluster@2: SystemConfig.ClusterSettings.SelfHosted.ClusterListener
    // BackupOn: the primary sends the blocks of the write log
    // to a bucket, which is then the store of the host.
    backup@3: oneof { BackupOff@1: SystemConfig.ClusterSettings.SelfHosted.BackupOff | BackupOn@2: SystemConfig.ClusterSettings.SelfHosted.BackupOn }  [redacted partition]
    // on: asset content that a bucket holds is kept on the disk
    // of the primary too
    keep_local_copy@4: BoolSetting  [redacted partition]
}
"####,
        holds: &[
            "SystemConfig.ClusterSettings.SelfHosted.PublicListener",
            "SystemConfig.ClusterSettings.SelfHosted.ClusterListener",
            "SystemConfig.ClusterSettings.SelfHosted.BackupOff",
            "SystemConfig.ClusterSettings.SelfHosted.BackupOn",
            "BoolSetting",
        ],
    },
    Type {
        name: "SystemConfig.ClusterSettings.SelfHosted.BackupOff",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.SelfHosted.BackupOff {
}
"####,
        holds: &[],
    },
    Type {
        name: "SystemConfig.ClusterSettings.SelfHosted.BackupOn",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.SelfHosted.BackupOn {
    // The bucket of the write log. Its path is the
    // prefix of the block files.
    target@1: S3Target
    // prefix of the asset content that the host store
    // holds
    assets_path@2: StringSetting
    // prefix of the chunks that the host store holds
    archive_path@3: StringSetting
}
"####,
        holds: &["S3Target", "StringSetting"],
    },
    Type {
        name: "SystemConfig.ClusterSettings.SelfHosted.ClusterListener",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.SelfHosted.ClusterListener {
    listen@1: ListenAddress
}
"####,
        holds: &["ListenAddress"],
    },
    Type {
        name: "SystemConfig.ClusterSettings.SelfHosted.PublicListener",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.SelfHosted.PublicListener {
    listen@1: ListenAddress
    // Names on the LocalCa or Acme certificate.
    hostnames@2: StringSetting
    // PlainHttp: no TLS, for a local or an evaluation install;
    // passkeys use localhost. LocalCa: a certificate issued
    // by a CA that the primary makes and serves for
    // download.
    tls@3: oneof { PlainHttp@1: SystemConfig.ClusterSettings.SelfHosted.PublicListener.PlainHttp | LocalCa@2: SystemConfig.ClusterSettings.SelfHosted.PublicListener.LocalCa | CertificateSecret@3: SystemConfig.ClusterSettings.SelfHosted.PublicListener.CertificateSecret | Acme@4: SystemConfig.ClusterSettings.SelfHosted.PublicListener.Acme }
}
"####,
        holds: &[
            "ListenAddress",
            "StringSetting",
            "SystemConfig.ClusterSettings.SelfHosted.PublicListener.PlainHttp",
            "SystemConfig.ClusterSettings.SelfHosted.PublicListener.LocalCa",
            "SystemConfig.ClusterSettings.SelfHosted.PublicListener.CertificateSecret",
            "SystemConfig.ClusterSettings.SelfHosted.PublicListener.Acme",
        ],
    },
    Type {
        name: "SystemConfig.ClusterSettings.SelfHosted.PublicListener.Acme",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.SelfHosted.PublicListener.Acme {
    email@1: StringSetting  [redacted partition]
}
"####,
        holds: &["StringSetting"],
    },
    Type {
        name: "SystemConfig.ClusterSettings.SelfHosted.PublicListener.CertificateSecret",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.SelfHosted.PublicListener.CertificateSecret {
    // a PEM bundle of the certificate and its key
    bundle@1: SecretRef
}
"####,
        holds: &["SecretRef"],
    },
    Type {
        name: "SystemConfig.ClusterSettings.SelfHosted.PublicListener.LocalCa",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.SelfHosted.PublicListener.LocalCa {
}
"####,
        holds: &[],
    },
    Type {
        name: "SystemConfig.ClusterSettings.SelfHosted.PublicListener.PlainHttp",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.SelfHosted.PublicListener.PlainHttp {
}
"####,
        holds: &[],
    },
    Type {
        name: "SystemConfigWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfigWrapper {
    metadata@1: WriteMetadata
    value@2: SystemConfig
}
"####,
        holds: &["WriteMetadata", "SystemConfig"],
    },
    Type {
        name: "SystemSecretPurpose",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum SystemSecretPurpose { Administrator=1, SourceCredential=2, WorkloadCaCertificate=3, WorkloadCaKey=4, IngressCertificate=5 }
"####,
        holds: &[],
    },
    Type {
        name: "TimeRange",
        entity: None,
        linked: false,
        split: false,
        text: r####"type TimeRange {
    start@1: ?i64
    end@2: ?i64
}
"####,
        holds: &[],
    },
    Type {
        name: "TransferRequest",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A donor receives the signed request and the attempt binding, never
// the offset of the receiver.
type TransferRequest {
    custody@1: CustodyKeyContext
    source@2: CustodySource
    request@3: KeyRequest
    join_id@4: [32]u8
}
"####,
        holds: &["CustodyKeyContext", "CustodySource", "KeyRequest"],
    },
    Type {
        name: "TransferTicket",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Single-use agreement for an out-of-band transfer. The token is opaque.
type TransferTicket {
    token@1: string
    size_bytes@2: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "User",
        entity: Some(9),
        linked: true,
        split: true,
        text: r####"// An invite or recovery sets credentials before the user awaits approval.
// Only Active users can sign in, use sessions or manage their account.
// UnapprovedLocked and RecoveringLocked users have no access until a cluster
// admin approves them. Recovery preserves grants and ends existing sessions.
// Every user has a UserProfile keyed by the same ID. Rejecting a user
// releases the profile's name and email. Both records remain in history.
// See docs/engineering/auth.md.
// A passkey of the user is a UserKey record. This record holds the
// WebAuthn user handle, which every passkey of the user is registered under.
type User {
    id@1: u64
    web_authn_id@3: bytes  [redacted partition]
    status@6: User.UserStatus
    // the invite the user followed
    invite@7: ?u64
    law unapproved_followed_an_invite (Value)
    law not_unapproved_again (Instance)
    law fixed_after_creation (Instance)
    law rejected_from_unapproved (Instance)
    law rejected_is_final (Instance)
    law never_deleted (Instance)
    law view (Access): A User views itself. Viewing another User requires
        user.view. Viewing another User that is not Active requires a cluster
        admin as well. Only the owner in person and cluster administrators in
        person see the WebAuthn handle in the viewer. A validated recovery
        link separately grants access to the target User, including the
        handle.
}
"####,
        holds: &["User.UserStatus"],
    },
    Type {
        name: "User.UserStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum User.UserStatus { Active=1, UnapprovedLocked=2, RecoveringLocked=3, Rejected=4 }
"####,
        holds: &[],
    },
    Type {
        name: "UserInvite",
        entity: Some(27),
        linked: true,
        split: true,
        text: r####"// A link that whoever holds it follows to create a user. The user is locked
// until a cluster admin approves it. See
// docs/engineering/auth.md.
//
// - An invite is created by a cluster admin, as an ordinary write.
// - The create of a user who follows the invite is authored by the invite,
// and the next primary event in the same block counts that use.
// - max_uses and expires_at are checked by the rule that accepts the create
// of a user, so every holder of core enforces them.
// - grants is what the approver is offered for a user of the invite. It
// gives nothing: the approval is the write that gives a grant. A
// suggestion has the shape of a grant, with the same references. On an
// invite a reference means less than on a grant: what it names exists
// when the grants are written, and the invite does not hold it. A space,
// a deployment, a service account or a grant template that a suggestion
// names may be deleted or changed later, and no delete law lists an
// invite. The suggestion is then not offered.
// - The administrator signs a
// UserInviteKey create for each copy. Registration records the create
// without consuming a use. The private seed stays in the URL fragment.
// - A create states a max_uses of 1 to 1000.
type UserInvite {
    id@1: u64
    label@2: ?string  [redacted partition]
    // absent on an invite of a release up to v0.0.644
    max_uses@3: ?u32
    // the users created with the invite
    uses@4: u32
    expires_at@5: i64
    status@6: UserInvite.UserInviteStatus
    grants@7: []SuggestedGrant
    law uses_within_limit (Value)
    law uses_only_grow (Instance)
    law revoked_once (Instance)
    law never_deleted (Instance)
    law fixed_after_creation (Instance)
    law permissions (Access): Only a cluster admin views, creates or revokes a
        UserInvite.
}
"####,
        holds: &["UserInvite.UserInviteStatus", "SuggestedGrant"],
    },
    Type {
        name: "UserInvite.UserInviteStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum UserInvite.UserInviteStatus { Active=1, Revoked=2 }
"####,
        holds: &[],
    },
    Type {
        name: "UserInviteKey",
        entity: Some(47),
        linked: true,
        split: false,
        text: r####"// One copy of a UserInvite link. The issuer registers the public key before sharing the URL.
// Expiry or revocation of the temporary signing key leaves copies valid.
// Each use requires the active permanent credential, active user and open parent.
type UserInviteKey {
    id@1: u64
    invite_id@2: u64
    issuer_signing_key_id@3: u64
    public_key@4: [32]u8
    law issuer (Access): Only a live cluster administrator's own
        UserSigningKey can sign this create. Each use rechecks the user’s
        current authority and the parent policy.
    law unique_copy (Global): The public key must be unique across
        UserInviteKey, UserRecoveryKey, NodeInviteKey and
        AgentSessionInviteKey records, including spent and expired copies.
    law immutable_key (Instance)
    law permanent (Instance)
}
"####,
        holds: &[],
    },
    Type {
        name: "UserInviteWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type UserInviteWrapper {
    metadata@1: WriteMetadata
    value@2: UserInvite
}
"####,
        holds: &["WriteMetadata", "UserInvite"],
    },
    Type {
        name: "UserKey",
        entity: Some(44),
        linked: true,
        split: false,
        text: r####"// A permanent verification credential. Its ID and binding survive revocation.
// A root or admission signature endorses the initial set.
// On upgrade the accepted prefix supplies the live permanent keys.
// Registering a further key requires a fresh proof by a live key of this user.
// WebAuthn, Ed25519 and P-256 keys can authenticate a fresh session.
// A signing phrase derives an Ed25519 key locally. Only the public key
// is recorded. A public origin is required only for WebAuthn.
type UserKey {
    id@1: u64
    user_id@2: u64
    material@3: oneof { WebAuthnKey@1: UserKey.WebAuthnKey | ExternalSigningKey@2: UserKey.ExternalSigningKey | P256SigningKey@3: UserKey.P256SigningKey }
    status@4: UserKey.UserKeyStatus
    // A name the account page shows. No one types it.
    label@5: string
    law binding (Instance)
    law revoke_once (Instance)
    law permanent (Instance)
    law credential_id (Entity)
    law retain_signing_key (Global): In both modes, RevokeUserKey must leave
        at least one other active permanent UserKey for the author. Passkeys
        and native keys both count.
}
"####,
        holds: &[
            "UserKey.WebAuthnKey",
            "UserKey.ExternalSigningKey",
            "UserKey.P256SigningKey",
            "UserKey.UserKeyStatus",
        ],
    },
    Type {
        name: "UserKey.ExternalSigningKey",
        entity: None,
        linked: false,
        split: false,
        text: r####"type UserKey.ExternalSigningKey {
    public_key@1: [32]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "UserKey.P256SigningKey",
        entity: None,
        linked: false,
        split: false,
        text: r####"type UserKey.P256SigningKey {
    public_key@1: [65]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "UserKey.UserKeyStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum UserKey.UserKeyStatus { Active=1, Revoked=2 }
"####,
        holds: &[],
    },
    Type {
        name: "UserKey.WebAuthnKey",
        entity: None,
        linked: false,
        split: false,
        text: r####"type UserKey.WebAuthnKey {
    credential_id@1: bytes
    // Uncompressed SEC1 point for ES256.
    public_key@2: bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "UserProfile",
        entity: Some(66),
        linked: true,
        split: true,
        text: r####"// A user's name and email have their own version, independent of account
// status and credentials. A rejected user's profile remains readable under
// the same access rules as the account.
type UserProfile {
    user_id@1: u64
    name@2: ?string  [redacted partition]
    email@4: ?string  [redacted partition]
    law fixed_after_creation (Instance)
    law never_deleted (Instance)
    law paired (Global): Create exactly one UserProfile immediately after its
        User in the same write, using the assigned user ID. Both records start
        at version 1 and then advance independently.
    law user_name (Global): A name, when present, is unique among profiles of
        users whose status is not Rejected.
    law user_email (Global): An email, when present, is unique among profiles
        of users whose status is not Rejected.
    law rename (Access): Only an active user acting in person may update their
        own UserProfile through EntityWrites. A rename changes only the name
        and supplies a nonempty, trimmed name.
    law view (Access): A viewer receives a UserProfile exactly when it may
        view the corresponding User.
}
"####,
        holds: &[],
    },
    Type {
        name: "UserProfileWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type UserProfileWrapper {
    metadata@1: WriteMetadata
    value@2: UserProfile
}
"####,
        holds: &["WriteMetadata", "UserProfile"],
    },
    Type {
        name: "UserRecovery",
        entity: Some(28),
        linked: true,
        split: false,
        text: r####"// A single-use recovery link for one account. Signed redemption replaces
// the user's permanent keys and sets RecoveringLocked until approval.
// The leader closes sessions and revokes open agent
// invites through System.EndSessions in the same block. Grants survive.
// See docs/engineering/auth.md.
//
// - A recovery is created by a cluster admin, as an ordinary write.
// - The administrator signs a
// UserRecoveryKey create for each copy. Registration records the create
// without consuming a use. The private seed stays in the URL fragment.
type UserRecovery {
    id@1: u64
    user_id@2: u64
    expires_at@3: i64
    status@4: UserRecovery.UserRecoveryStatus
    law revoked_once (Instance)
    law redeemed_once (Instance)
    law never_deleted (Instance)
    law fixed_after_creation (Instance)
    law permissions (Access): Only a cluster admin views, creates or revokes a
        UserRecovery.
}
"####,
        holds: &["UserRecovery.UserRecoveryStatus"],
    },
    Type {
        name: "UserRecovery.UserRecoveryStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum UserRecovery.UserRecoveryStatus { Active=1, Revoked=2, Redeemed=3 }
"####,
        holds: &[],
    },
    Type {
        name: "UserRecoveryKey",
        entity: Some(48),
        linked: true,
        split: false,
        text: r####"// One copy of a UserRecovery link. The issuer registers the public key before sharing the URL.
// Expiry or revocation of the temporary signing key leaves copies valid.
// Each use requires the active permanent credential, active user and open parent.
type UserRecoveryKey {
    id@1: u64
    recovery_id@2: u64
    issuer_signing_key_id@3: u64
    public_key@4: [32]u8
    target_user_id@5: u64
    law issuer (Access): Only a live cluster administrator's own
        UserSigningKey can sign this create. Each use rechecks the user’s
        current authority and the parent policy.
    law unique_copy (Global): The public key must be unique across
        UserInviteKey, UserRecoveryKey, NodeInviteKey and
        AgentSessionInviteKey records, including spent and expired copies.
    law immutable_key (Instance)
    law permanent (Instance)
}
"####,
        holds: &[],
    },
    Type {
        name: "UserRecoveryWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type UserRecoveryWrapper {
    metadata@1: WriteMetadata
    value@2: UserRecovery
}
"####,
        holds: &["WriteMetadata", "UserRecovery"],
    },
    Type {
        name: "UserSession",
        entity: Some(18),
        linked: true,
        split: true,
        text: r####"// Read authentication lives in reported. A signed core write carries
// its own authority and never needs this record for replay.
type UserSession {
    id@1: u64
    session_id@2: string
    user_id@3: u64
    lifetime@4: i64
    status@5: UserSession.UserSessionStatus
    requesting_address@6: string  [redacted partition]
    user_agent@7: string  [redacted partition]
    token_hash@8: ?bytes  [redacted partition]
    // The permanent key used to sign in. Absent on some migrated sessions.
    user_key_id@9: ?u64
    law lifetime_bound (Value)
    law revoked_once (Instance)
    law never_deleted (Instance)
    law fixed_after_creation (Instance)
    law user_session_id (Entity)
    law user_active_at_creation (Global): Creating a UserSession requires its
        user to be Active.
    law owner (Access): A UserSession is owned by its user. Only that user
        (themselves and not their agent) views or revokes it.
}
"####,
        holds: &["UserSession.UserSessionStatus"],
    },
    Type {
        name: "UserSession.UserSessionStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum UserSession.UserSessionStatus { Active=1, Revoked=2 }
"####,
        holds: &[],
    },
    Type {
        name: "UserSessionWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type UserSessionWrapper {
    metadata@1: WriteMetadata
    value@2: UserSession
}
"####,
        holds: &["WriteMetadata", "UserSession"],
    },
    Type {
        name: "UserSigningKey",
        entity: Some(45),
        linked: true,
        split: false,
        text: r####"// Temporary Ed25519 write authority. The authorising proof travels on
// the create. The lifetime is independent of read access.
// Revoking the parent invalidates every child immediately.
type UserSigningKey {
    id@1: u64
    user_id@2: u64
    user_key_id@3: u64
    public_key@5: [32]u8
    lifetime@6: i64
    status@7: UserSigningKey.UserSigningKeyStatus
    law lifetime_bound (Value)
    law binding (Instance)
    law revoke_once (Instance)
    law permanent (Instance)
}
"####,
        holds: &["UserSigningKey.UserSigningKeyStatus"],
    },
    Type {
        name: "UserSigningKey.UserSigningKeyStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum UserSigningKey.UserSigningKeyStatus { Active=1, Revoked=2 }
"####,
        holds: &[],
    },
    Type {
        name: "UserWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type UserWrapper {
    metadata@1: WriteMetadata
    value@2: User
}
"####,
        holds: &["WriteMetadata", "User"],
    },
    Type {
        name: "VaultDirectory",
        entity: Some(10),
        linked: true,
        split: true,
        text: r####"type VaultDirectory {
    id@1: u64
    space_id@2: u64
    key@3: string  [redacted partition]
    parent_id@4: ?u64
    law not_own_parent (Value)
    law fixed_after_creation (Instance)
    law parent_in_space (Entity)
    law vault_directory_sibling_key (Entity)
    law no_parent_cycle (Entity): Following parent_id from a directory never
        reaches the directory again.
    law delete_needs_empty (Global): Deleting a VaultDirectory requires it to
        be empty: no Secret, no PlainValue and no VaultDirectory is in it.
    law permissions (Access): A VaultDirectory takes the secret permissions or
        the plain value permissions of its space. Viewing one requires
        secret.view or plain_value.view. Creating one requires secret.write or
        plain_value.write. Updating one requires secret.view and secret.write,
        or plain_value.view and plain_value.write. Deleting one requires
        secret.view and secret.delete, or plain_value.view and
        plain_value.delete.
}
"####,
        holds: &[],
    },
    Type {
        name: "VaultDirectoryWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type VaultDirectoryWrapper {
    metadata@1: WriteMetadata
    value@2: VaultDirectory
}
"####,
        holds: &["WriteMetadata", "VaultDirectory"],
    },
    Type {
        name: "VerificationLevel",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Workers that replay history derive their projection from scoped records.
// All operational replay authenticates the history from genesis.
enum VerificationLevel { Projection=1, Entities=3 }
"####,
        holds: &[],
    },
    Type {
        name: "VerificationPolicy",
        entity: None,
        linked: false,
        split: false,
        text: r####"type VerificationPolicy {
    write_trust@1: VerificationPolicy.WriteTrust
    worker_minimum@2: VerificationLevel
    // Whether the leader may supply worker projections directly.
    leader_projections@3: bool
}
"####,
        holds: &["VerificationPolicy.WriteTrust", "VerificationLevel"],
    },
    Type {
        name: "VerificationPolicy.WriteTrust",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum VerificationPolicy.WriteTrust { TrustedLeader=1, VerifiedWrites=2 }
"####,
        holds: &[],
    },
    Type {
        name: "Version",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Version {
    id@1: string
    label@2: string
    author@3: string
    time@4: i64
}
"####,
        holds: &[],
    },
    Type {
        name: "VersionQuery",
        entity: None,
        linked: false,
        split: false,
        text: r####"type VersionQuery {
    deployment_id@1: u64
    selected_branch@2: ?string
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerCore.CoreCounts.CoreEntityCounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerCore.CoreCounts.CoreEntityCounts {
    total@1: u64
    pruned@2: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerCore.CoreCounts.DeploymentCounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerCore.CoreCounts.DeploymentCounts {
    total@1: u64
    // not deleted
    reconciling@2: u64
    deleted@3: u64
    pruned@4: u64
    versions_total@5: u64
    // the current version of a deployment that is not deleted, and each
    // version an instance that is not final runs
    versions_reconciling@6: u64
    // any other version of a deleted deployment, the version that deleted
    // it included
    versions_deleted@7: u64
    versions_pruned@8: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerCore.CoreCounts.InstanceCounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerCore.CoreCounts.InstanceCounts {
    total@1: u64
    // not final. An instance of a deleted deployment that is not final is
    // reconciling: a node still runs it.
    reconciling@2: u64
    // final, of a deployment that is not deleted
    finalised@3: u64
    // final, of a deleted deployment
    deleted@4: u64
    pruned@5: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerCore.CoreCounts.NodeCounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerCore.CoreCounts.NodeCounts {
    total@1: u64
    // not evicted
    reconciling@2: u64
    evicted@3: u64
    pruned@4: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerCore.CoreCounts.ReconcilingEntityCounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerCore.CoreCounts.ReconcilingEntityCounts {
    total@1: u64
    reconciling@2: u64
    pruned@3: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerCore.CoreCounts.ValueCounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerCore.CoreCounts.ValueCounts {
    total@1: u64
    // a version of it is pinned
    reconciling@2: u64
    pruned@3: u64
    versions_total@4: u64
    // pinned: a deployment version counted in
    // DeploymentCounts.versions_reconciling names it, or the cluster
    // settings or a current Ingress do
    versions_reconciling@5: u64
    versions_pruned@6: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerMessage",
        entity: None,
        linked: true,
        split: false,
        text: r####"// What a viewer is sent: a browser, or the session of an agent.
//
// Viewer permissions govern these leaves independently of the log
// partitions. A member following redacted history receives CoreStreamFrame.
// A worker selecting Entities also receives its scoped full versions.
//
// A viewer holds a part of both disposable viewer forests,
// ViewerCore and ViewerReported. A block frame states that part, or
// the changes of one block to it, with a frame for each tree.
//
// - The part is cut by the scope of the viewer: the paths its grants and
// the node access policies let it take. The primary computes the scope
// and sends nothing outside it. No viewer takes a guard key record,
// a custody record or a chunk record.
// - The part holds the view state of a list and not the list. Where a tree
// holds more of a list than its view state, a descriptor states how many
// elements the list holds.
// - Viewer leaves omit secret contents.
// Owners in person receive the complete User and their session token
// hashes. An agent receives the hash of its own session only.
// An authorized viewer receives the link key with each invite or recovery.
// Asset views omit storage keys, archive settings and upload session bindings.
// - The block metadata includes the block seal. The paths have no
// separate hashes or inclusion proofs.
// - The receipt of a write is a BlockFrame with a core frame alone: the
// leaves the core tree holds for what the write touched, cut by the scope
// of the writer, at the block they were read at.
// One message of the stream of a viewer.
//
// - A connection opens with the sidecars and then the first block frame,
// which holds the whole part of the viewer.
// - A later message carries the block frame of a block that changes the
// part of the viewer, or one or more sidecars, or it is a heartbeat.
// - A sidecar is a value that is no part of a state tree. It is sent whole,
// replaces the one the viewer held, and has no block of its own.
type ViewerMessage {
    // nothing but block_seq changed
    heartbeat@1: bool
    // the block the viewer is now at. A message with a block frame states
    // the same number in it
    block_seq@2: i64
    block@3: ?BlockFrame
    // the backup of the write log to the bucket, as the replicator of the
    // leader states it, with the placement of the asset content. Sent to a
    // viewer who may view the cluster
    backup_status@4: ?ViewerMessage.BackupStatus
    // A message for each visible deployment targeted by an Ingress
    // the primary cannot serve as stated.
    ingress_diagnostics@5: ?ViewerMessage.IngressDiagnosticList
    // Only viewers with cluster.view receive this status.
    secrets_status@6: ?ViewerMessage.SecretsStatus
    // derived for the viewer from the node access policies: the spaces each
    // node the viewer takes may run, within the spaces the viewer takes
    node_access@7: ?ViewerMessage.NodeAccessList
}
"####,
        holds: &[
            "BlockFrame",
            "ViewerMessage.BackupStatus",
            "ViewerMessage.IngressDiagnosticList",
            "ViewerMessage.SecretsStatus",
            "ViewerMessage.NodeAccessList",
        ],
    },
    Type {
        name: "ViewerMessage.BackupStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerMessage.BackupStatus {
    // the Backup settings enable the backup
    configured@1: bool
    running@2: bool
    // the bucket holds every block of the log
    in_sync@3: bool
    // the last time an upload left the bucket with every block the log
    // held, epoch ms
    last_sync_at@4: ?i64
    error@5: string
    asset_pending@6: u32
    asset_target_s3@7: bool
    asset_error@8: string
    asset_keep_local@9: bool
    // the database file with its write-ahead log
    db_size_bytes@10: u64
    // the last block of the log
    local_block_seq@11: i64
    // the last block the bucket holds from block 1 with no gap
    remote_block_seq@12: i64
    // the storage format of the log, which names the directory of the
    // bucket the replicator writes
    format@13: u32
    // the directories of other formats the bucket holds
    other_formats@14: []u32
    // the files of the directory
    files@15: u32
    // epoch ms
    last_compaction_at@16: ?i64
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerMessage.IngressDiagnosticList",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerMessage.IngressDiagnosticList {
    items@1: []ViewerMessage.IngressDiagnosticList.IngressDiagnostic
}
"####,
        holds: &["ViewerMessage.IngressDiagnosticList.IngressDiagnostic"],
    },
    Type {
        name: "ViewerMessage.IngressDiagnosticList.IngressDiagnostic",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerMessage.IngressDiagnosticList.IngressDiagnostic {
    deployment_id@1: u64
    message@2: string
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerMessage.NodeAccessList",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerMessage.NodeAccessList {
    items@1: []ViewerMessage.NodeAccessList.NodeAccess
}
"####,
        holds: &["ViewerMessage.NodeAccessList.NodeAccess"],
    },
    Type {
        name: "ViewerMessage.NodeAccessList.NodeAccess",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerMessage.NodeAccessList.NodeAccess {
    node_id@1: u64
    run_deployment_spaces@2: []u64
    // Derived for visible nodes from the control state: the node is
    // bound to the principal of the LeaderAssignment, or of a
    // StandbyAssignment.
    leader@3: bool
    standby@4: bool
    principal_id@5: ?u32
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerMessage.SecretsStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerMessage.SecretsStatus {
    // the leader holds the current guard version
    unlocked@1: bool
    // The current guard version, absent while the vault is locked.
    guard_version@5: ?u32
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerReported.ReportedCounts.InstanceStatusCounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerReported.ReportedCounts.InstanceStatusCounts {
    total@1: u64
    // the latest status of an instance that is not final
    latest@2: u64
    // a status of a final instance of a deployment that is not deleted
    finalised@3: u64
    // a status of a final instance of a deleted deployment
    deleted@4: u64
    pruned@5: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerReported.ReportedCounts.NodeStatusCounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerReported.ReportedCounts.NodeStatusCounts {
    total@1: u64
    // the latest status of a node
    latest@2: u64
    pruned@3: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "ViewerReported.ReportedCounts.ReportedEntityCounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ViewerReported.ReportedCounts.ReportedEntityCounts {
    total@1: u64
    pruned@2: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "Violation",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A law that the write breaks, with the paths to the values that break it.
// A law that failed because of a mutation it does not bind has no path.
type Violation {
    law@1: LawIdentity
    paths@2: []Path
}
"####,
        holds: &["LawIdentity", "Path"],
    },
    Type {
        name: "WorkloadFilter",
        entity: None,
        linked: false,
        split: false,
        text: r####"type WorkloadFilter {
    deployment_id@1: ?u64
    node_id@2: ?u64
    version@3: ?u32
    instance_id@4: ?u64
    run@5: ?u32
    component@6: ?WorkloadFilter.NodeComponent
}
"####,
        holds: &["WorkloadFilter.NodeComponent"],
    },
    Type {
        name: "WorkloadFilter.NodeComponent",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum WorkloadFilter.NodeComponent { Agent=1, Net=2 }
"####,
        holds: &[],
    },
    Type {
        name: "WrappingKey",
        entity: None,
        linked: false,
        split: false,
        text: r####"type WrappingKey {
    scheme@1: WrappingKey.WrappingScheme
    public_key@2: bytes
    law key_length (Value)
}
"####,
        holds: &["WrappingKey.WrappingScheme"],
    },
    Type {
        name: "WrappingKey.WrappingScheme",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum WrappingKey.WrappingScheme { HpkeX25519=1, MlKem768X25519=2 }
"####,
        holds: &[],
    },
    Type {
        name: "WrappingKeyRef",
        entity: None,
        linked: false,
        split: false,
        text: r####"// One version of one wrapping recipient of the control state: the
// destination of a recovery copy. The version is the version of the
// WrappingRecipient entity, which advances when its key is replaced.
type WrappingKeyRef {
    recipient_id@1: u32
    version@2: u32
}
"####,
        holds: &[],
    },
    Type {
        name: "WrappingRecipient",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A destination of recovery copies. Its version is the version of its
// wrapping key: an update replaces the key.
type WrappingRecipient {
    id@1: u32
    wrapping_key@2: WrappingKey
}
"####,
        holds: &["WrappingKey"],
    },
    Type {
        name: "WriteMetadata",
        entity: None,
        linked: false,
        split: false,
        text: r####"// State trees retain acceptance and authorship. Proofs stay in the log.
type WriteMetadata {
    // Block position, global write position and leader acceptance time.
    acceptance@1: WriteMetadata.Acceptance
    // Event principal, session and author time with the resulting version.
    authorship@2: WriteMetadata.Authorship
}
"####,
        holds: &["WriteMetadata.Acceptance", "WriteMetadata.Authorship"],
    },
    Type {
        name: "WriteMetadata.Acceptance",
        entity: None,
        linked: false,
        split: false,
        text: r####"type WriteMetadata.Acceptance {
    block_seq@1: u64
    write_seq@2: u64
    time@3: i64
}
"####,
        holds: &[],
    },
    Type {
        name: "WriteMetadata.Authorship",
        entity: None,
        linked: false,
        split: false,
        text: r####"type WriteMetadata.Authorship {
    author_kind@1: AuthorKind
    author@2: u64
    session@3: ?oneof { UserSessionId@1: u64 | AgentSessionId@2: u64 | InstanceSessionId@3: u64 }
    version@4: u32
    time@5: i64
}
"####,
        holds: &["AuthorKind"],
    },
];

pub(crate) const OPERATIONS: &[Operation] = &[
    Operation {
        name: "Head",
        number: 1,
        text: r####"Head: operation 1, 65537 in a frame

Read the current committed sequence.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Empty         Processing
    Processing  primary  Result@2: CommittedHead  end
    Processing  primary  Refused@3: Failure       end

With the Python module
    reply = c.call("Head")
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Empty", "CommittedHead", "Failure"],
    },
    Operation {
        name: "ResumeSession",
        number: 2,
        text: r####"ResumeSession: operation 2, 65538 in a frame

Bind an existing session to an unauthenticated connection. Refuse a second
sign-in while any operation that binds a session is pending, including root
administrator creation and recovery.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Credential         Processing
    Processing  primary  Authenticated@2: SessionInfo  end
    Processing  primary  Refused@3: Failure            end

With the Python module
    reply = c.call("ResumeSession", {"secret": b''})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Credential", "SessionInfo", "Failure"],
    },
    Operation {
        name: "Logout",
        number: 3,
        text: r####"Logout: operation 3, 65539 in a frame

Clear the binding and subscription. The session remains valid for resumption
on another connection.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Empty    Processing
    Processing  primary  LoggedOut@2: Empty  end
    Processing  primary  Refused@3: Failure  end

With the Python module
    reply = c.call("Logout")
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Empty", "Failure"],
    },
    Operation {
        name: "Subscribe",
        number: 4,
        text: r####"Subscribe: operation 4, 65540 in a frame

Refuse if Subscribe or SubscribeState is opening, following or stopping on
this connection. Leave that exchange running. On success send the head first,
then matching sequences strictly above it in commit order. After Stop, accept
commits already in flight until Stopped. Logout also ends the stream. A Stop
crossing Stopped has no further effect.

Sequence: the state, who sends, the message, the state after
    start      you      Request@1: Follow            Opening
    Opening    primary  Subscribed@2: CommittedHead  Following
    Opening    primary  Refused@6: Failure           end
    Following  primary  Committed@3: u64             Following
    Following  you      Stop@4: Empty                Stopping
    Following  primary  Stopped@5: Empty             end
    Stopping   primary  Committed@3: u64             Stopping
    Stopping   primary  Stopped@5: Empty             end

With the Python module
    exchange = c.open("Subscribe", {"series": None})
    message, value = c.next("Subscribe", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
    # c.send("Subscribe", exchange, value, message="Stop") sends Stop.
"####,
        holds: &["Follow", "CommittedHead", "Empty", "Failure"],
    },
    Operation {
        name: "PasskeyLogin",
        number: 5,
        text: r####"PasskeyLogin: operation 5, 65541 in a frame

Begin unauthenticated. Accept a proof once for this unexpired challenge.
Refuse concurrent login attempts, including while waiting for Proof. Bind the
connection after session creation commits. A refusal leaves the connection
unauthenticated.

Sequence: the state, who sends, the message, the state after
    start          you      Begin@1: Empty               Starting
    Starting       primary  Challenge@2: PasskeyOptions  AwaitingProof
    Starting       primary  Refused@5: Failure           end
    AwaitingProof  you      Proof@3: PasskeyAssertion    Verifying
    Verifying      primary  Authenticated@4: SignedIn    end
    Verifying      primary  Refused@5: Failure           end

With the Python module
    exchange = c.open("PasskeyLogin", message="Begin")
    message, value = c.next("PasskeyLogin", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
    # c.send("PasskeyLogin", exchange, value, message="Proof") sends Proof.
"####,
        holds: &[
            "Empty",
            "PasskeyOptions",
            "PasskeyAssertion",
            "SignedIn",
            "Failure",
        ],
    },
    Operation {
        name: "DeploymentHistory",
        number: 6,
        text: r####"DeploymentHistory: operation 6, 65542 in a frame

Require deployment view access, including for deleted deployments. Return
retained configurations and statuses newest block first. Independent Ingress
versions are outside deployment history. Within a block, list the newest write
first across both partitions. For the same write, list configurations first,
then statuses by instance ID and newest version. Include final instances. The
node observation time does not order writes.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: u64               Processing
    Processing  primary  Result@2: DeploymentChanges  end
    Processing  primary  Refused@3: Failure           end

Rules
    view (Access): Reading the history of a Deployment requires
        deployment.view on it, live or deleted.

With the Python module
    reply = c.call("DeploymentHistory", 0)
    # Refused or Failed raises od.Refused.
"####,
        holds: &["DeploymentChanges", "Failure"],
    },
    Operation {
        name: "AuthMethods",
        number: 7,
        text: r####"AuthMethods: operation 7, 65543 in a frame

Public sign-in policy for this cluster.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Empty        Processing
    Processing  primary  Result@2: LoginMethods  end
    Processing  primary  Refused@3: Failure      end

Rules
    anyone (Access): No author is asked.

With the Python module
    reply = c.call("AuthMethods")
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Empty", "LoginMethods", "Failure"],
    },
    Operation {
        name: "RevokeSession",
        number: 9,
        text: r####"RevokeSession: operation 9, 65545 in a frame

Close a read session using the authenticated connection in either trust mode.
Supply a nonce. A write proof is optional.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    own_session (Access): The caller is the owning user in person. Submit
        exactly one complete UserSession update at the next version. Change
        only status from Active to Revoked.

With the Python module
    reply = c.call("RevokeSession", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "Account",
        number: 10,
        text: r####"Account: operation 10, 65546 in a frame

Return the account of the bound user: its name, its sign-in methods, its
passkeys and its signing context.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Empty       Processing
    Processing  primary  Result@2: AccountView  end
    Processing  primary  Refused@3: Failure     end

Rules
    own_account (Access): A user (themselves and not their agent) reads their
        own account.

With the Python module
    reply = c.call("Account")
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Empty", "AccountView", "Failure"],
    },
    Operation {
        name: "RootAdmins",
        number: 15,
        text: r####"RootAdmins: operation 15, 65551 in a frame

Any one signer of the root reads the administrator list.

Sequence: the state, who sends, the message, the state after
    start          you      Begin@1: Empty             Starting
    Starting       primary  Challenge@2: KeyChallenge  AwaitingProof
    Starting       primary  Refused@5: Failure         end
    AwaitingProof  you      Proof@3: RootSignerAnswer  Verifying
    Verifying      primary  Result@4: []RootAdmin      end
    Verifying      primary  Refused@5: Failure         end

Rules
    signer (Access): One signer of RootSigning of the current control state
        signs the one-use challenge.

With the Python module
    exchange = c.open("RootAdmins", message="Begin")
    message, value = c.next("RootAdmins", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
    # c.send("RootAdmins", exchange, value, message="Proof") sends Proof.
"####,
        holds: &[
            "Empty",
            "KeyChallenge",
            "RootSignerAnswer",
            "RootAdmin",
            "Failure",
        ],
    },
    Operation {
        name: "RecoverRootAdmin",
        number: 17,
        text: r####"RecoverRootAdmin: operation 17, 65553 in a frame

The root signs a complete replacement of the sign-in methods of an
administrator. Sign in separately with the new credential after commit.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite  Processing
    Processing  primary  Result@2: Empty           end
    Processing  primary  Refused@3: Failure        end

Rules
    root (Access): The author is the root: the write carries a RootWriteProof
        of the threshold of RootSigning of the current control state, and its
        author ID is the current control_seq. The user to recover is an
        approved user who is a cluster admin.

With the Python module
    reply = c.call("RecoverRootAdmin", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "Empty", "Failure"],
    },
    Operation {
        name: "RequestAgentSession",
        number: 24,
        text: r####"RequestAgentSession: operation 24, 65560 in a frame

Consume an agent invite and start a pending request.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AgentAccessRequest  Processing
    Processing  primary  Result@2: AgentRequest         end
    Processing  primary  Refused@3: Failure             end

Rules
    link (Access): Verify the registered copy key belongs to this invitation
        and signed the intent. Enforce the request window and nonce. The
        request is for the user of the invite.

With the Python module
    print(c.request(link))
    # Show the approval code to the owner. The module saves the private key and credential.
"####,
        holds: &["AgentAccessRequest", "AgentRequest", "Failure"],
    },
    Operation {
        name: "CollectAgentSession",
        number: 25,
        text: r####"CollectAgentSession: operation 25, 65561 in a frame

Present the pickup secret. Propose the key activation alone. The leader
activates the session in the following write.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AgentCollection  Processing
    Processing  primary  Result@2: AgentPickup       end
    Processing  primary  Refused@3: Failure          end

Rules
    pickup (Access): The author is the requester of the agent session. Reading
        the outcome requires that the session is not yet active, that a
        pending request has not expired, and that an approval is less than 15
        minutes old. Activation requires, as well, the session to be Approved
        and its user to be Active.

With the Python module
    c.collect()
    # Poll for approval, activate the key and resume the session.
"####,
        holds: &["AgentCollection", "AgentPickup", "Failure"],
    },
    Operation {
        name: "RevokeAgentSession",
        number: 27,
        text: r####"RevokeAgentSession: operation 27, 65563 in a frame

Close a read session using the authenticated connection in either trust mode.
Supply a nonce. A write proof is optional.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    owner (Access): The owner may reject a Pending request or revoke an
        Approved or Active session. An agent may revoke its own Active
        session. Submit exactly one complete AgentSession update at the next
        version and change only status.

With the Python module
    c.revoke_session()
    # Closes this read session. The signing key is independent.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "EntityWrites",
        number: 28,
        text: r####"EntityWrites: operation 28, 65564 in a frame

Create, update or delete eligible entities in one write. Reference only
entities live before this write. A pin may use a version updated here. Neither
placeholders nor guessed IDs may refer to a create in this write. A user may
rename their own account with a complete UserProfile update. In both modes the
author's permanent UserKey must sign the entire write if it creates a service
account, changes a grant or grant template, changes the public origin, or
accepts a worker's enrolment (EnrollmentRequested to MemberActive). An Ingress
targets existing deployments. Its edit writes no deployment version and
requires no replacement instance. Create each PlainValue or Asset immediately
followed by its placement. Rename a file or change its directory by updating
the placement alone. To delete a file, delete the placement immediately before
its resource.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    mutations (Access): Each mutation passes the access laws of its root.

With the Python module
    reply = c.call("EntityWrites", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "StateSnapshot",
        number: 29,
        text: r####"StateSnapshot: operation 29, 65565 in a frame

Return the complete visible state at one committed head.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Empty         Processing
    Processing  primary  Result@2: ViewerMessage  end
    Processing  primary  Refused@3: Failure       end

Rules
    scope (Access): Each leaf is shown as the access laws of its root require
        for viewing. Viewing the counts, backup status, secrets status and log
        size requires cluster.view. The counts are totals of the cluster and
        are not limited to what the author views.

With the Python module
    reply = c.call("StateSnapshot")
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Empty", "ViewerMessage", "Failure"],
    },
    Operation {
        name: "SubscribeState",
        number: 30,
        text: r####"SubscribeState: operation 30, 65566 in a frame

Expose only the current viewer scope. Sidecars precede the snapshot. Follow it
in order with changes, sidecars or heartbeats. Refuse if Subscribe or
SubscribeState is opening, following or stopping on this connection. Leave
that exchange running. After Stop, accept updates already in flight until
Stopped. A Stop crossing Stopped has no further effect.

Sequence: the state, who sends, the message, the state after
    start      you      Request@1: Empty           Opening
    Opening    primary  Sidecars@2: ViewerMessage  Opening
    Opening    primary  Snapshot@3: BlockFrame     Following
    Opening    primary  Refused@6: Failure         end
    Following  primary  Update@4: ViewerMessage    Following
    Following  you      Stop@7: Empty              Stopping
    Following  primary  Stopped@5: Empty           end
    Stopping   primary  Update@4: ViewerMessage    Stopping
    Stopping   primary  Stopped@5: Empty           end

Rules
    scope (Access): Each leaf is shown as the access laws of its root require
        for viewing, as the grants of the author stand at each block. When
        access is lost the viewer drops the affected leaves and sidecars.
        Viewing the counts, backup status, secrets status and log size
        requires cluster.view. The counts are totals of the cluster and are
        not limited to what the author views.

With the Python module
    exchange = c.open("SubscribeState")
    message, value = c.next("SubscribeState", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
    # c.send("SubscribeState", exchange, value, message="Stop") sends Stop.
"####,
        holds: &["Empty", "ViewerMessage", "BlockFrame", "Failure"],
    },
    Operation {
        name: "RecentlyDeleted",
        number: 31,
        text: r####"RecentlyDeleted: operation 31, 65567 in a frame

Filter by space and deployment view access before counting and paging. Order
by deletion write descending, then ID ascending. Limits outside 1 through 200
select 25 items.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: DeletedFilter  Processing
    Processing  primary  Result@2: DeletedPage     end
    Processing  primary  Refused@3: Failure        end

Rules
    scope (Access): Listing a deleted Deployment requires deployment.view on
        it.

With the Python module
    reply = c.call("RecentlyDeleted", {"limit": 0, "space_id": None, "offset": 0})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["DeletedFilter", "DeletedPage", "Failure"],
    },
    Operation {
        name: "DeploymentVersions",
        number: 32,
        text: r####"DeploymentVersions: operation 32, 65568 in a frame

List available source versions for a deployment.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: VersionQuery   Processing
    Processing  primary  Result@2: SourceVersions  end
    Processing  primary  Refused@3: Failure        end

Rules
    view (Access): The deployment is live. Listing upstream versions requires
        deployment.view and source.use in its space. Check current
        availability before any lookup.

With the Python module
    reply = c.call("DeploymentVersions", {"deployment_id": 0, "selected_branch": None})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["VersionQuery", "SourceVersions", "Failure"],
    },
    Operation {
        name: "ResetNixStore",
        number: 33,
        text: r####"ResetNixStore: operation 33, 65569 in a frame

Trim the repository and create or advance its NixStoreGeneration once per
accepted request. Return the scoped receipt on commit.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: string     Processing
    Processing  primary  Result@2: BlockFrame  end
    Processing  primary  Refused@3: Failure    end

Rules
    cluster_configure (Access): Only a user acting in person with
        cluster.configure may reset the Nix stores in TrustedLeader.

With the Python module
    reply = c.call("ResetNixStore", "")
    # Refused or Failed raises od.Refused.
"####,
        holds: &["BlockFrame", "Failure"],
    },
    Operation {
        name: "ValidateRepository",
        number: 34,
        text: r####"ValidateRepository: operation 34, 65570 in a frame

Check selections against the named definition. No credential is returned.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: SourceCheck    Processing
    Processing  primary  Result@2: SourceFindings  end
    Processing  primary  Refused@3: Failure        end

Rules
    may_deploy (Access): The author holds deployment.write and source.use in
        the specified space. The source is currently available there and its
        origin matches the request exactly. Never forward credentials to a
        caller-selected alternative origin.

With the Python module
    reply = c.call("ValidateRepository", {
        "source": {
            "Repository": {
                "url": "",
                "branch": None,
                "commit": None,
                "flake_path": None,
                "list_branches": False,
                "list_commits": False,
            },
        },
        "space_id": 0,
        "definition": {"source_id": 0, "version": 0},
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["SourceCheck", "SourceFindings", "Failure"],
    },
    Operation {
        name: "Releases",
        number: 35,
        text: r####"Releases: operation 35, 65571 in a frame

List available software releases for a version.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: string    Processing
    Processing  primary  Result@2: []Release  end
    Processing  primary  Refused@3: Failure   end

With the Python module
    reply = c.call("Releases", "")
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Release", "Failure"],
    },
    Operation {
        name: "ArchiveStatus",
        number: 36,
        text: r####"ArchiveStatus: operation 36, 65572 in a frame

Return the state of the archive of logs and metrics for each node.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Empty          Processing
    Processing  primary  Result@2: ArchiveSummary  end
    Processing  primary  Refused@3: Failure        end

Rules
    cluster_view (Access): Reading the state of the archive requires
        cluster.view.

With the Python module
    reply = c.call("ArchiveStatus")
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Empty", "ArchiveSummary", "Failure"],
    },
    Operation {
        name: "DeploymentLogs",
        number: 37,
        text: r####"DeploymentLogs: operation 37, 65573 in a frame

Search the logs of a deployment, or of a component of a node, in a time range.
Each field of the scope narrows the search. Return at most limit records, with
the statistics of the search. A request that accepts a compression may be
answered with CompressedResult, the encoded LogResults compressed.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: LogQuery                    Processing
    Processing  primary  CompressedResult@4: CompressedPayload  end
    Processing  primary  Result@2: LogResults                   end
    Processing  primary  Refused@3: Failure                     end

Rules
    view_logs (Access): Reading the logs of a Deployment requires
        deployment.view_logs on it, live or deleted. Reading the logs of a
        component of a node requires node.view_logs, and the node is a member.

With the Python module
    reply = c.call("DeploymentLogs", {
        "scope": {
            "deployment_id": None,
            "node_id": None,
            "version": None,
            "instance_id": None,
            "run": None,
            "component": None,
        },
        "time": {"start": None, "end": None},
        "filters": [],
        "limit": 0,
        "histogram_buckets": 0,
        "include_raw": False,
        "newest_first": False,
        "accept_compression": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["LogQuery", "LogResults", "Failure", "CompressedPayload"],
    },
    Operation {
        name: "RunReport",
        number: 38,
        text: r####"RunReport: operation 38, 65574 in a frame

Return the report of one run of an instance: its times, its exit, its log
lines and its warnings.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Run      Processing
    Processing  primary  Result@2: Report    end
    Processing  primary  Refused@3: Failure  end

Rules
    view_logs (Access): Reading the run report of an Instance requires
        deployment.view_logs on its Deployment, live or deleted.

With the Python module
    reply = c.call("RunReport", {"instance_id": 0, "run": 0})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Run", "Report", "Failure"],
    },
    Operation {
        name: "PrepareOutput",
        number: 39,
        text: r####"PrepareOutput: operation 39, 65575 in a frame

Deliver preparation output in order. Failed may follow a partial result.

Sequence: the state, who sends, the message, the state after
    start      you      Request@1: DeploymentVersion  Streaming
    Streaming  primary  Chunk@2: bytes                Streaming
    Streaming  primary  Finished@3: Empty             end
    Streaming  primary  Failed@4: Failure             end

Rules
    view_logs (Access): Reading the build output of a Deployment requires
        deployment.view_logs on it, live or deleted.

With the Python module
    exchange = c.open("PrepareOutput", {"deployment_id": 0, "version": 0})
    message, value = c.next("PrepareOutput", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
"####,
        holds: &["DeploymentVersion", "Empty", "Failure"],
    },
    Operation {
        name: "Metrics",
        number: 40,
        text: r####"Metrics: operation 40, 65576 in a frame

Return the requested mode for workload or node metrics. An absent sample in a
range represents a gap.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: MetricsQuery  Processing
    Processing  primary  Result@2: MetricResults  end
    Processing  primary  Refused@3: Failure       end

Rules
    view_logs (Access): Reading the metrics of nodes requires node.view_logs,
        and each node read is a member. Reading the metrics of a workload
        requires deployment.view_logs on its Deployment, live or deleted.

With the Python module
    reply = c.call("Metrics", {
        "scope": {
            "WorkloadFilter": {
                "deployment_id": None,
                "node_id": None,
                "version": None,
                "instance_id": None,
                "run": None,
                "component": None,
            },
        },
        "mode": {"Latest": {}},
        "fields": [],
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["MetricsQuery", "MetricResults", "Failure"],
    },
    Operation {
        name: "DownloadAsset",
        number: 41,
        text: r####"DownloadAsset: operation 41, 65577 in a frame

Deliver a pinned version in order. Only Finished completes the download.

Sequence: the state, who sends, the message, the state after
    start      you      Request@1: AssetRef      Opening
    Opening    primary  Ready@2: TransferTicket  Streaming
    Opening    primary  Failed@4: Failure        end
    Streaming  primary  Finished@3: Empty        end
    Streaming  primary  Failed@4: Failure        end

Rules
    view (Access): Downloading an Asset requires asset.view on it.

With the Python module
    exchange = c.open("DownloadAsset", {"asset_id": 0, "version": 0})
    message, value = c.next("DownloadAsset", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
"####,
        holds: &["AssetRef", "TransferTicket", "Empty", "Failure"],
    },
    Operation {
        name: "UploadAsset",
        number: 42,
        text: r####"UploadAsset: operation 42, 65578 in a frame

Begin declares the exact byte count. Stored acknowledges committed
registration. Claim content_id in a separate asset write by the same session
before expires_at (Unix milliseconds).

Sequence: the state, who sends, the message, the state after
    start    you      Begin@1: u64             Opening
    Opening  primary  Ready@2: TransferTicket  Storing
    Opening  primary  Refused@4: Failure       end
    Storing  primary  Stored@3: StoredContent  end
    Storing  primary  Refused@4: Failure       end

Rules
    may_write_assets (Access): Uploading content requires asset.write in at
        least one live space. The leader registers the content under
        System.RegisterAssetContent. Only the session that prepared the upload
        can claim it before expiry.

With the Python module
    exchange = c.open("UploadAsset", 0, message="Begin")
    message, value = c.next("UploadAsset", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
"####,
        holds: &["TransferTicket", "StoredContent", "Failure"],
    },
    Operation {
        name: "RevealSecret",
        number: 44,
        text: r####"RevealSecret: operation 44, 65580 in a frame

Transient. Verify the exact version, requester, single-use recipient key,
observed block and expiry before forwarding the same request. The end
requester signs the release digest in both trust modes.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ReleaseRequest  Processing
    Processing  primary  Result@2: ReleasedValue    end
    Processing  primary  Refused@3: Failure         end

Rules
    reveal (Access): The request states SessionReveal. Revealing a Secret
        requires secret.reveal on it. Revealing a system secret that is not
        internal requires cluster.configure. An internal secret is revealed to
        no author.

With the Python module
    reply = c.call("RevealSecret", {
        "context": {
            "cluster": bytes(32),
            "requester": "InstanceSession",
            "requester_id": 0,
            "reference": {"secret_id": 0, "version": 0},
            "expires_at": 0,
            "observed_block": 0,
            "purpose": "SessionReveal",
            "control_head": bytes(32),
            "instance_id": None,
        },
        "recipient": {"public_key": bytes(32)},
        "signature": bytes(64),
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ReleaseRequest", "ReleasedValue", "Failure"],
    },
    Operation {
        name: "CheckCertificate",
        number: 45,
        text: r####"CheckCertificate: operation 45, 65581 in a frame

Primary credentials only. For a custodial certificate the authorized client
opens the release and checks the key locally.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: CertificateQuery  Processing
    Processing  primary  Result@2: CertificateCheck   end
    Processing  primary  Refused@3: Failure           end

Rules
    reveal (Access): Checking the certificate in a Secret requires
        secret.reveal on it. Checking that of a system secret that is not
        internal requires cluster.configure. An internal secret is read for no
        author.

With the Python module
    reply = c.call("CheckCertificate", {"secret": {"secret_id": 0, "version": 0}, "hostname": ""})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["CertificateQuery", "CertificateCheck", "Failure"],
    },
    Operation {
        name: "EnrollmentRequest",
        number: 48,
        text: r####"EnrollmentRequest: operation 48, 65584 in a frame

Verify the invite and signed CSR against the proposed TLS key fingerprint. The
committed receipt contains only the requested node.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Enrollment      Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    link (Access): The author is a node invite. The TLS key fingerprint of the
        node is that of the key in the certificate request.
    signing_identity (Access): Verify the NodeInviteKey signature over the
        proposal and Node.enrollment_signature under the proposed signing key.
        Admission approves that exact key.

With the Python module
    reply = c.call("EnrollmentRequest", {
        "write": {
            "header": {
                "author_kind": "User",
                "author": 0,
                "session": None,
                "author_time": 0,
                "operation_id": 0,
                "nonce": bytes(8),
            },
            "mutations": [],
            "signature": None,
            "signing_context_hint": None,
        },
        "certificate_request": b'',
        "cluster_protocol_version": 0,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Enrollment", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "EnrollmentStatus",
        number: 49,
        text: r####"EnrollmentStatus: operation 49, 65585 in a frame

Poll with proof of the existing TLS key. Acceptance returns the assigned
identity, routes and signed control history.

Sequence: the state, who sends, the message, the state after
    start     you      Request@1: CertificateRequest   Checking
    Checking  primary  Unknown@2: Empty                end
    Checking  primary  Pending@3: Empty                end
    Checking  primary  Rejected@4: Empty               end
    Checking  primary  Accepted@5: EnrollmentAccepted  end
    Checking  primary  Refused@6: Failure              end

Rules
    key (Access): Verify the CSR signature under the requested public key and
        check current membership before returning an accepted result.

With the Python module
    reply = c.call("EnrollmentStatus", {
        "certificate_request": b'',
        "cluster_protocol_version": 0,
        "software_version": "",
        "checkpoint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &[
            "CertificateRequest",
            "Empty",
            "EnrollmentAccepted",
            "Failure",
        ],
    },
    Operation {
        name: "DeploymentMove",
        number: 50,
        text: r####"DeploymentMove: operation 50, 65586 in a frame

Move a deployment and update its references. Delete or retarget every Ingress
naming the deployment before moving it across spaces. In both modes a move
that changes a grant or grant template requires the author's permanent UserKey
to sign the entire write.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    move_authority (Access): The author has permission to delete the original,
        create the clone and make each referring edit in its own scope.

With the Python module
    reply = c.call("DeploymentMove", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "PlainValueMove",
        number: 51,
        text: r####"PlainValueMove: operation 51, 65587 in a frame

Move a plain value and update its references.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    move_authority (Access): The author has permission to delete the original,
        create the clone and make each referring edit in its own scope.

With the Python module
    reply = c.call("PlainValueMove", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "AssetMove",
        number: 52,
        text: r####"AssetMove: operation 52, 65588 in a frame

Move an asset and update its references.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    move_authority (Access): The author has permission to delete the original,
        create the clone and make each referring edit in its own scope.

With the Python module
    reply = c.call("AssetMove", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "SecretValue",
        number: 53,
        text: r####"SecretValue: operation 53, 65589 in a frame

Create a secret and its placement or update its value and optionally repin
deployments and ingress certificates. The client encrypts the value to the key
of the scope of the secret: its space, or the leader scope for a secret of the
cluster. The placement is present only on creation. Sign the encrypted parts
as specified by CustodialWriteParts.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: SecretWrite     Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    mutations (Access): The author must satisfy the access laws of the Secret,
        its initial SecretPlacement on creation and each Deployment or Ingress
        updated with it.

With the Python module
    reply = c.call("SecretValue", {
        "write": {
            "header": {
                "author_kind": "User",
                "author": 0,
                "session": None,
                "author_time": 0,
                "operation_id": 0,
                "nonce": bytes(8),
            },
            "mutations": [],
            "signature": None,
            "signing_context_hint": None,
        },
        "parts": {
            "custody": {
                "cluster": bytes(32),
                "suite": "Standard",
                "key": {
                    "id": 0,
                    "scope": {"kind": {"SpaceScope": {"id": 0}}},
                    "epoch": 0,
                    "state": {"Pending": {}},
                },
            },
            "encrypted_value": b'',
            "wrap": {
                "point": bytes(32),
                "ciphertext": b'',
                "challenge": bytes(32),
                "response": bytes(32),
                "second": None,
                "origin": bytes(32),
            },
        },
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["SecretWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "SecretMove",
        number: 55,
        text: r####"SecretMove: operation 55, 65591 in a frame

The authorised client opens the pinned source and supplies fresh encrypted
parts for the destination. Omit sealed in the clone. Create its placement
under the same name, update each affected Deployment or Ingress pin to version
1 of the clone, then delete the source placement and secret. The leader seals
the wrap against the assigned ID of the clone.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: SecretWrite     Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    move_authority (Access): The author has permission to delete the original,
        create the clone and make each referring edit in its own scope. A
        system secret does not move, and no secret becomes one. Each
        certificate pin update also requires ingress management on the target
        deployment and secret.view in the destination space.

With the Python module
    reply = c.call("SecretMove", {
        "write": {
            "header": {
                "author_kind": "User",
                "author": 0,
                "session": None,
                "author_time": 0,
                "operation_id": 0,
                "nonce": bytes(8),
            },
            "mutations": [],
            "signature": None,
            "signing_context_hint": None,
        },
        "parts": {
            "custody": {
                "cluster": bytes(32),
                "suite": "Standard",
                "key": {
                    "id": 0,
                    "scope": {"kind": {"SpaceScope": {"id": 0}}},
                    "epoch": 0,
                    "state": {"Pending": {}},
                },
            },
            "encrypted_value": b'',
            "wrap": {
                "point": bytes(32),
                "ciphertext": b'',
                "challenge": bytes(32),
                "response": bytes(32),
                "second": None,
                "origin": bytes(32),
            },
        },
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["SecretWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "UserApproval",
        number: 57,
        text: r####"UserApproval: operation 57, 65593 in a frame

Approve a user with grants or reject the pending account. The approver signs
the decision and all grant creates together. In both modes activation after
invitation or recovery requires the approver's permanent UserKey. Rejection
uses a UserSigningKey. Both bind the pending user's unrevoked credentials by
admission digest. Submit the complete User and change only its status.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    cluster_admin (Access): The author is a cluster admin. Only initial
        approval may include grants. Each create must separately pass the
        grant access laws against the preceding state. The approved user may
        be named as a subject.

With the Python module
    reply = c.call("UserApproval", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "CustodialKey",
        number: 58,
        text: r####"CustodialKey: operation 58, 65594 in a frame

Return the established write key of a scope. A pending latest epoch returns
Unavailable until the custodian completes its exchange.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: CustodialKeyRequest  Processing
    Processing  primary  Result@2: CustodyKeyContext     end
    Processing  primary  Refused@3: Failure              end

Rules
    session (Access): An authenticated session can request the public
        encryption key of any scope. The write checks access.

With the Python module
    reply = c.call("CustodialKey", {"scope": {"kind": {"SpaceScope": {"id": 0}}}})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["CustodialKeyRequest", "CustodyKeyContext", "Failure"],
    },
    Operation {
        name: "EnableWrites",
        number: 60,
        text: r####"EnableWrites: operation 60, 65596 in a frame

Authorise one temporary public key using an existing permanent credential.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

With the Python module
    reply = c.call("EnableWrites", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "RevokeUserSigningKey",
        number: 61,
        text: r####"RevokeUserSigningKey: operation 61, 65597 in a frame

Revoke one temporary signing key of the authenticated user.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

With the Python module
    reply = c.call("RevokeUserSigningKey", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "RevokeUserKey",
        number: 62,
        text: r####"RevokeUserKey: operation 62, 65598 in a frame

Revoke one permanent key of the caller. Keep a usable login method. In both
modes a live permanent key of the owner signs and another permanent key must
remain. Both native keys and passkeys qualify.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

With the Python module
    reply = c.call("RevokeUserKey", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "RegisterUserKey",
        number: 63,
        text: r####"RegisterUserKey: operation 63, 65599 in a frame

Endorse a new permanent key with an existing credential of its owner.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

With the Python module
    reply = c.call("RegisterUserKey", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "AdmitAdmin",
        number: 64,
        text: r####"AdmitAdmin: operation 64, 65600 in a frame

The root signs a new user, its profile, its cluster administrator grant and
one permanent credential. No login.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite  Processing
    Processing  primary  Result@2: Empty           end
    Processing  primary  Refused@3: Failure        end

With the Python module
    reply = c.call("AdmitAdmin", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "Empty", "Failure"],
    },
    Operation {
        name: "CheckSignedLink",
        number: 65,
        text: r####"CheckSignedLink: operation 65, 65601 in a frame

A validated recovery link discloses the target's complete User.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: SignedLinkCheck   Processing
    Processing  primary  Result@2: RedemptionContext  end
    Processing  primary  Refused@3: Failure           end

With the Python module
    # The browser proves possession of the copy key before requesting
    # a recovery profile. The link's private seed stays in the browser.
"####,
        holds: &["SignedLinkCheck", "RedemptionContext", "Failure"],
    },
    Operation {
        name: "CreateSignedLink",
        number: 66,
        text: r####"CreateSignedLink: operation 66, 65602 in a frame

Submit a signed CreateInvite or CreateRecovery and return its allocated parent
ID.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite  Processing
    Processing  primary  Result@2: u64             end
    Processing  primary  Refused@3: Failure        end

With the Python module
    reply = c.call("CreateSignedLink", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "Failure"],
    },
    Operation {
        name: "SubmitSignedLink",
        number: 67,
        text: r####"SubmitSignedLink: operation 67, 65603 in a frame

Submit AcceptInvite or RedeemRecovery signed by the stored copy key. Return
the locked user ID.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite  Processing
    Processing  primary  Result@2: u64             end
    Processing  primary  Refused@3: Failure        end

With the Python module
    reply = c.call("SubmitSignedLink", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "Failure"],
    },
    Operation {
        name: "RegisterLinkKey",
        number: 68,
        text: r####"RegisterLinkKey: operation 68, 65604 in a frame

Register a fresh copy of a user, node or agent invitation or recovery. The
issuer signs a normal create with ID zero before sharing the URL. Return its
committed ID. Registration consumes no use.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite  Processing
    Processing  primary  Result@2: u64             end
    Processing  primary  Refused@3: Failure        end

With the Python module
    reply = c.call("RegisterLinkKey", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "Failure"],
    },
    Operation {
        name: "ApproveAgentKey",
        number: 69,
        text: r####"ApproveAgentKey: operation 69, 65605 in a frame

Approve the requested key. The leader records the read session approval
separately.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

With the Python module
    reply = c.call("ApproveAgentKey", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "RevokeAgentSigningKey",
        number: 70,
        text: r####"RevokeAgentSigningKey: operation 70, 65606 in a frame

Revoke one agent signing key independently of the read session.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

With the Python module
    c.revoke_signing_key()
    # Revoke the collected key while the connection is still authenticated.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "RevokeLink",
        number: 71,
        text: r####"RevokeLink: operation 71, 65607 in a frame

Revoke an invitation or recovery link. Include both partitions.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    revoke (Access): Submit one complete update at the next version of
        UserInvite, UserRecovery, NodeInvite or AgentSessionInvite. Change
        only status from Active to Revoked. Apply the entity's revocation
        permissions.

With the Python module
    reply = c.call("RevokeLink", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "KeyLogin",
        number: 72,
        text: r####"KeyLogin: operation 72, 65608 in a frame

Prove possession of a live Ed25519 or P-256 key. Consume the challenge once.
Only the resulting read session enters the log.

Sequence: the state, who sends, the message, the state after
    start          you      Begin@1: Empty             Starting
    Starting       primary  Challenge@2: KeyChallenge  AwaitingProof
    Starting       primary  Refused@5: Failure         end
    AwaitingProof  you      Proof@3: KeyAssertion      Verifying
    Verifying      primary  Authenticated@4: SignedIn  end
    Verifying      primary  Refused@5: Failure         end

With the Python module
    exchange = c.open("KeyLogin", message="Begin")
    message, value = c.next("KeyLogin", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
    # c.send("KeyLogin", exchange, value, message="Proof") sends Proof.
"####,
        holds: &[
            "Empty",
            "KeyChallenge",
            "KeyAssertion",
            "SignedIn",
            "Failure",
        ],
    },
    Operation {
        name: "RootRecovery",
        number: 73,
        text: r####"RootRecovery: operation 73, 65609 in a frame

Read the control sequence, the key inventory, the recovery coverage and the
pending work of the key reconciler. It supplies no recovery copy. The numbers
18, 74 and 75 belonged to operations of the earlier key design. None is used
again.

Sequence: the state, who sends, the message, the state after
    start          you      Begin@1: Empty               Starting
    Starting       primary  Challenge@2: KeyChallenge    AwaitingProof
    Starting       primary  Refused@5: Failure           end
    AwaitingProof  you      Proof@3: RootSignerAnswer    Verifying
    Verifying      primary  Result@4: RecoveryInventory  end
    Verifying      primary  Refused@5: Failure           end

Rules
    current (Access): One signer of RootSigning of the current control state
        signs the one-use challenge.

With the Python module
    exchange = c.open("RootRecovery", message="Begin")
    message, value = c.next("RootRecovery", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
    # c.send("RootRecovery", exchange, value, message="Proof") sends Proof.
"####,
        holds: &[
            "Empty",
            "KeyChallenge",
            "RootSignerAnswer",
            "RecoveryInventory",
            "Failure",
        ],
    },
    Operation {
        name: "RotateCustodialKeys",
        number: 76,
        text: r####"RotateCustodialKeys: operation 76, 65612 in a frame

Reserve the next custodial key epoch of one scope: a space, ingress or the
leader scope. Existing ciphertext retains its original key. The receipt
confirms reservation. The custodians establish the key of a space or of
ingress through AcquireCustody. The leader establishes the key of the leader
scope alone.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    rotate (Access): The author holds custody.rotate in the target space or
        cluster_custody.rotate for ingress and leader scopes. The ordinary
        author proof covers exactly one CustodialKey create with zero ID, the
        same scope as the latest established key, the next epoch and Pending
        state. A pending epoch precludes another reservation.

With the Python module
    c.rotate_custodial_keys(scope)
    # Requires delegated custody.rotate. The scope is a space number, "ingress" or "leader". The receipt confirms reservation.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "RestoreCustody",
        number: 79,
        text: r####"RestoreCustody: operation 79, 65615 in a frame

A holder of a recovery key takes the part of a donor for one entitled
principal. Repeat the request while missing is not empty. A request of the
principal waits for the root for ten seconds after each call. Nothing is
recorded under this operation. AcquireCustody records the pair of a join under
Tdh2a. The number 78 is not used: a control decision grants custody.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: CustodyRestoreRequest  Processing
    Processing  primary  Result@2: CustodyRestoreStatus    end
    Processing  primary  Refused@3: Failure                end

Rules
    root (Access): One signer of RootSigning of the current control state
        signs the request, which names the current control head. The recipient
        principal holds a live entitlement. An answer reaches only the request
        that it names, and the receiver checks the material against the public
        key or point.

With the Python module
    reply = c.call("RestoreCustody", {
        "control_head": bytes(32),
        "principal_id": 0,
        "transfers": [],
        "nonce": bytes(32),
        "signer_id": 0,
        "signature": bytes(64),
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["CustodyRestoreRequest", "CustodyRestoreStatus", "Failure"],
    },
    Operation {
        name: "SubmitControl",
        number: 80,
        text: r####"SubmitControl: operation 80, 65616 in a frame

Any caller relays a signed control decision. The leader verifies it and
applies it through System.ApplyControl at the start of its next block.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ControlSubmission  Processing
    Processing  primary  Result@2: Empty               end
    Processing  primary  Refused@3: Failure            end

Rules
    relay (Access): Any caller relays a decision. The signatures of the
        decision authorise it under the access laws of ControlWrite, and the
        caller adds nothing to them.
    admitted_nodes (Access): The submission may include one Node without
        worker capabilities for each unbound leader or standby. An appointment
        requires no Node. A decision that replaces the signing key of the
        leader is not submitted here.

With the Python module
    reply = c.call("SubmitControl", {
        "control_seq": 0,
        "write": {
            "changes": {"mutations": [], "effects": None, "operation_id": 0},
            "signatures": [],
        },
        "nodes": [],
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ControlSubmission", "Empty", "Failure"],
    },
    Operation {
        name: "RotateGuardKey",
        number: 81,
        text: r####"RotateGuardKey: operation 81, 65617 in a frame

Reserve the next version of the guard key. Existing values keep the version
that sealed them. The receipt confirms the reservation. The leader establishes
the version through EstablishGuardKey.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    rotate (Access): The author holds cluster_custody.rotate. The ordinary
        author proof covers exactly one GuardKey create with zero ID, the
        version after the highest one and no commitment. A pending version
        precludes another reservation.

With the Python module
    reply = c.call("RotateGuardKey", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "RecoveryCopies",
        number: 82,
        text: r####"RecoveryCopies: operation 82, 65618 in a frame

One signer of the root reads stored recovery copies, to open them with a
recovery key it holds. Writes nothing.

Sequence: the state, who sends, the message, the state after
    start          you      Begin@1: Empty                  Starting
    Starting       primary  Challenge@2: KeyChallenge       AwaitingProof
    Starting       primary  Refused@5: Failure              end
    AwaitingProof  you      Proof@3: RecoveryCopiesRequest  Verifying
    Verifying      primary  Result@4: RecoveryCopyList      end
    Verifying      primary  Refused@5: Failure              end

Rules
    signer (Access): One signer of RootSigning of the current control state
        signs the one-use challenge.

With the Python module
    exchange = c.open("RecoveryCopies", message="Begin")
    message, value = c.next("RecoveryCopies", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
    # c.send("RecoveryCopies", exchange, value, message="Proof") sends Proof.
"####,
        holds: &[
            "Empty",
            "KeyChallenge",
            "RecoveryCopiesRequest",
            "RecoveryCopyList",
            "Failure",
        ],
    },
    Operation {
        name: "RewrapRecovery",
        number: 83,
        text: r####"RewrapRecovery: operation 83, 65619 in a frame

The root creates recovery copies for the current recipients from material that
the recovery client opened locally with an older recovery key.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite  Processing
    Processing  primary  Result@2: Empty           end
    Processing  primary  Refused@3: Failure        end

Rules
    root (Access): The author is the root: the write carries a RootWriteProof
        of the threshold of RootSigning of the current control state, and its
        author ID is the current control_seq. Each mutation is a create of a
        CustodialKeyRecovery or of a GuardKeyRecovery with zero ID.

With the Python module
    reply = c.call("RewrapRecovery", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "Empty", "Failure"],
    },
    Operation {
        name: "RetireRecoveryCopies",
        number: 84,
        text: r####"RetireRecoveryCopies: operation 84, 65620 in a frame

The root deletes recovery copies of earlier recipient references once copies
for the current ones exist.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ProposedWrite  Processing
    Processing  primary  Result@2: Empty           end
    Processing  primary  Refused@3: Failure        end

Rules
    root (Access): The author is the root: the write carries a RootWriteProof
        of the threshold of RootSigning of the current control state, and its
        author ID is the current control_seq. Each mutation is a delete of a
        CustodialKeyRecovery or of a GuardKeyRecovery.

With the Python module
    reply = c.call("RetireRecoveryCopies", {
        "header": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "operation_id": 0,
            "nonce": bytes(8),
        },
        "mutations": [],
        "signature": None,
        "signing_context_hint": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ProposedWrite", "Empty", "Failure"],
    },
    Operation {
        name: "ControlStatus",
        number: 85,
        text: r####"ControlStatus: operation 85, 65621 in a frame

What a read session sees of control: the control sequence number, head and
state, the recovery coverage and the pending work of the key reconciler. The
caller trusts the leader for it. A reader that verifies takes the control
sequence itself.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Empty               Processing
    Processing  primary  Result@2: ControlStatusReport  end
    Processing  primary  Refused@3: Failure             end

Rules
    view (Access): The author holds a read session with cluster.view.

With the Python module
    reply = c.call("ControlStatus")
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Empty", "ControlStatusReport", "Failure"],
    },
    Operation {
        name: "ReadControl",
        number: 86,
        text: r####"ReadControl: operation 86, 65622 in a frame

Public evidence for bootstrap and refresh. Verify from a trusted pin.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ControlQuery     Processing
    Processing  primary  Result@2: ClusterBootstrap  end
    Processing  primary  Refused@3: Failure          end

With the Python module
    reply = c.call("ReadControl", {"checkpoint": None, "after": None})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["ControlQuery", "ClusterBootstrap", "Failure"],
    },
];

pub(crate) const INDEX: &str = r####"Operations, each at /agent/operation/<name>.txt or <number>.txt

      1  Head                  Read the current committed sequence.
      2  ResumeSession         Bind an existing session to an unauthenticated
                               connection.
      3  Logout                Clear the binding and subscription.
      4  Subscribe             Refuse if Subscribe or SubscribeState is
                               opening, following or stopping on this
                               connection.
      5  PasskeyLogin          Begin unauthenticated.
      6  DeploymentHistory     Require deployment view access, including for
                               deleted deployments.
      7  AuthMethods           Public sign-in policy for this cluster.
      9  RevokeSession         Close a read session using the authenticated
                               connection in either trust mode.
     10  Account               Return the account of the bound user: its name,
                               its sign-in methods, its passkeys and its
                               signing context.
     15  RootAdmins            Any one signer of the root reads the
                               administrator list.
     17  RecoverRootAdmin      The root signs a complete replacement of the
                               sign-in methods of an administrator.
     24  RequestAgentSession   Consume an agent invite and start a pending
                               request.
     25  CollectAgentSession   Present the pickup secret.
     27  RevokeAgentSession    Close a read session using the authenticated
                               connection in either trust mode.
     28  EntityWrites          Create, update or delete eligible entities in
                               one write.
     29  StateSnapshot         Return the complete visible state at one
                               committed head.
     30  SubscribeState        Expose only the current viewer scope.
     31  RecentlyDeleted       Filter by space and deployment view access
                               before counting and paging.
     32  DeploymentVersions    List available source versions for a
                               deployment.
     33  ResetNixStore         Trim the repository and create or advance its
                               NixStoreGeneration once per accepted request.
     34  ValidateRepository    Check selections against the named definition.
     35  Releases              List available software releases for a version.
     36  ArchiveStatus         Return the state of the archive of logs and
                               metrics for each node.
     37  DeploymentLogs        Search the logs of a deployment, or of a
                               component of a node, in a time range.
     38  RunReport             Return the report of one run of an instance:
                               its times, its exit, its log lines and its
                               warnings.
     39  PrepareOutput         Deliver preparation output in order.
     40  Metrics               Return the requested mode for workload or node
                               metrics.
     41  DownloadAsset         Deliver a pinned version in order.
     42  UploadAsset           Begin declares the exact byte count.
     44  RevealSecret          Transient.
     45  CheckCertificate      Primary credentials only.
     48  EnrollmentRequest     Verify the invite and signed CSR against the
                               proposed TLS key fingerprint.
     49  EnrollmentStatus      Poll with proof of the existing TLS key.
     50  DeploymentMove        Move a deployment and update its references.
     51  PlainValueMove        Move a plain value and update its references.
     52  AssetMove             Move an asset and update its references.
     53  SecretValue           Create a secret and its placement or update its
                               value and optionally repin deployments and
                               ingress certificates.
     55  SecretMove            The authorised client opens the pinned source
                               and supplies fresh encrypted parts for the
                               destination.
     57  UserApproval          Approve a user with grants or reject the
                               pending account.
     58  CustodialKey          Return the established write key of a scope.
     60  EnableWrites          Authorise one temporary public key using an
                               existing permanent credential.
     61  RevokeUserSigningKey  Revoke one temporary signing key of the
                               authenticated user.
     62  RevokeUserKey         Revoke one permanent key of the caller.
     63  RegisterUserKey       Endorse a new permanent key with an existing
                               credential of its owner.
     64  AdmitAdmin            The root signs a new user, its profile, its
                               cluster administrator grant and one permanent
                               credential.
     65  CheckSignedLink       A validated recovery link discloses the
                               target's complete User.
     66  CreateSignedLink      Submit a signed CreateInvite or CreateRecovery
                               and return its allocated parent ID.
     67  SubmitSignedLink      Submit AcceptInvite or RedeemRecovery signed by
                               the stored copy key.
     68  RegisterLinkKey       Register a fresh copy of a user, node or agent
                               invitation or recovery.
     69  ApproveAgentKey       Approve the requested key.
     70  RevokeAgentSigningKey Revoke one agent signing key independently of
                               the read session.
     71  RevokeLink            Revoke an invitation or recovery link.
     72  KeyLogin              Prove possession of a live Ed25519 or P-256
                               key.
     73  RootRecovery          Read the control sequence, the key inventory,
                               the recovery coverage and the pending work of
                               the key reconciler.
     76  RotateCustodialKeys   Reserve the next custodial key epoch of one
                               scope: a space, ingress or the leader scope.
     79  RestoreCustody        A holder of a recovery key takes the part of a
                               donor for one entitled principal.
     80  SubmitControl         Any caller relays a signed control decision.
     81  RotateGuardKey        Reserve the next version of the guard key.
     82  RecoveryCopies        One signer of the root reads stored recovery
                               copies, to open them with a recovery key it
                               holds.
     83  RewrapRecovery        The root creates recovery copies for the
                               current recipients from material that the
                               recovery client opened locally with an older
                               recovery key.
     84  RetireRecoveryCopies  The root deletes recovery copies of earlier
                               recipient references once copies for the
                               current ones exist.
     85  ControlStatus         What a read session sees of control: the
                               control sequence number, head and state, the
                               recovery coverage and the pending work of the
                               key reconciler.
     86  ReadControl           Public evidence for bootstrap and refresh.

Entities, each at /agent/type/<name>.txt or <number>.txt

     1 Deployment              2 Instance                3 Node
     4 Secret                  5 PlainValue              6 Asset
     7 NetworkPolicy           8 Space                   9 User
    10 VaultDirectory         11 AssetDirectory         14 SystemConfig
    15 InstanceStatus         16 NodeObservedStatus     17 AgentSession
    18 UserSession            19 NixStoreGeneration     22 NodeAccessPolicy
    23 LogChunk               24 DeploymentMetricsChunk 25 NodeMetricsChunk
    26 AcmeIssuanceAttempt    27 UserInvite             28 UserRecovery
    29 NodeInvite             30 NodeProfile            31 NodeReportedStatus
    32 SpaceServiceAccount    33 InstanceSession        35 AgentSessionInvite
    36 AssetContent           37 CustodialKey           38 CustodialKeyRecovery
    40 CustodianPair          41 CustodianContribution  43 Ingress
    44 UserKey                45 UserSigningKey         46 AgentSigningKey
    47 UserInviteKey          48 UserRecoveryKey        49 NodeInviteKey
    50 AgentSessionInviteKey  51 GuardKey               52 GuardKeyRecovery
    53 ControlWrite           54 PrincipalInventory     55 ParticipantConnectivity
    56 ClusterGrant           57 SpaceGrant             58 ClusterGrantTemplate
    59 SpaceGrantTemplate     60 DomainAllocation       61 Source
    62 ClusterServiceAccount  63 SecretPlacement        64 PlainValuePlacement
    65 AssetPlacement         66 UserProfile
"####;
