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
    permission@3: oneof { AuthzDeploymentPermission@1: AuthzDeploymentPermission | AuthzSecretPermission@2: AuthzSecretPermission | AuthzPlainValuePermission@3: AuthzPlainValuePermission | AuthzAssetPermission@4: AuthzAssetPermission | AuthzNetworkPolicyPermission@5: AuthzNetworkPolicyPermission | AuthzServiceAccountPermission@6: AuthzServiceAccountPermission | AuthzNodePermission@7: AuthzNodePermission | AuthzSpacePermission@8: AuthzSpacePermission | AuthzNodeAccessPolicyPermission@9: AuthzNodeAccessPolicyPermission | AuthzSpaceDomainPolicyPermission@10: AuthzSpaceDomainPolicyPermission | AuthzClusterPermission@11: AuthzClusterPermission | AuthzUserPermission@12: AuthzUserPermission | AuthzAccessPermission@13: AuthzAccessPermission }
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
            "AuthzSpaceDomainPolicyPermission",
            "AuthzClusterPermission",
            "AuthzUserPermission",
            "AuthzAccessPermission",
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
    has_password@4: bool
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
// The keeper seals the inner wrap.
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
        whose key begins with internal.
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
    reason@1: string
    retry_after@2: i64
}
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
        text: r####"// Public parameters of the founding administrative key. No root
// recovery envelopes or private browser credential are sent.
type AdminContext {
    tenant@1: [32]u8
    salt@2: bytes
    public_key@3: [32]u8
    relying_party_id@4: string
    issued_at@5: i64
}
"####,
        holds: &[],
    },
    Type {
        name: "AdminRecovery",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AdminRecovery {
    proof@1: RootProof
    user_id@2: u64
    password@3: ?string
}
"####,
        holds: &["RootProof"],
    },
    Type {
        name: "AgentAccessRequest",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AgentAccessRequest {
    link@1: string
    // The agent generates and retains the private key before requesting access.
    // A primary that is trusted does not record the key: the request is
    // approved by a plain update and collected without activation.
    signing_key@2: ?[32]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "AgentCollection",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AgentCollection {
    pickup_secret@1: bytes
    // Omit on the first poll. After approval, sign the returned key's
    // activation under the requested key and repeat with this proof.
    activation@2: ?AuthoredWrite
}
"####,
        holds: &["AuthoredWrite"],
    },
    Type {
        name: "AgentCredential",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AgentCredential {
    session_id@1: u64
    credential@2: Credential
    expires_at@3: i64
}
"####,
        holds: &["Credential"],
    },
    Type {
        name: "AgentPickup",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AgentPickup {
    status@1: AgentSession.AgentSessionStatus
    issued@2: ?AgentCredential
    pending_key@3: ?AgentSigningKey
    issued_at@4: i64
}
"####,
        holds: &[
            "AgentSession.AgentSessionStatus",
            "AgentCredential",
            "AgentSigningKey",
        ],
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
}
"####,
        holds: &["AgentSession.AgentSessionStatus"],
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
// by the invite, and invite names it. A session a user creates for itself
// is approved from its start and names no invite.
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
    approved_at@5: ?i64
    requesting_address@6: string  [redacted partition]
    approval_code@7: ?string  [redacted partition]
    token@8: ?AgentSession.AgentToken
    // the invite the request followed
    invite@9: ?u64
    // Absent for requests without write access. The agent keeps the private key.
    requested_signing_key@10: ?[32]u8
    law token_follows_approval (Value)
    law approved_at_follows_status (Value)
    law token_minted_once (Instance)
    law never_deleted (Instance)
    law fixed_after_creation (Instance)
    law agent_session_id (Entity)
    law owner (Access): An AgentSession is owned by its user. Only that user
        (themselves and not their agent) views, approves, rejects or revokes
        it. The one exception is revocation: an agent session also revokes
        itself.
}
"####,
        holds: &["AgentSession.AgentSessionStatus", "AgentSession.AgentToken"],
    },
    Type {
        name: "AgentSession.AgentSessionStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AgentSession.AgentSessionStatus { Pending=1, Approved=2, Rejected=3, Revoked=4 }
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
    expires_at@3: i64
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
// session of that user. Built on 2026-12-07 without keys. See
// docs/engineering/auth.md, Agent sessions.
//
// - A user creates an invite for itself, as an ordinary write, outside an
// agent session. Its author makes the key of the link and states it.
// One invite serves many requests, until it expires, it is revoked or it
// has made as many requests as it may.
// - An authorized viewer receives link_key and can reconstruct the link
// from its kind, ID and key.
// - A request for a session is the create of an agent session in the status
// pending, authored by the invite. The primary counts the use in its own
// event of the same block.
// - An invite gives no session. The session it creates waits for the user
// to approve it.
// - max_uses is the budget of the invite: it bounds the requests a holder
// of the link can open. A request that is rejected stays counted. A
// create states 1 to 1000, as a rule of the create.
// - max_uses, expires_at and revoked_at are checked by the rule that accepts
// the create of an agent session, so every holder of core enforces them.
// - The create of an invite states an expiry at most 366 days after the
// time of its block. This is a rule of the create, since it reads that
// time.
// - A recovery of the user revokes every invite of the user that is open,
// in the write that replaces its credentials.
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
    revoked_at@6: ?i64
    // the user whose sessions the invite is for
    user_id@7: u64
    // Bearer credential presented when requesting admission.
    link_key@8: string  [redacted partition]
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
// at activation. The numeric public association is independent of the
// reported bearer. Revocation and activation are visible in core.
type AgentSigningKey {
    id@1: u64
    agent_session_id@2: u64
    user_key_id@3: u64
    public_key@4: [32]u8
    expires_at@5: i64
    user_id@6: u64
    activated_at@7: ?i64
    revoked_at@8: ?i64
    law binding (Instance)
    law permanent (Instance)
    law pending (Instance)
    law transition (Instance): Activate once within fifteen minutes of
        approval, or revoke. Revocation is final.
    law one_key (Entity)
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
        split: true,
        text: r####"type Asset {
    id@1: u64
    key@2: string  [redacted partition]
    space_id@3: u64
    // A new or changed reference claims one fresh upload. A rename,
    // directory change or authorized move preserves the existing content.
    content_id@4: u64
    directory_id@5: ?u64
    law fixed_after_creation (Instance)
    law asset_sibling_key (Entity)
    law directory_in_space (Global)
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
        name: "AsymmetricWrap",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Each contributor encapsulates independently to the root public key.
// The encapsulation establishes key material for authenticated encryption
// of one key or share. Authenticate the cluster, root, purpose and version
// and the additional context specified by the enclosing record.
type AsymmetricWrap {
    encapsulation@1: bytes
    nonce@2: bytes
    ciphertext@3: bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthorKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The principal responsible for a write. The proof identifies its signing key.
enum AuthorKind { User=1, Node=2, RootKey=3, UserInvite=4, UserRecovery=5, NodeInvite=6, ServiceAccount=7, AgentSessionInvite=8 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthoredWrite",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The operation supplies operation_id. Send native entity payloads.
// Sign the proposal before acceptance, excluding signature itself.
// Ordinary core proofs use wire.WriteProof. Cluster.AcquireCustody
// uses the node signature described in block.StreamBlock.WriteEvent.
//
// When the leader allocates an ID, set the create or clone ID to 0
// in both the header and the entity. Keep the clone's source_id.
// Where the operation allows a reference to a preceding create or clone,
// use 2^52 + its zero-based position among all mutations in this write.
// The target type must match. EntityWrites forbids such references.
// The leader assigns consecutive IDs per type in order and resolves
// references. Verify the assignments and reverse them before checking
// the signature. Other fields change only as the operation specifies.
type AuthoredWrite {
    author_kind@1: AuthorKind
    author@2: u64
    session@3: ?oneof { UserSessionId@1: u64 | AgentSessionId@2: u64 | InstanceSessionId@3: u64 }
    author_time@4: i64
    mutations@5: []StreamBlock.WriteEvent.Mutation
    signature@6: ?bytes
}
"####,
        holds: &["AuthorKind", "StreamBlock.WriteEvent.Mutation"],
    },
    Type {
        name: "AuthzAccessPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzAccessPermission { View=1, Write=2 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzAccessRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzAccessRule {
    permissions@1: []AuthzAccessPermission
}
"####,
        holds: &["AuthzAccessPermission"],
    },
    Type {
        name: "AuthzAllServiceAccounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Every service account: those that exist and those made later.
type AuthzAllServiceAccounts {
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzAllSpaces",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The spaces of a rule or of a policy are the listed spaces
// (AuthzSpaceValues) or all spaces (AuthzAllSpaces).
//
// All spaces: those that exist and those made later. An exception is a deny
// rule.
type AuthzAllSpaces {
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzAllow",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzAllow {
    delegation_allowed@1: bool
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzArgument",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzArgument {
    argument_id@1: u32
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
    spaces@2: oneof { AuthzSpaceValues@1: AuthzSpaceValues | AuthzAllSpaces@2: AuthzAllSpaces }
}
"####,
        holds: &["AuthzAssetPermission", "AuthzSpaceValues", "AuthzAllSpaces"],
    },
    Type {
        name: "AuthzAssetTemplateRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzAssetTemplateRule {
    permissions@1: []AuthzAssetPermission
    spaces@2: oneof { AuthzArgument@1: AuthzArgument | AuthzSpaceValues@2: AuthzSpaceValues | AuthzAllSpaces@3: AuthzAllSpaces }
}
"####,
        holds: &[
            "AuthzAssetPermission",
            "AuthzArgument",
            "AuthzSpaceValues",
            "AuthzAllSpaces",
        ],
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
        text: r####"// The terms of the access laws (`laws access`). An access law reads the
// author of a write, the request and the state before the write. It holds
// once, when the write is admitted.
//
// An access law does not say how the author is known. That is
// authentication: a session token, a passkey or password proof, a link key,
// a root key proof, the certificate of a node. No law reads a connection, a
// credential, a proof, a certificate or a token. The primary establishes the
// author and writes it into the header of the event; the laws start from
// there. An operation that only establishes the author (a sign-in, the
// resume of a session, a logout) has no access law.
//
// An operation of the client protocol is for an author who is a user or a
// service account. An access law states what the operation asks beyond
// that, or names another kind of author. An operation with no access law
// asks no permission: every user and every service account may use it. No
// law names a session. Whether a session is valid (not revoked, not
// expired) is how the author is known, and is authentication.
//
// - The author. One of the kinds of AuthorKind: a user, a service account,
// a node, a root key, a user invite, a user recovery, a node invite or an
// agent session invite. A user acts in a user session or through an agent
// session, and a service account in an instance session of an instance
// that runs as it. A user is an author only while Active. Two authors of
// reads have no kind in the log: the requester of an agent session, who
// made the request and collects its token, and the machine of a node
// request, which holds the private key the request states.
// - A permission. A right on one kind of entity, written as the kind, a dot
// and the verb: deployment.write is Write of AuthzDeploymentPermission.
// There are no verbs shared by every kind. A kind has the permissions it
// needs and no others.
// - A rule. An effect, allow or deny, and the permissions of one kind with
// the scope that the kind has: spaces or exact deployments for a
// deployment, spaces for a secret, a plain value and an asset, all
// accounts or exact accounts for a service account, and nothing for the
// other kinds, whose permissions are held for the cluster.
// - The author holds a permission on an entity. A rule of the author allows
// the permission for the entity and no rule of the author denies it. This
// is the form of an access law wherever there is an entity to name. How a
// rule comes to cover an entity is the selector of the grant, and an
// access law does not state it: one selector may cover every deployment
// of a space, and the author then holds the permission on each of them.
// The target of an update or of a delete is the stored entity. A deleted
// deployment is covered as it was before its deletion.
// The rules of the author are those of the enabled grants that select it,
// with each template grant expanded. A rule covers an entity when it
// names the permission and its scope holds the entity: its spaces include
// the space of the entity, or its exact deployments or exact service
// accounts name the entity. Through an agent session the author is delegated: an allow
// counts only with delegation_allowed, and a deny with delegated_only
// counts only then. A service account holds service_account.view and
// service_account.run_as on itself with no grant.
// - The author holds a permission in a space. The form where there is no
// entity to name. A create states the space of the new entity, and only a
// rule that names no exact entities covers it: a grant on one deployment
// lets its holder write that deployment and create none. An entity with
// no kind of its own asks a permission of another kind: a directory one
// of the files of its space, an instance one of its deployment. An
// Ingress uses the permissions of each existing target deployment,
// even when the Ingress itself is being created.
// - The author holds a permission, with no target and no space. The form
// for a kind whose permissions are held for the cluster, and for the
// create of a service account, which only a rule that names no exact
// accounts covers.
// - A cluster admin. A user who holds access.write, in person or through
// an agent session. Through an agent session the allow of access.write
// counts only with delegation_allowed, as for any permission. A service
// account is no cluster admin.
// - A system secret. A Secret with no space, held for the cluster. No rule
// of a secret covers it. It is under the permissions of the cluster, as
// the access laws of Secret state. There is no space 0.
// - A space is visible to the author when the author holds, after the
// denies, any permission on anything in it, present or future, or holds
// space.manage. A rule with a scope of spaces gives permissions on what
// is in those spaces and on what is made there later. A rule with a scope
// of deployments gives them in the space of each deployment it names. A
// deny that leaves the author no permission in a space hides the space. A
// deny of space.manage takes space.manage away, as for any permission. A
// space has no view permission.
// - A member node has status MemberActive or MemberDraining.
// - Viewing. What an access law requires for viewing a root decides to whom
// the state stream shows it. A stream applies it at each block, with the
// grants of the author at that block. What a law requires for creating,
// updating or deleting holds once, when the write is admitted.
// - Requires a permission. The author of the write, or the reader of the
// stream, holds it in one of the three forms above. A law that names no
// target means the entity the law is about, and for creating, the space
// that the new entity states.
// - A user, themselves and not their agent. The user in a user session,
// and not through an agent session of that user.
// - A node is visible to the author as the permissions law of Node states.
enum AuthzDeploymentPermission { View=1, ViewLogs=2, Write=3, Delete=4, UseHostMounts=5, UseHostNetwork=6, UsePrivilegedPorts=7, ManageIngress=8 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzDeploymentRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The scope of a deployment rule is one of three: all spaces, the listed
// spaces, or the listed deployments. A scope of spaces covers every
// deployment in them, those made later too, and a create in them. A scope
// of deployments covers those deployments alone and no create. A deployment
// is in one space for life, so a rule that names deployments names no space.
type AuthzDeploymentRule {
    permissions@1: []AuthzDeploymentPermission
    scope@2: oneof { AuthzSpaceValues@1: AuthzSpaceValues | AuthzAllSpaces@2: AuthzAllSpaces | AuthzDeploymentValues@3: AuthzDeploymentValues }
}
"####,
        holds: &[
            "AuthzDeploymentPermission",
            "AuthzSpaceValues",
            "AuthzAllSpaces",
            "AuthzDeploymentValues",
        ],
    },
    Type {
        name: "AuthzDeploymentTemplateRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The argument of a scope is declared with the kind Space or the kind
// Deployment, and that kind says which of the two the scope is.
type AuthzDeploymentTemplateRule {
    permissions@1: []AuthzDeploymentPermission
    scope@2: oneof { AuthzArgument@1: AuthzArgument | AuthzSpaceValues@2: AuthzSpaceValues | AuthzAllSpaces@3: AuthzAllSpaces | AuthzDeploymentValues@4: AuthzDeploymentValues }
}
"####,
        holds: &[
            "AuthzDeploymentPermission",
            "AuthzArgument",
            "AuthzSpaceValues",
            "AuthzAllSpaces",
            "AuthzDeploymentValues",
        ],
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
        name: "AuthzGrant",
        entity: Some(13),
        linked: true,
        split: false,
        text: r####"// The genesis block creates one built-in grant, UserVisibility (id 1): an
// allow of user.view with delegation, for every user.
type AuthzGrant {
    id@1: u64
    name@2: ?string
    disabled@3: bool
    builtin@4: AuthzGrant.AuthzGrantBuiltin
    // A grant applies to approved users alone: a user that is active or in
    // recovery. A user who followed an invite and was not approved, a
    // rejected one among them, holds no grant. AuthzExactUsers names
    // approved users. AuthzAllUsers is every approved user but the ones it
    // names, which may be of any status. A grant for service accounts
    // applies to the accounts it names, and a grant for every user selects
    // no service account.
    users@5: oneof { AuthzExactUsers@1: AuthzGrant.AuthzExactUsers | AuthzAllUsers@2: AuthzGrant.AuthzAllUsers | AuthzExactServiceAccounts@3: AuthzGrant.AuthzExactServiceAccounts }
    grant@6: oneof { AuthzRules@1: AuthzRules | AuthzTemplateGrant@2: AuthzGrant.AuthzTemplateGrant }
    law builtin_always_enabled (Value)
    law builtin_reserved (Instance): Outside genesis, a new AuthzGrant has
        builtin set to None.
    law builtin_grant_read_only (Instance)
    law builtin_undeletable (Instance)
    law fixed_after_creation (Instance)
    law authz_grant_name (Entity)
    law write (Access): Creating an AuthzGrant requires access.write. Updating
        or deleting one requires access.view and access.write.
    law view (Access): Viewing an AuthzGrant requires access.view. A user or a
        service account also views each grant that selects it.
}
"####,
        holds: &[
            "AuthzGrant.AuthzGrantBuiltin",
            "AuthzGrant.AuthzExactUsers",
            "AuthzGrant.AuthzAllUsers",
            "AuthzGrant.AuthzExactServiceAccounts",
            "AuthzRules",
            "AuthzGrant.AuthzTemplateGrant",
        ],
    },
    Type {
        name: "AuthzGrant.AuthzAllUsers",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzGrant.AuthzAllUsers {
    excluding@1: []u64
    law distinct (Value): No user is listed twice.
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzGrant.AuthzExactServiceAccounts",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzGrant.AuthzExactServiceAccounts {
    service_accounts@1: []u64
    law not_empty (Value)
    law distinct (Value): No service account is listed twice.
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzGrant.AuthzExactUsers",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzGrant.AuthzExactUsers {
    users@1: []u64
    law not_empty (Value)
    law distinct (Value): No user is listed twice.
    law approved (Global)
}
"####,
        holds: &[],
    },
    Type {
        name: "AuthzGrant.AuthzGrantBuiltin",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzGrant.AuthzGrantBuiltin { None=1, UserVisibility=2 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzGrant.AuthzTemplateGrant",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzGrant.AuthzTemplateGrant {
    template_id@1: u64
    args@2: []AuthzGrant.AuthzTemplateGrant.AuthzArgumentBinding
    law every_argument_bound_once (Global)
    law every_binding_declared (Global)
    law binding_types_match (Global)
}
"####,
        holds: &["AuthzGrant.AuthzTemplateGrant.AuthzArgumentBinding"],
    },
    Type {
        name: "AuthzGrant.AuthzTemplateGrant.AuthzArgumentBinding",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzGrant.AuthzTemplateGrant.AuthzArgumentBinding {
    argument_id@1: u32
    values@2: oneof { AuthzSpaceValues@1: AuthzSpaceValues | AuthzDeploymentValues@2: AuthzDeploymentValues | AuthzServiceAccountValues@3: AuthzServiceAccountValues }
}
"####,
        holds: &[
            "AuthzSpaceValues",
            "AuthzDeploymentValues",
            "AuthzServiceAccountValues",
        ],
    },
    Type {
        name: "AuthzGrantTemplate",
        entity: Some(12),
        linked: true,
        split: false,
        text: r####"// A grant template is a set of rules with arguments. A grant made from it
// binds each argument, and holds the rules with the bound values in place.
//
// The genesis block creates two built-in templates. Each lists its
// permissions: a permission that is added to a kind later is in neither
// until the template is changed. A rule for a person allows without
// delegation, so an agent session does not hold it. A rule for an agent
// session allows with delegation.
//
// - cluster_admin (id 1) has no argument. For a person: every permission of
// every kind, in every space, with no list of exact entities. For an agent
// session, in every space: deployment.view, deployment.write and
// deployment.delete; secret.view and secret.write; every permission of
// a plain value and of an asset. An agent session holds no
// permission of a kind that is held for the cluster, so none of a network
// policy, none of a service account, no logs and no host feature.
// - space_admin (id 2) has one argument, spaces, of the kind Space. For a
// person, in those spaces: deployment.view, deployment.view_logs,
// deployment.write, deployment.delete and deployment.manage_ingress.
// The person also has every permission of a secret, a plain value and
// an asset. For an agent session, in those spaces:
// the rules of an agent session of cluster_admin. A space admin holds no
// permission of a network policy. Both built-in templates reserve
// deployment.manage_ingress for a person.
//
// An agent session adds a secret and a new value of one, and reads no
// value: it holds secret.write and not secret.delete or secret.reveal.
type AuthzGrantTemplate {
    id@1: u64
    name@2: string
    builtin@3: bool
    spec@4: AuthzGrantTemplate.AuthzGrantTemplateSpec
    law builtin_reserved (Instance): Outside genesis, a new AuthzGrantTemplate
        has builtin set to false.
    law builtin_read_only (Instance)
    law builtin_undeletable (Instance)
    law fixed_after_creation (Instance)
    law authz_template_name (Entity)
    law delete_needs_unused (Global): An AuthzGrantTemplate cannot be deleted
        while an AuthzGrant is made from it.
    law write (Access): Creating, updating or deleting an AuthzGrantTemplate
        requires access.write.
    law view (Access): Every session views every AuthzGrantTemplate.
}
"####,
        holds: &["AuthzGrantTemplate.AuthzGrantTemplateSpec"],
    },
    Type {
        name: "AuthzGrantTemplate.AuthzGrantTemplateSpec",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzGrantTemplate.AuthzGrantTemplateSpec {
    arguments@1: []AuthzGrantTemplate.AuthzGrantTemplateSpec.AuthzTemplateArgument
    rules@2: []AuthzTemplateRule
    law argument_ids_unique (Value)
    law argument_names_unique (Value)
    law arguments_declared (Value): Each argument that a rule names is
        declared with the kind of its place: Space for the spaces of a rule,
        Space or Deployment for the scope of a deployment rule, ServiceAccount
        for its exact service accounts.
    law arguments_used (Value): Each declared argument is named by at least
        one rule.
    law rules_not_empty (Value)
}
"####,
        holds: &[
            "AuthzGrantTemplate.AuthzGrantTemplateSpec.AuthzTemplateArgument",
            "AuthzTemplateRule",
        ],
    },
    Type {
        name: "AuthzGrantTemplate.AuthzGrantTemplateSpec.AuthzTemplateArgument",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzGrantTemplate.AuthzGrantTemplateSpec.AuthzTemplateArgument {
    id@1: u32
    name@2: string
    kind@3: AuthzGrantTemplate.AuthzGrantTemplateSpec.AuthzTemplateArgument.AuthzArgumentKind
}
"####,
        holds: &[
            "AuthzGrantTemplate.AuthzGrantTemplateSpec.AuthzTemplateArgument.AuthzArgumentKind",
        ],
    },
    Type {
        name: "AuthzGrantTemplate.AuthzGrantTemplateSpec.AuthzTemplateArgument.AuthzArgumentKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzGrantTemplate.AuthzGrantTemplateSpec.AuthzTemplateArgument.AuthzArgumentKind { Space=1, Deployment=2, ServiceAccount=3 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzGrantTemplateWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzGrantTemplateWrapper {
    metadata@1: WriteMetadata
    value@2: AuthzGrantTemplate
}
"####,
        holds: &["WriteMetadata", "AuthzGrantTemplate"],
    },
    Type {
        name: "AuthzGrantWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzGrantWrapper {
    metadata@1: WriteMetadata
    value@2: AuthzGrant
}
"####,
        holds: &["WriteMetadata", "AuthzGrant"],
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
    spaces@2: oneof { AuthzSpaceValues@1: AuthzSpaceValues | AuthzAllSpaces@2: AuthzAllSpaces }
}
"####,
        holds: &[
            "AuthzPlainValuePermission",
            "AuthzSpaceValues",
            "AuthzAllSpaces",
        ],
    },
    Type {
        name: "AuthzPlainValueTemplateRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzPlainValueTemplateRule {
    permissions@1: []AuthzPlainValuePermission
    spaces@2: oneof { AuthzArgument@1: AuthzArgument | AuthzSpaceValues@2: AuthzSpaceValues | AuthzAllSpaces@3: AuthzAllSpaces }
}
"####,
        holds: &[
            "AuthzPlainValuePermission",
            "AuthzArgument",
            "AuthzSpaceValues",
            "AuthzAllSpaces",
        ],
    },
    Type {
        name: "AuthzRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The rule types that a grant and a grant template share, and the space
// selector that the policies use too.
type AuthzRule {
    effect@1: oneof { AuthzAllow@1: AuthzAllow | AuthzDeny@2: AuthzDeny }
    kind@2: oneof { AuthzDeploymentRule@1: AuthzDeploymentRule | AuthzSecretRule@2: AuthzSecretRule | AuthzPlainValueRule@3: AuthzPlainValueRule | AuthzAssetRule@4: AuthzAssetRule | AuthzNetworkPolicyRule@5: AuthzNetworkPolicyRule | AuthzServiceAccountRule@6: AuthzServiceAccountRule | AuthzNodeRule@7: AuthzNodeRule | AuthzSpaceRule@8: AuthzSpaceRule | AuthzNodeAccessPolicyRule@9: AuthzNodeAccessPolicyRule | AuthzSpaceDomainPolicyRule@10: AuthzSpaceDomainPolicyRule | AuthzClusterRule@11: AuthzClusterRule | AuthzUserRule@12: AuthzUserRule | AuthzAccessRule@13: AuthzAccessRule }
    law cannot_deny_access (Value)
    law permissions_stated_once (Value): The rule names at least one
        permission, and none twice.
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
            "AuthzNodeRule",
            "AuthzSpaceRule",
            "AuthzNodeAccessPolicyRule",
            "AuthzSpaceDomainPolicyRule",
            "AuthzClusterRule",
            "AuthzUserRule",
            "AuthzAccessRule",
        ],
    },
    Type {
        name: "AuthzRules",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The rules of a grant that is made without a template.
type AuthzRules {
    rules@1: []AuthzRule
    law rules_not_empty (Value)
}
"####,
        holds: &["AuthzRule"],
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
    spaces@2: oneof { AuthzSpaceValues@1: AuthzSpaceValues | AuthzAllSpaces@2: AuthzAllSpaces }
}
"####,
        holds: &[
            "AuthzSecretPermission",
            "AuthzSpaceValues",
            "AuthzAllSpaces",
        ],
    },
    Type {
        name: "AuthzSecretTemplateRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzSecretTemplateRule {
    permissions@1: []AuthzSecretPermission
    spaces@2: oneof { AuthzArgument@1: AuthzArgument | AuthzSpaceValues@2: AuthzSpaceValues | AuthzAllSpaces@3: AuthzAllSpaces }
}
"####,
        holds: &[
            "AuthzSecretPermission",
            "AuthzArgument",
            "AuthzSpaceValues",
            "AuthzAllSpaces",
        ],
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
        text: r####"// All service accounts covers a create. The listed accounts cover no
// create.
type AuthzServiceAccountRule {
    permissions@1: []AuthzServiceAccountPermission
    service_accounts@2: oneof { AuthzServiceAccountValues@1: AuthzServiceAccountValues | AuthzAllServiceAccounts@2: AuthzAllServiceAccounts }
}
"####,
        holds: &[
            "AuthzServiceAccountPermission",
            "AuthzServiceAccountValues",
            "AuthzAllServiceAccounts",
        ],
    },
    Type {
        name: "AuthzServiceAccountTemplateRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzServiceAccountTemplateRule {
    permissions@1: []AuthzServiceAccountPermission
    service_accounts@2: oneof { AuthzArgument@1: AuthzArgument | AuthzServiceAccountValues@2: AuthzServiceAccountValues | AuthzAllServiceAccounts@3: AuthzAllServiceAccounts }
}
"####,
        holds: &[
            "AuthzServiceAccountPermission",
            "AuthzArgument",
            "AuthzServiceAccountValues",
            "AuthzAllServiceAccounts",
        ],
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
        name: "AuthzSpaceDomainPolicyPermission",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum AuthzSpaceDomainPolicyPermission { View=1, Manage=2 }
"####,
        holds: &[],
    },
    Type {
        name: "AuthzSpaceDomainPolicyRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type AuthzSpaceDomainPolicyRule {
    permissions@1: []AuthzSpaceDomainPolicyPermission
}
"####,
        holds: &["AuthzSpaceDomainPolicyPermission"],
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
        name: "AuthzTemplateRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A rule of a template. A kind with a scope has a form in which the scope
// may be an argument of the template. The permissions are fixed.
type AuthzTemplateRule {
    effect@1: oneof { AuthzAllow@1: AuthzAllow | AuthzDeny@2: AuthzDeny }
    kind@2: oneof { AuthzDeploymentTemplateRule@1: AuthzDeploymentTemplateRule | AuthzSecretTemplateRule@2: AuthzSecretTemplateRule | AuthzPlainValueTemplateRule@3: AuthzPlainValueTemplateRule | AuthzAssetTemplateRule@4: AuthzAssetTemplateRule | AuthzNetworkPolicyRule@5: AuthzNetworkPolicyRule | AuthzServiceAccountTemplateRule@6: AuthzServiceAccountTemplateRule | AuthzNodeRule@7: AuthzNodeRule | AuthzSpaceRule@8: AuthzSpaceRule | AuthzNodeAccessPolicyRule@9: AuthzNodeAccessPolicyRule | AuthzSpaceDomainPolicyRule@10: AuthzSpaceDomainPolicyRule | AuthzClusterRule@11: AuthzClusterRule | AuthzUserRule@12: AuthzUserRule | AuthzAccessRule@13: AuthzAccessRule }
    law cannot_deny_access (Value)
    law permissions_stated_once (Value): The rule names at least one
        permission, and none twice.
}
"####,
        holds: &[
            "AuthzAllow",
            "AuthzDeny",
            "AuthzDeploymentTemplateRule",
            "AuthzSecretTemplateRule",
            "AuthzPlainValueTemplateRule",
            "AuthzAssetTemplateRule",
            "AuthzNetworkPolicyRule",
            "AuthzServiceAccountTemplateRule",
            "AuthzNodeRule",
            "AuthzSpaceRule",
            "AuthzNodeAccessPolicyRule",
            "AuthzSpaceDomainPolicyRule",
            "AuthzClusterRule",
            "AuthzUserRule",
            "AuthzAccessRule",
        ],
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
    // H(tenant ID, epoch, block_seq, H(core head), H(reported head)).
    // The founding statement hash identifies the tenant. VerifiedWrites
    // requires the signature. TrustedPrimary permits empty bytes.
    signature@3: bytes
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
    // seal, which states the number of the last event of each stream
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
        text: r####"// Minimum materialised state is an information contract at a block.
// For each stream the holder must retain enough information to compute
// its state root from scratch under the agreed hash scheme. A cached
// digest alone cannot substitute for its inputs. No hierarchy, record
// layout, iteration order or in-memory representation is prescribed.
//
// The inputs include each retained entity version, its identity, write
// metadata and value (absent for a retained deletion). Include eligible
// versions until System.Prune removes them under retention.dm. If a
// version survives its immediate successor, preserve the successor's
// acceptance time with the surviving version for the next age test.
// The next entity ID and counts of pruned entities and
// versions must survive even when the last record of a type disappears.
//
// A snapshot reflects the retained set at its own block. Pruning neither
// forces a snapshot nor truncates the log. Log compaction and deletion
// of worker files, bucket objects and backups have separate lifecycles.
//
// A type with only counters still contributes. Derived viewer counts
// are excluded. Viewer and node paths, indexes and cached sums are
// disposable derivatives. See docs/ubiquitous-language.md, Minimum
// materialised state, for the distinction between retained and derived
// information. The hash scheme in docs/engineering/refining-the-engine.md
// defines composition. storage/state_content.dm gives one encoding.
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
        text: r####"// Exact signed history boundary. Each digest covers the canonical
// block.StreamHead including write_seq, the chain hash and state_root.
type BlockReference {
    epoch@1: u64
    block_seq@2: u64
    core_head_hash@3: [32]u8
    reported_head_hash@4: [32]u8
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
        name: "ControlMember",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The key lets a detached verifier authenticate the member. The node ID
// locates the corresponding core record. Addresses can change independently.
type ControlMember {
    node_id@1: u64
    signing_public_key@2: bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "ControlPolicy",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlPolicy {
    // The founder derives this key independently of recovery wrapping.
    root_signing_public_key@1: bytes
    authorities@2: []ControlPolicy.ControlAuthority
    // Absent initially. This expresses authorisation only. Election rounds
    // and agreement on a single successor are outside the stored record.
    promotion_quorum@3: ?ControlPolicy.PromotionQuorum
    // Applies from the first block of this epoch, including its seal.
    // Only the preceding control root may change this choice.
    write_trust@4: ControlPolicy.WriteTrust
    law distinct_authorities (Value): Order authorities by strictly increasing
        ID. Each uses a different signing key from the root, every other
        authority and every voter.
}
"####,
        holds: &[
            "ControlPolicy.ControlAuthority",
            "ControlPolicy.PromotionQuorum",
            "ControlPolicy.WriteTrust",
        ],
    },
    Type {
        name: "ControlPolicy.ControlAuthority",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlPolicy.ControlAuthority {
    id@1: u64
    signing_public_key@2: bytes
    promote@3: bool
    manage_standbys@4: bool
    law delegated_power (Value)
}
"####,
        holds: &[],
    },
    Type {
        name: "ControlPolicy.PromotionQuorum",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlPolicy.PromotionQuorum {
    voters@1: []ControlPolicy.PromotionQuorum.WeightedVoter
    required_weight@2: u64
    law reachable (Value)
    law distinct_voters (Value): Order voters by strictly increasing node ID.
        Use distinct signing keys. The sum of weights must cover
        required_weight.
}
"####,
        holds: &["ControlPolicy.PromotionQuorum.WeightedVoter"],
    },
    Type {
        name: "ControlPolicy.PromotionQuorum.WeightedVoter",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlPolicy.PromotionQuorum.WeightedVoter {
    member@1: ControlMember
    weight@2: u32
}
"####,
        holds: &["ControlMember"],
    },
    Type {
        name: "ControlPolicy.WriteTrust",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum ControlPolicy.WriteTrust { TrustedPrimary=1, VerifiedWrites=2 }
"####,
        holds: &[],
    },
    Type {
        name: "ControlRecord",
        entity: Some(42),
        linked: true,
        split: false,
        text: r####"// One immutable decision in the tenant's core history. The engine assigns
// id like any other create. The statement sequence determines the epoch.
// A verifier can check the statements and signatures from pinned genesis
// without reading ordinary events. Keep that evidence across compaction.
type ControlRecord {
    id@1: u64
    statement@2: ControlStatement
    signatures@3: []ControlSignature
    law signed (Value)
    law founding (Value)
    law successor (Value)
    law distinct_members (Value)
    law member_order (Value): Order standbys by strictly increasing node ID.
        Each primary member has a distinct signing key.
    law immutable_record (Instance)
    law retained (Instance)
    law one_per_epoch (Entity)
    law chain (Global): Genesis is the first core event of block 1. Each
        successor names the preceding statement hash and increments its
        sequence by one. Its record is the first core event of the first block
        of the new epoch. Only one control change may occur in a block.
    law exact_parent (Global): Resume from the exact accepted tenant block
        named by resume_from. Check both complete stream head digests and, for
        a VerifiedWrites parent, the previous leader's seal signature. The
        next block has sequence resume_from.block_seq + 1. The selected prefix
        must include the preceding control record. A continuing leader must
        extend its current head.
    law members (Global): On acceptance the leader and each standby must be
        active members with the stated Node.signing_public_key. A new control-
        only node may be admitted by the same operation. A successor may
        promote only a standby in the preceding statement. A continuing node
        keeps its key.
    law primary_material (Global): The leader and standbys host the keeper and
        need all retained PrimaryMaster and Keeper versions and the primary
        share of every live TDH2a pair. Reconcile on membership or material
        changes. Control membership alone gives no custody assignment.
    law voter_identity (Global): Bind every voter to an enrolled worker's node
        ID and signing public key when adopting the policy. Remove a voter
        from the policy before evicting its node. Detached verification uses
        the keys in the preceding policy.
    law write_trust (Global): TrustedPrimary relies on primary authentication
        and access checks. VerifiedWrites requires author proofs for
        independent core writes and a leader signature on each seal. Both
        modes retain all hashes, control authorisation and custody proofs. On
        upgrade accept existing live permanent keys as the baseline and
        invalidate temporary write authority. Read sessions survive.
    law genesis (Access): Authenticate genesis against the pinned tenant
        identity and founding root signing key. A pinned TrustedPrimary
        genesis may omit the root signature. The genesis statement hash is the
        tenant ID.
    law preceding_policy (Access): Verify every signature over the same
        statement hash. For a successor resolve signers and powers exclusively
        from the preceding policy. Reject duplicate signers and count each
        signing key at most once. Only the preceding control root may replace
        the policy, including its root key.
    law authority (Access): Outside a worker promotion, require the control
        root or one authority covering the complete change. A delegated signer
        needs promote to change leader and manage_standbys to add or remove
        members. These powers cannot edit workloads, appoint custodians or
        change ordinary tenant access.
    law workers (Access): A promotion quorum can authorise only an exchange of
        the leader and an existing standby. Preserve all members, their keys
        and the entire policy. Sum weights of distinct valid voters from the
        preceding policy and require at least required_weight. Never combine a
        partial worker quorum with an authority signature.
}
"####,
        holds: &["ControlStatement", "ControlSignature"],
    },
    Type {
        name: "ControlSignature",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlSignature {
    // Node.id identifies a voter in the preceding quorum.
    signer@1: oneof { ControlRootSigner@1: ControlSignature.ControlRootSigner | ControlAuthoritySigner@2: ControlSignature.ControlAuthoritySigner | NodeId@3: u64 }
    signature@2: bytes
}
"####,
        holds: &[
            "ControlSignature.ControlRootSigner",
            "ControlSignature.ControlAuthoritySigner",
        ],
    },
    Type {
        name: "ControlSignature.ControlAuthoritySigner",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlSignature.ControlAuthoritySigner {
    authority_id@1: u64
}
"####,
        holds: &[],
    },
    Type {
        name: "ControlSignature.ControlRootSigner",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlSignature.ControlRootSigner {
}
"####,
        holds: &[],
    },
    Type {
        name: "ControlStatement",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Hash the canonical statement in tag order with SHA-256, prefixed by
// the UTF-8 domain OpenDeploy/control/v1. All signers sign this digest.
// Neither the assigned record ID nor the set of signatures enters it.
type ControlStatement {
    sequence@1: u64
    parent@2: oneof { ControlGenesis@1: ControlStatement.ControlGenesis | ControlSuccessor@2: ControlStatement.ControlSuccessor }
    leader@3: ControlMember
    standbys@4: []ControlMember
    policy@5: ControlPolicy
}
"####,
        holds: &[
            "ControlStatement.ControlGenesis",
            "ControlStatement.ControlSuccessor",
            "ControlMember",
            "ControlPolicy",
        ],
    },
    Type {
        name: "ControlStatement.ControlGenesis",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlStatement.ControlGenesis {
    // Fresh randomness distinguishes tenants with identical founders.
    nonce@1: [32]u8
    // SHA-256 of OpenDeploy/initial-root/v1 and the canonical initial RootKey.
    root_commitment@2: [32]u8
}
"####,
        holds: &[],
    },
    Type {
        name: "ControlStatement.ControlSuccessor",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ControlStatement.ControlSuccessor {
    previous_hash@1: [32]u8
    resume_from@2: BlockReference
}
"####,
        holds: &["BlockReference"],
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
// includes the metadata of its last write. Keyslots, root keys, custody
// records and instance credentials have no viewer leaves.
type CoreStateLeaf {
    value@1: oneof { SystemConfigWrapper@1: SystemConfigWrapper | NodeWrapper@2: NodeWrapper | NetworkPolicyWrapper@3: NetworkPolicyWrapper | SpaceDomainPolicyWrapper@4: SpaceDomainPolicyWrapper | NodeAccessPolicyWrapper@5: NodeAccessPolicyWrapper | AuthzGrantTemplateWrapper@6: AuthzGrantTemplateWrapper | AuthzGrantWrapper@7: AuthzGrantWrapper | NixStoreGenerationWrapper@8: NixStoreGenerationWrapper | AcmeIssuanceAttemptWrapper@9: AcmeIssuanceAttemptWrapper | SpaceWrapper@10: SpaceWrapper | OptionalDeploymentWrapper@11: OptionalDeploymentWrapper | InstanceWrapper@12: InstanceWrapper | SecretWrapper@13: SecretWrapper | PlainValueWrapper@14: PlainValueWrapper | VaultDirectoryWrapper@15: VaultDirectoryWrapper | AssetDirectoryWrapper@16: AssetDirectoryWrapper | UserWrapper@17: UserWrapper | AgentSessionWrapper@18: AgentSessionWrapper | UserSessionWrapper@19: UserSessionWrapper | u64@20: u64 | string@21: string | UserInviteWrapper@22: UserInviteWrapper | UserRecoveryWrapper@23: UserRecoveryWrapper | ListDescriptor@24: ListDescriptor | CoreEntityCounts@25: ViewerCore.CoreCounts.CoreEntityCounts | DeploymentCounts@26: ViewerCore.CoreCounts.DeploymentCounts | InstanceCounts@27: ViewerCore.CoreCounts.InstanceCounts | NodeCounts@28: ViewerCore.CoreCounts.NodeCounts | ValueCounts@29: ViewerCore.CoreCounts.ValueCounts | ReconcilingEntityCounts@30: ViewerCore.CoreCounts.ReconcilingEntityCounts | NodeInviteWrapper@31: NodeInviteWrapper | NodeProfileWrapper@32: NodeProfileWrapper | ServiceAccountWrapper@33: ServiceAccountWrapper | AgentSessionInviteWrapper@34: AgentSessionInviteWrapper | AssetViewWrapper@35: AssetViewWrapper | IngressWrapper@36: IngressWrapper }
}
"####,
        holds: &[
            "SystemConfigWrapper",
            "NodeWrapper",
            "NetworkPolicyWrapper",
            "SpaceDomainPolicyWrapper",
            "NodeAccessPolicyWrapper",
            "AuthzGrantTemplateWrapper",
            "AuthzGrantWrapper",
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
            "ServiceAccountWrapper",
            "AgentSessionInviteWrapper",
            "AssetViewWrapper",
            "IngressWrapper",
        ],
    },
    Type {
        name: "CreatedLink",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CreatedLink {
    token@1: string
    id@2: u64
    expires_at@3: i64
}
"####,
        holds: &[],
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
        text: r####"// Reserve the ID and epoch before any exchange. The highest epoch
// is the only write target. While pending it accepts no encrypted values.
// Older established epochs remain usable for retained ciphertext.
// An absent space_id denotes the system scope for ingress certificates.
type CustodialKey {
    id@1: u64
    space_id@2: ?u64
    epoch@3: u64
    state@4: oneof { Pending@1: CustodialKey.Pending | Established@2: CustodialKey.Established }
    law establish_once (Instance)
    law pending_on_create (Instance)
    law fixed_scope (Instance)
    law scope_epoch (Entity)
    law atomic_establishment (Global): The leader establishes the key, its
        recovery and the initial TDH2a pair in one event immediately after the
        signed CustodianContribution for this pending key. Both events commit
        together. Loss of all holders requires recovery.
    law rotation (Global): Each new key has a higher epoch than every earlier
        key in its scope.
    law retention (Global): Keep the current key of each existing scope and
        every key referenced by a retained Secret version, including a pinned
        version. Retire remaining pairs and remove recovery records and mint
        evidence when deleting the key.
}
"####,
        holds: &["CustodialKey.Pending", "CustodialKey.Established"],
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
        text: r####"// One offline recovery path per root and established epoch. All copies
// use the root public key regardless of the SMK recovery strategy. A new
// assignment or operational pair needs no additional recovery copy.
type CustodialKeyRecovery {
    id@1: u64
    key_id@2: u64
    root_key_id@3: u64
    material@4: oneof { Standard@1: CustodialKeyRecovery.Standard | Threshold@2: CustodialKeyRecovery.Threshold }
    law never_updated (Instance)
    law one_per_root (Entity)
    law active_recipient (Global)
    law suite (Global)
    law binding (Global): Each wrap authenticates the cluster, root, custodial
        key ID, scope, epoch, suite and contributor role. Threshold wraps also
        bind both original verification points. Their sum must equal the
        custodial public key.
    law original_wrap (Global): At establishment the root and custodian wrap
        hash must match the immediately preceding CustodianContribution.
        Standard commits to wrapped_private_key. TDH2a commits to
        wrapped_custodian_share and the recovery points must match the first
        pair. Check a replacement root's new wraps through root rotation.
    law recovery (Global): Verify the recovered private key against the public
        key, or each share against its point and the pair against the public
        key. Test a retained value when available. Restore threshold service
        with fresh pairs. Never reinstall a retired pair or its shares.
}
"####,
        holds: &[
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
    wrapped_private_key@1: AsymmetricWrap  [redacted partition]
}
"####,
        holds: &["AsymmetricWrap"],
    },
    Type {
        name: "CustodialKeyRecovery.Threshold",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodialKeyRecovery.Threshold {
    // These commitments survive retirement of the original pair.
    custodian_point@1: [32]u8
    primary_point@2: [32]u8
    // Each contributor independently wraps its part of one matched
    // pair to the same root.
    // Tdh2a wraps both coordinates of each contributor together.
    wrapped_custodian_share@3: AsymmetricWrap  [redacted partition]
    wrapped_primary_share@4: AsymmetricWrap  [redacted partition]
}
"####,
        holds: &["AsymmetricWrap"],
    },
    Type {
        name: "CustodialWriteParts",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Once the scope has a public key, writing needs no custodian online.
// The custodial digest is SHA-256 of "OpenDeploy/custodial-write/v1",
// the event header hash and the ordered authored mutation hashes.
// For the first Secret, omit value and sealed from the proposal and
// commit to H(varint(key_id)), H(encrypted_value) and H(canonical DataKeyWrap).
// Acceptance prepends the digest of the redacted partition to these
// three commitments.
// The keeper seals the wrap against the resolved ID and content hash.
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
    // SHA-256 of the canonical AsymmetricWrap supplied with confirmation.
    recovery_hash@5: [32]u8
    law suite (Value)
    law immutable_evidence (Instance)
    law one_mint (Entity)
    law pending_epoch (Global)
    law establishment (Global): Accept the contribution and the immediately
        following primary establishment together in one core block. Verify
        possession against the offer. Standard establishes the custodian point
        as the public key. TDH2a establishes the sum of both points and
        records the matching proofs in the first pair. The holder's recovery
        wrap must match recovery_hash.
    law historical_evidence (Global): Retain the contribution with its key.
        Check the leader, assignment and recovery root at the mint. A later
        change of leader, root or holder or retirement of a pair leaves the
        original evidence intact. It grants no current authority.
    law mint (Access): Only the member node named by the covering assignment
        may author this create through AcquireCustody. Verify the offer with
        the authorised leader's Node.signing_public_key and the event with the
        holder's Node.signing_public_key. Both checks apply when the leader is
        also the custodian.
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
// a copy of the existing primary share. Adding a replica creates no new
// pair. Only the points and proofs enter this record. Standard uses no
// operational pair.
type CustodianPair {
    id@1: u64
    key_id@2: u64
    assignment_id@3: u64
    custodian_point@4: [32]u8
    primary_point@5: [32]u8
    custodian_proof@6: CustodianPair.ShareProof
    primary_proof@7: CustodianPair.ShareProof
    law two_coordinates (Value)
    law never_updated (Instance)
    law one_pair (Entity)
    law assigned_space (Global)
    law established_key (Global)
    law verified_pair (Global): Verify both proofs of possession for this
        cluster, suite, key, assignment and establishment exchange. The points
        sum to the custodial public key. Commit the first pair with the key
        and its recovery record.
    law authenticated_join (Global): An additional pair requires a fresh
        authenticated join. Only the joining holder receives the masked share
        from an existing holder. Erase the offsets after establishment.
    law retirement (Global): Stop serving this pair, including pending
        releases. Erase the primary share on all replicas. A later admission
        establishes a fresh pair under a new ID. Retirement preserves the
        epoch's independent recovery path.
    law assigned_system (Global)
    law threshold_suite (Global)
}
"####,
        holds: &["CustodianPair.ShareProof"],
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
        name: "CustodyAssignment",
        entity: Some(39),
        linked: true,
        split: false,
        text: r####"// One explicit designation per holder. AllSpaces includes future spaces.
// An empty ExactSpaces list with system set designates a system-only holder.
// A designation survives disconnects. It confers no permission to reveal.
type CustodyAssignment {
    id@1: u64
    holder@2: oneof { NodeId@1: u64 | UserId@2: u64 }
    spaces@3: oneof { AllSpaces@1: CustodyAssignment.AllSpaces | ExactSpaces@2: CustodyAssignment.ExactSpaces }
    system@4: bool
    law scope (Value)
    law fixed_holder (Instance)
    law one_per_node (Entity)
    law one_per_user (Entity)
    law member_node (Global)
    law active_user (Global)
    law removal (Global): Remove the designation when a holder loses
        eligibility. For every scope removed, retire affected pairs in the
        same operation. For Standard, reserve a new pending epoch immediately
        and refuse new values until it is established. Existing ciphertexts
        keep their original key ID.
    law designation (Access): Custody requires explicit authenticated
        designation. A control change cannot create an assignment. Primary and
        keeper membership, voting rights, grants, profiles and placement
        confer no custody.
}
"####,
        holds: &[
            "CustodyAssignment.AllSpaces",
            "CustodyAssignment.ExactSpaces",
        ],
    },
    Type {
        name: "CustodyAssignment.AllSpaces",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodyAssignment.AllSpaces {
}
"####,
        holds: &[],
    },
    Type {
        name: "CustodyAssignment.ExactSpaces",
        entity: None,
        linked: false,
        split: false,
        text: r####"type CustodyAssignment.ExactSpaces {
    ids@1: []u64
}
"####,
        holds: &[],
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
        name: "DataKeyWrap",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The writer creates this inner wrap using the scope's public key.
// Its ciphertext holds the encrypted DEK. The keeper seals the whole
// encoded record before storage and opens that seal for a release.
type DataKeyWrap {
    point@1: [32]u8
    ciphertext@2: bytes
    challenge@3: [32]u8
    response@4: [32]u8
    // A second ephemeral point under the independent base for TDH2a.
    second@5: ?[32]u8
    // The original author and first mutation before assignment and sealing.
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
    law deployment_identity (Entity): Within a space each deployment has a
        unique DNS label derived from its name as specified by DeploymentName.
    law address_refs_resolve (Entity)
    law cross_deployment_mounts_resolve (Entity)
    law address_refs_in_reach (Entity): Each AddressEnv names a peer in the
        same space or the default space. OwnAddressEnv uses the receiving
        instance and creates no dependency.
    law mount_sources_in_reach (Entity): Every cross-deployment mount names a
        deployment in the space of this deployment or in the default space.
    law volume_held_once (Entity): No two deployments have the same volume:
        volume_id when it is present, the id otherwise.
    law host_port_forwarded_once (Entity): No two deployments on a node
        forward the same host port of a protocol.
    law placement_nodes_are_members (Global)
    law stopped_after_write_on_draining_node (Global): Creating or updating a
        Deployment whose node is draining requires the written deployment to
        be stopped.
    law pinned_values_in_reach (Global): Every secret, plain value and asset
        the spec pins is in the space of this deployment or in the default
        space.
    law resources_within_node_capacity (Global): Creating a Deployment that
        states resources, or updating one so that they change, requires each
        to be no greater than the capacity its node states: memory_bytes its
        memory, cpu_millis 1000 times its CPUs, and the count of a kind its
        devices of the kind. A node that states no capacity takes no
        deployment that states resources.
    law delete_needs_unnamed (Global): A Deployment cannot be deleted while
        another Deployment names it in an address reference or in a cross-
        deployment mount, or while an Ingress, a NetworkPolicy, an AuthzGrant
        or an AuthzGrantTemplate names it. An Instance of it that has not
        ended does not stop the delete.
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
    law runs_as (Access): Creating or updating a Deployment that names a
        ServiceAccount requires service_account.run_as on that account. An
        update requires it for the account of the stored deployment as well.
    law pins (Access): Creating or updating a Deployment requires the view
        permission for every file pinned by the proposed spec, including
        unchanged pins. Each Secret requires secret.view, each PlainValue
        requires plain_value.view and each Asset requires asset.view. Pinning
        requires no secret.reveal. Removing a pin requires no permission on
        the removed file.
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
    service_account@4: ?u64
    // Allows the privilege check without disclosing host paths.
    uses_host_mounts@5: bool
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
    law port_forwarding_needs_virtual (Value)
    law port_forwards_distinct (Value): No two entries of port_forwarding have
        the same protocol and host_port.
}
"####,
        holds: &[
            "Deployment.ContainerSpec.NetworkingConfig.NetworkingMode",
            "Deployment.ContainerSpec.NetworkingConfig.PortForward",
        ],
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
    placement@2: oneof { DedicatedNodesScheduling@1: Deployment.Scheduling.DedicatedNodesScheduling }
    restart_generation@3: u32
    law restart_moves_by_one (Instance)
    law restart_needs_running (Instance)
}
"####,
        holds: &["Deployment.Scheduling.DedicatedNodesScheduling"],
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
        name: "EncryptedContribution",
        entity: None,
        linked: false,
        split: false,
        text: r####"type EncryptedContribution {
    request_hash@1: [32]u8
    // Standard identifies the holder's assignment. Both threshold
    // contributions name the same committed pair.
    source@2: oneof { CustodyAssignmentId@1: u64 | CustodianPairId@2: u64 }
    role@3: EncryptedContribution.ShareRole
    ephemeral@4: [32]u8
    ciphertext@5: bytes
    signature@6: ?bytes
    // The public verification point for this holder.
    verification@7: [32]u8
}
"####,
        holds: &["EncryptedContribution.ShareRole"],
    },
    Type {
        name: "EncryptedContribution.ShareRole",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum EncryptedContribution.ShareRole { Primary=1, Custodian=2 }
"####,
        holds: &[],
    },
    Type {
        name: "Enrollment",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The proposed secondary's immutable reported.identifier and the signed
// request's common name are the lowercase hexadecimal SHA-256 digest of
// the Ed25519 public key encoded as DER SubjectPublicKeyInfo.
type Enrollment {
    // Empty when the write is signed by a registered NodeInviteKey.
    invite@1: string
    write@2: AuthoredWrite
    certificate_request@3: bytes
    cluster_protocol_version@4: u32
    // For signed invites the worker also proves possession of its
    // permanent Ed25519 signing key over the ASCII bytes of
    // "OpenDeploy worker enrollment v1" followed by the 32-byte
    // WriteProof challenge. Only the invite signature enters the log.
    worker_signature@5: ?bytes
}
"####,
        holds: &["AuthoredWrite"],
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
        text: r####"enum Failure.Reason { Invalid=1, Denied=2, Missing=3, Conflict=4, Expired=5, Unavailable=6, Busy=7 }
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
    // The placement node is the only eligible listener. With no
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
    law local_listener (Global): A listener may omit its node selector or name
        the placement node of the target deployment.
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
    service_account_id@2: u64
    instance_id@3: u64
    node_id@4: u64
    secret_hash@5: [32]u8  [redacted partition]
    // Optional Ed25519 write key supplied by the instance and endorsed by its node.
    signing_public_key@6: ?[32]u8
    law never_updated (Instance)
    law end_on_upgrade (Instance): Only System.ApplyControl entering
        VerifiedWrites can delete an instance session.
}
"####,
        holds: &[],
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
    artifact@1: string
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
    running_artifact@2: string  [redacted partition]
    status@3: InstanceStatus.RunnerStatus.RunningStatus
    number_of_restarts@4: u32
    last_restart_at@5: ?i64
    network_diagnostics@6: []string  [redacted partition]
    exit_code@7: ?i32  [redacted partition]
    // Set on a crashed status that the agent caused, by ending the
    // container itself or by failing to start it, and on one the kernel
    // caused by an OOM kill. A container that exited on its own has
    // none: exit_code says how it ended.
    crash_reason@8: ?InstanceStatus.RunnerStatus.CrashReason  [redacted partition]
    // The ids of the devices of the node the run holds, as the capacity
    // of the node states them.
    devices@9: []string  [redacted partition]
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
        name: "Invitation",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Invitation {
    label@1: ?string
    max_uses@2: u32
    expires_in_days@3: ?u32
    grants@4: []oneof { AuthzRules@1: AuthzRules | AuthzTemplateGrant@2: AuthzGrant.AuthzTemplateGrant }
}
"####,
        holds: &["AuthzRules", "AuthzGrant.AuthzTemplateGrant"],
    },
    Type {
        name: "InviteAcceptance",
        entity: None,
        linked: false,
        split: false,
        text: r####"type InviteAcceptance {
    link@1: UserLink
    name@2: string
    credentials@3: NewCredentials
}
"####,
        holds: &["UserLink", "NewCredentials"],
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
        text: r####"// A list of violations for each mutation, in the order of the write.
// truncated says the check stopped before every law was checked: the entity
// and global laws are checked only when no value and no instance law is
// broken.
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
        name: "LinkDetails",
        entity: None,
        linked: false,
        split: false,
        text: r####"type LinkDetails {
    user_name@1: ?string
}
"####,
        holds: &[],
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
    passkey_required@2: bool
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
        text: r####"enum Malformed.MalformedReason { OperationUnknown=1, NoMutations=2, Header=3, Body=4, EntityTwice=5, ValueType=6 }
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
        text: r####"// Sign SHA-256 over the UTF-8 domain OpenDeploy/custody-mint/v1
// followed by the canonical MintTerms in tag order. Resolve the
// verification key from the leader authorised for this cluster and
// leadership epoch. Absence is confined to development without signing.
type MintOffer {
    terms@1: MintOffer.MintTerms
    signature@2: ?bytes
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
    leader@2: u64
    leadership_epoch@3: u64
    assignment_id@4: u64
    suite@5: CustodySuite
    key_id@6: u64
    space_id@7: ?u64
    key_epoch@8: u64
    root_id@9: u64
    // SHA-256 of the active root's canonical recovery_public_key.
    recovery_key_hash@10: [32]u8
    primary_point@11: ?[32]u8
    // Fresh random challenge for this single reservation.
    attempt@12: [32]u8
}
"####,
        holds: &["CustodySuite"],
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
    law peers_in_different_spaces (Global): The space of the source is not the
        space of the destination, where the space of a deployment peer is the
        space of its deployment.
    law permissions (Access): Viewing a NetworkPolicy requires
        network_policy.view. Creating one requires network_policy.manage.
        Updating or deleting one requires both.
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
        name: "NewAdmin",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NewAdmin {
    proof@1: RootProof
    name@2: string
    password@3: ?string
}
"####,
        holds: &["RootProof"],
    },
    Type {
        name: "NewCredentials",
        entity: None,
        linked: false,
        split: false,
        text: r####"// A credential choice must satisfy the cluster sign-in policy.
type NewCredentials {
    password@1: ?string
    register_passkey@2: bool
}
"####,
        holds: &[],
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
        text: r####"// A worker joins by enrolment. Genesis and a signed ControlRecord can
// admit a control-only member directly. A control member can also be
// an existing worker. See docs/engineering/api.md, Node enrolment.
//
// - The request is a write of the operation of enrolment requests,
// authored by the node invite whose link the machine followed. It states
// the node whole, in the status EnrollmentRequested.
// - identifier is the SHA-256 of the public key of the node, so no other
// machine can ask for it, and it is unique.
// - A user accepts a request, which names the node, states the time it was
// enrolled and makes it a member, or rejects it, which leaves it
// EnrollmentCancelled for good. Each is an update of the node through the
// one write.
// - Health and connectivity are observations. Losing contact does not
// change membership, placement eligibility or draining status.
// - reported holds the machine's own facts, including which key material
// it can use locally. The node writes these when they differ from its
// projection. It keeps the previous value for a hardware or network fact
// it cannot read. It withdraws its key material report if it cannot check
// the store. Usage belongs in metrics, release, proxy and profile outcomes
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
// control-only member has no capability. Primary and keeper membership
// come from the current ControlStatement alone.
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
    // preserves it. The node generates the signing key separately from
    // its transport credentials and any custody material.
    signing_public_key@8: bytes
    capabilities@9: Node.NodeCapabilities
    law enrollment_is_worker (Value)
    law control_only (Value)
    law one_reconciler_of_a_release (Value)
    law capabilities_fixed (Instance)
    law release_needs_current_time (Instance): Stating a new value of release
        requires release.time to be within 300000 milliseconds of the time of
        the block that holds the write.
    law signing_identity (Instance)
    law node_name (Entity)
    law node_identifier (Entity)
    law primary_not_drained (Global): Keep the current leader and standbys
        active. Remove a node from control before draining or evicting it.
        Evict a departing control-only member in the same control change. A
        departing worker retains its worker membership.
    law profile_reference_current (Global): Every Node that references a
        NodeProfile states the current version of that profile.
    law membership (Global): An active node with no capability must be the
        leader or a standby in the current control statement. Admission binds
        the new node ID and signing key to the statement and verifies the
        machine identity. This path creates no worker, grant or custody
        assignment.
    law permissions (Access): Viewing or updating a Node requires node.view or
        deployment.view in at least one space allowed to run on that node. A
        deployment.view grant for an exact deployment counts in its space.
        Both decisions use effective permissions after denies. A client viewer
        receives reported.key_material only with cluster.view.
    law changes (Access): Control-only admission and removal follow
        ControlRecord. For ordinary worker writes accepting or rejecting an
        enrolment request requires node.enrol. Evicting a worker requires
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
    identifier@1: string
    underlay_address@2: oneof { IPv4Address@1: IPv4Address | IPv6Address@2: IPv6Address }
    wg_public_key@3: string
    host_addresses@4: []oneof { IPv4Address@1: IPv4Address | IPv6Address@2: IPv6Address }
    architecture@5: ?Node.NodeReported.CpuArchitecture
    capacity@6: ?Node.NodeReported.NodeCapacity
    // the release of the agent that runs
    release@7: ?Node.NodeReported.RunningRelease
    // The complete inventory of locally usable material, by ID only.
    // Absent on enrolment, before a successful check and on a node
    // with neither duties nor material. A holder that checked its
    // store and found nothing reports four empty lists.
    key_material@8: ?Node.NodeReported.KeyMaterialStatus  [redacted partition]
}
"####,
        holds: &[
            "IPv4Address",
            "IPv6Address",
            "Node.NodeReported.CpuArchitecture",
            "Node.NodeReported.NodeCapacity",
            "Node.NodeReported.RunningRelease",
            "Node.NodeReported.KeyMaterialStatus",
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
        name: "Node.NodeReported.KeyMaterialStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Node.NodeReported.KeyMaterialStatus {
    // Locally usable PrimaryMaster and Keeper slots for this node.
    machine_slots@1: []u64
    // Standard custody. Each ID names an established key held locally.
    private_keys@2: []u64
    // Every primary replica needs its side of every live TDH2a
    // pair. Custodian shares require a separate assignment.
    primary_shares@3: []u64
    custodian_shares@4: []u64
    law sorted_unique (Value): Each list holds its IDs in strictly increasing
        order.
}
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
        text: r####"enum NodeAccessPolicy.NodeAccessRule.NodeAccessSelector.ExactNodePermissions.NodePermission { RunDeployments=1 }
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
        name: "NodeCertificate",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeCertificate {
    node_id@1: u64
    node_name@2: string
    ca_certificate@3: bytes
    node_certificate@4: bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "NodeInvite",
        entity: Some(29),
        linked: true,
        split: true,
        text: r####"// A link that a machine which holds it follows to request enrolment. Built on
// 2026-12-06 without keys. See docs/engineering/api.md, Node enrolment.
//
// - A user with node.enrol creates an invite. Signed copies carry a
// deferred NodeInviteKey create. All copies share this record's use limit.
// The secret seed stays with the installer. Legacy invites have a bearer.
// - A request for enrolment is the create of a node, authored by the invite.
// The next primary event counts the use in the same block.
// - An invite gives no membership. The node it creates waits for a user to
// accept it.
// - max_uses is the budget of the invite: it bounds the nodes a holder of
// the link can create. A node that is rejected stays counted. A create
// states 1 to 1000, as a rule of the create.
// - max_uses, expires_at and revoked_at are checked by the rule that accepts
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
    revoked_at@6: ?i64
    // Empty for signed invites. Only legacy invitations use a bearer.
    link_key@7: string  [redacted partition]
    law uses_within_limit (Value)
    law uses_only_grow (Instance)
    law revoked_once (Instance)
    law never_deleted (Instance)
    law fixed_after_creation (Instance)
    law permissions (Access): Creating a NodeInvite requires node.enrol.
        Viewing or revoking one requires node.view and node.enrol.
}
"####,
        holds: &[],
    },
    Type {
        name: "NodeInviteKey",
        entity: Some(49),
        linked: true,
        split: false,
        text: r####"// One copy of a NodeInvite link. The issuer signs the create with
// ID zero at copy time. Registration assigns the ID independently of
// redemption. Both operations require a live issuer and an open parent.
type NodeInviteKey {
    id@1: u64
    invite_id@2: u64
    issuer_signing_key_id@3: u64
    public_key@4: [32]u8
    // SHA-256 digest of the cluster CA public key in the install URL.
    ca_fingerprint@5: [32]u8
    law issuer (Access): Only a live UserSigningKey belonging to a user with
        node.enrol can sign this create. Each use must recheck that authority
        and the parent policy.
    law unique_copy (Global): The public key must be unique across
        UserInviteKey, UserRecoveryKey and NodeInviteKey records, including
        spent and expired copies.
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
// write and lists no failure. A node reads the version from the entity of
// its projection.
// - A failure names the part that failed. The status holds no time: the
// write of the status states when it was made.
// - node_version covers the profile, shared or inline, since a write of a
// shared profile updates every node that references it. The profile is
// applied unless failures lists a section of it.
// - A node of a release up to v0.0.643 states none, and a node has none
// until its first outcome.
type NodeReportedStatus {
    node_id@1: u64
    node_version@2: u32
    // the accounts the profile lists that the machine does not have; what
    // the profile states of them is written and gives nothing until the
    // account exists
    missing_accounts@3: []string  [redacted partition]
    failures@4: []NodeReportedStatus.ReconcileFailure  [redacted partition]
    // the last status of the instance of the proxy, with the release it is
    // of; absent on a node that is told no proxy release
    proxy@5: ?NodeReportedStatus.ProxyStatus  [redacted partition]
    // the versions of the runtimes the machine has installed
    runtime_versions@6: string  [redacted partition]
    law permissions (Access): Viewing a NodeReportedStatus requires its node
        to be visible.
}
"####,
        holds: &[
            "NodeReportedStatus.ReconcileFailure",
            "NodeReportedStatus.ProxyStatus",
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
        name: "NodeReportedStatus.ReconcileFailure",
        entity: None,
        linked: false,
        split: false,
        text: r####"type NodeReportedStatus.ReconcileFailure {
    part@1: NodeReportedStatus.ReconcileFailure.ReconcilePart
    reason@2: string
}
"####,
        holds: &["NodeReportedStatus.ReconcileFailure.ReconcilePart"],
    },
    Type {
        name: "NodeReportedStatus.ReconcileFailure.ReconcilePart",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum NodeReportedStatus.ReconcileFailure.ReconcilePart { Release=1, Proxy=2, ProfileSsh=3, ProfileSudo=4, Dependencies=5 }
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
        text: r####"// What the one write answers with when it refuses a write.
//
// Built: the messages of api-contract/model_write_operations.proto. No
// endpoint answers with them yet.
//
// An error is of one class: the first of the order below that has anything.
//
// 1. Malformed: the request is not an operation.
// 2. RuleRejection, for a rule that reads the request alone.
// 3. LawViolations of the value level. The three so far are found before
// the operation is queued.
// 4. Busy: the primary did not queue the operation, or did not run it.
// 5. AccessRejection, the first check inside the operation.
// 6. Stale.
// 7. RuleRejection, for a rule that reads the state.
// 8. LawViolations: the instance laws, then the entity and global laws.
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
        name: "PasskeyRegistration",
        entity: None,
        linked: false,
        split: false,
        text: r####"type PasskeyRegistration {
    credential_id@1: bytes
    client_data_json@2: bytes
    attestation_object@3: bytes
    transports@4: []string
}
"####,
        holds: &[],
    },
    Type {
        name: "PasswordChange",
        entity: None,
        linked: false,
        split: false,
        text: r####"type PasswordChange {
    current@1: ?string
    next@2: string
}
"####,
        holds: &[],
    },
    Type {
        name: "PasswordCredentials",
        entity: None,
        linked: false,
        split: false,
        text: r####"type PasswordCredentials {
    username@1: string
    password@2: string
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
    key@2: string  [redacted partition]
    space_id@3: u64
    value@4: string  [redacted partition]
    directory_id@5: ?u64
    law fixed_after_creation (Instance)
    law plain_value_sibling_key (Entity)
    law directory_in_space (Global)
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
        name: "PreparedRoot",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Staged records for the proposed root. The customer validates these
// against the authenticated key inventory before confirming the exchange.
// The proposed IDs must still be available at commit.
type PreparedRoot {
    root@1: RootKey
    slots@2: []SecretKeyslot
    custody@3: []CustodialKeyRecovery
    law replacement_only (Value)
    law matching_wraps (Value)
}
"####,
        holds: &["RootKey", "SecretKeyslot", "CustodialKeyRecovery"],
    },
    Type {
        name: "RecoveryRedemption",
        entity: None,
        linked: false,
        split: false,
        text: r####"type RecoveryRedemption {
    link@1: UserLink
    credentials@2: NewCredentials
}
"####,
        holds: &["UserLink", "NewCredentials"],
    },
    Type {
        name: "RedemptionContext",
        entity: None,
        linked: false,
        split: false,
        text: r####"type RedemptionContext {
    tenant@1: [32]u8
    issuer_key@2: [32]u8
    issued_at@3: i64
    relying_party_id@4: string
    recovery@5: ?RedemptionContext.RecoveryPlan
}
"####,
        holds: &["RedemptionContext.RecoveryPlan"],
    },
    Type {
        name: "RedemptionContext.RecoveryPlan",
        entity: None,
        linked: false,
        split: false,
        text: r####"type RedemptionContext.RecoveryPlan {
    record@1: UserRecovery
    user_version@2: u32
    invite@3: ?u64
    credentials@4: []UserKey
}
"####,
        holds: &["UserRecovery", "UserKey"],
    },
    Type {
        name: "RegistrationOptions",
        entity: None,
        linked: false,
        split: false,
        text: r####"type RegistrationOptions {
    options@1: PasskeyOptions
    relying_party_name@2: string
    user_handle@3: bytes
    user_name@4: string
    display_name@5: string
    algorithms@6: []i32
    excluded_credential_ids@7: []bytes
    require_resident_key@8: bool
}
"####,
        holds: &["PasskeyOptions"],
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
    content_hash@5: [32]u8
    expires_at@6: i64
    observed_core_head@7: [32]u8
    purpose@8: ReleaseContext.ReleasePurpose
    custodial@9: bool
    issued_at@10: i64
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
        text: r####"enum ReleaseContext.ReleasePurpose { SessionReveal=1, RuntimeInput=2, IngressCertificate=3 }
"####,
        holds: &[],
    },
    Type {
        name: "ReleaseContext.Requester",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum ReleaseContext.Requester { UserSession=1, AgentSession=2, InstanceSession=3, Node=4 }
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
    request_id@2: [32]u8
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
    signature@3: ?bytes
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
    content@1: oneof { PrimaryValue@1: ReleasedValue.PrimaryValue | CustodialRelease@2: ReleasedValue.CustodialRelease }
}
"####,
        holds: &[
            "ReleasedValue.PrimaryValue",
            "ReleasedValue.CustodialRelease",
        ],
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
    primary@2: ?EncryptedContribution
    custodian@3: EncryptedContribution
}
"####,
        holds: &["CustodialWriteParts", "EncryptedContribution"],
    },
    Type {
        name: "ReleasedValue.PrimaryValue",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ReleasedValue.PrimaryValue {
    data@1: bytes
}
"####,
        holds: &[],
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
}
"####,
        holds: &["User.UserStatus"],
    },
    Type {
        name: "RootKey",
        entity: Some(34),
        linked: true,
        split: false,
        text: r####"// The customer generates a random 32-byte recovery code offline. The
// customer's device derives a recovery key pair from the code and salt.
// Every root uses its public key for custodial recovery. Symmetric SMK
// recovery also derives separate wrapping keys for PrimaryMaster and
// Keeper. All private derivations stay on the customer's device.
// Authenticate the public key and strategy before preparing recovery
// copies. No viewer receives a RootKey.
//
// The genesis author uses root ID 0 before the first root exists.
// Later root-authored operations name an active RootKey by ID.
// Revocation stops new use. It cannot retract copies of old wraps.
// At genesis the founder derives a separate control signing key.
// Replacing recovery credentials does not change the control policy.
// A change of control root requires the preceding control root's signature.
type RootKey {
    id@1: u64
    kdf_salt@2: bytes
    recovery_public_key@3: WrapKey
    // Symmetric is the initial strategy. Asymmetric is a future option.
    smk_recovery@4: RootKey.SmkRecovery
    revoked_at@5: ?i64
    // Ed25519 administrative authority, separate from control and recovery.
    signing_public_key@6: [32]u8
    law post_quantum_smk_recovery (Value)
    law revoked_once (Instance)
    law never_deleted (Instance)
    law fixed_after_creation (Instance)
    law starts_active (Instance)
    law one_active (Entity)
    law distinct_key (Entity)
    law complete_recovery (Global): The active root has a recovery slot for
        each current or retained PrimaryMaster and Keeper version and a
        CustodialKeyRecovery for each retained established CustodialKey.
        Pending epochs have no recovery copy. Establish each new key and its
        recovery together.
    law replacement (Global): Before replacing a root, the customer checks the
        new recovery material against every required key. Recheck coverage at
        commit. Create the replacement, publish its recovery entries and
        revoke the old root in one operation. An incomplete replacement leaves
        the old root active.
    law rotate (Access): After bootstrap only a cluster administrator acting
        in person may replace the root, including after loss of the code. An
        agent session cannot rotate it.
}
"####,
        holds: &["WrapKey", "RootKey.SmkRecovery"],
    },
    Type {
        name: "RootKey.SmkRecovery",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum RootKey.SmkRecovery { Symmetric=1, Asymmetric=2 }
"####,
        holds: &[],
    },
    Type {
        name: "RootProof",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Evidence of root authority bound to this cluster, operation, request
// and fresh exchange. The recovery code and private key stay on the
// customer's device. The proof mechanism is still under review.
type RootProof {
    root_key_id@1: u64
    proof@2: bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "RootReplacement",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The customer derives the replacement key pair locally and chooses the
// new root's SMK recovery strategy independently of the previous root.
type RootReplacement {
    kdf_salt@1: bytes
    recovery_public_key@2: WrapKey
    smk_recovery@3: RootKey.SmkRecovery
}
"####,
        holds: &["WrapKey", "RootKey.SmkRecovery"],
    },
    Type {
        name: "RootSlotRequest",
        entity: None,
        linked: false,
        split: false,
        text: r####"// For a symmetric replacement the customer opens the current recovery
// copies locally and returns one SymmetricWrap per slot in the same order.
// Each new wrap binds the replacement root, cluster, purpose and version.
// If the old code is lost, the customer needs independent access to every
// required key from its surviving holder. The recovery code and plaintext
// SMKs stay out of this exchange.
type RootSlotRequest {
    current@1: RootKey
    replacement@2: RootKey
    slots@3: []SecretKeyslot
    law recovery_only (Value)
}
"####,
        holds: &["RootKey", "SecretKeyslot"],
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
        text: r####"enum RuleRejection.OperationRule { NotWritable=1, BuiltinStated=2, VolumeIdStated=3, Unchanged=4, AssetContentNotStored=5, NodeFieldsFixed=6, NodeStatusChange=7, DeploymentNotStopped=8, NodeInviteForm=9, NodeHasDeployments=10, NodeRelease=11, AgentSessionInviteForm=12, MoveShape=13, MoveSameSpace=14, MoveReferrersDiffer=15, MoveMutationsDiffer=16, MoveToSystemSecret=17, MoveNotStopped=18, MoveReferrerPinsOldVersion=19, MoveNamedBySettings=20, MoveContentNotLocal=21, MoveOfSystemSecret=22, SettingsLargeAssetsNotLocal=23, SecretsLocked=24, SettingsWebCertificate=25, SettingsListeners=26, StatusVersionsNotInOrder=27, AcmeFailureShape=28, AcmeFailureChangesMore=29, AcmeReportShape=30, AcmeReportChangesMore=31, AcmeReportRetryTooLate=32, AcmeCertificateShape=33, AcmeCertificateChangesMore=34, AcmeCertificateInvalid=35, NodeEnrollmentShape=36, NodeEnrollmentForm=37, NodeEnrollmentInviteClosed=38, NodeEnrollmentUnderlayFamily=39, SecretValueShape=40, SecretPlacementShape=41, ViewedUpdatesShape=42, ViewedUpdateChangesMore=43, ViewedUpdateForm=44, AgentSessionRequestExpired=45, UserApprovalShape=46, UserApprovalChangesMore=47, NodeReportShape=48, NodeReportChangesMore=49, NodeReportForm=50, NodeReportUnderlayFamily=51, NodeStatusShape=52, NodeStatusForm=53, InstanceSessionShape=54, InstanceSessionAccount=55, AgentSessionRequestShape=56, AgentSessionRequestForm=57, AgentSessionRequestInviteClosed=58, AgentSessionRequestPending=59 }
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
        name: "Secret",
        entity: Some(4),
        linked: true,
        split: true,
        text: r####"// A secret with no space is a system secret. Administrators can use system
// credentials in cluster settings. The platform manages system
// secrets whose key begins with "internal.". In a space the same prefix
// has no special meaning.
//
// The primary holds the cluster CA, its own certificate and key, and the
// workload CA. An issued ACME attempt pins the exact version of its
// internal certificate secret. Only nodes publishing that hostname receive
// the certificate and key.
type Secret {
    id@1: u64
    key@2: string
    // absent: a system secret
    space_id@3: ?u64
    // Every stored version has a seal. Write requests and viewer records
    // omit it.
    sealed@4: ?oneof { PrimarySealed@1: Secret.PrimarySealed | CustodialSealed@2: Secret.CustodialSealed }  [redacted partition]
    // Only primary credentials carry plaintext on the wire. A space write
    // supplies separate encrypted parts. Viewer records omit all content.
    value@5: ?bytes  [redacted partition]
    directory_id@6: ?u64
    law system_secret_has_no_directory (Value)
    law fixed_after_creation (Instance)
    law secret_sibling_key (Entity)
    law directory_in_space (Global)
    law delete_needs_unused (Global): A Secret cannot be deleted while a
        Deployment version in use or a current Ingress pins it, the
        SystemConfig names it, or an AcmeIssuanceAttempt names it as its
        certificate.
    law protection (Global): A stored space secret uses CustodialSealed for
        its space. An issued ingress private key uses CustodialSealed for the
        system scope. Other system secrets use PrimarySealed.
    law key_epoch (Global): For each new custodial value the writer generates
        a fresh DEK and wraps it using the highest epoch for the secret's
        space_id. That epoch must be Established. A Pending epoch blocks new
        values even if an earlier key is available. A rename or directory
        change that retains the value preserves the entire seal, including
        key_id, even after rotation.
    law permissions (Access): For secrets in a space, viewing requires
        secret.view, creation requires secret.write, updating requires
        secret.view and secret.write, and deletion requires secret.view and
        secret.delete.
    law internal_access (Access): The primary manages internal secrets. An
        ACME initiator may write only the certificate secret of its own
        attempt. No session or link may create, change, reveal or delete one.
        SystemConfig, Deployment and Ingress may never pin one.
    law system (Access): Viewing the metadata of any system secret requires
        cluster.view. Creating an administrator-managed system secret requires
        cluster.configure. Updating or deleting it requires cluster.view and
        cluster.configure. Only SystemConfig may pin it. No Deployment or
        Ingress may pin a system secret.
}
"####,
        holds: &["Secret.PrimarySealed", "Secret.CustodialSealed"],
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
    // The keeper encrypts that same DataKeyWrap with its own key.
    sealed_dek_wrap@4: Secret.CustodialSealed.KeeperSeal
}
"####,
        holds: &["Secret.CustodialSealed.KeeperSeal"],
    },
    Type {
        name: "Secret.CustodialSealed.KeeperSeal",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Secret.CustodialSealed.KeeperSeal {
    keeper_key_version@1: u32
    ciphertext@2: bytes
    nonce@3: bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "Secret.PrimarySealed",
        entity: None,
        linked: false,
        split: false,
        text: r####"type Secret.PrimarySealed {
    master_key_version@1: u32
    // The primary encrypts the credential directly with its master key.
    ciphertext@2: bytes
    nonce@3: bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "SecretKeyslot",
        entity: Some(20),
        linked: true,
        split: true,
        text: r####"// One encrypted copy of a symmetric key for one recipient. Versions
// advance independently per purpose. The highest version is current.
// Every primary hosts the keeper. For each purpose and retained version
// each provisioned replica has its own machine slot. All replicas share
// one recovery slot per root. A new standby acquires its copies privately.
type SecretKeyslot {
    id@1: u64
    purpose@2: SecretKeyslot.KeyPurpose
    key_version@3: u32
    recipient@4: oneof { Machine@1: SecretKeyslot.Machine | Recovery@2: SecretKeyslot.Recovery }
    law never_updated (Instance)
    law machine_slot (Entity)
    law recovery_slot (Entity)
    law same_key (Global): All slots for one purpose and version wrap the same
        key. Authenticate cluster, recipient, purpose and version. A new
        version uses fresh material and a higher number. No slot holds a
        custodial share or seed.
    law machine_holder (Global): Only the current leader and standbys can hold
        machine slots for either purpose. Remove a departing replica's slots
        in the control change. Swapping leader and standby preserves their
        slots.
    law active_recipient (Global)
    law retention (Global): Keep machine access and active-root recovery for
        the current version of each purpose and all versions needed by
        retained secrets. PrimarySealed.master_key_version selects
        PrimaryMaster. KeeperSeal.keeper_key_version selects Keeper.
    law recovery_strategy (Global)
}
"####,
        holds: &[
            "SecretKeyslot.KeyPurpose",
            "SecretKeyslot.Machine",
            "SecretKeyslot.Recovery",
        ],
    },
    Type {
        name: "SecretKeyslot.KeyPurpose",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum SecretKeyslot.KeyPurpose { PrimaryMaster=1, Keeper=2 }
"####,
        holds: &[],
    },
    Type {
        name: "SecretKeyslot.Machine",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SecretKeyslot.Machine {
    node_id@1: u64
    // The node's local machine key protects this copy.
    wrap@2: SymmetricWrap  [redacted partition]
}
"####,
        holds: &["SymmetricWrap"],
    },
    Type {
        name: "SecretKeyslot.Recovery",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SecretKeyslot.Recovery {
    root_key_id@1: u64
    // The root holder wraps with the purpose-specific derived
    // key, or the key holder wraps to the root public key.
    wrap@2: oneof { SymmetricWrap@1: SymmetricWrap | AsymmetricWrap@2: AsymmetricWrap }  [redacted partition]
}
"####,
        holds: &["SymmetricWrap", "AsymmetricWrap"],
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
    write@1: AuthoredWrite
    parts@2: ?CustodialWriteParts
}
"####,
        holds: &["AuthoredWrite", "CustodialWriteParts"],
    },
    Type {
        name: "SecretsStatus",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SecretsStatus {
    unlocked@1: bool
    root_key_configured@2: bool
    root_key_rotation_due@3: bool
}
"####,
        holds: &[],
    },
    Type {
        name: "ServiceAccount",
        entity: Some(32),
        linked: true,
        split: false,
        text: r####"// A service account is a principal that is no person: a workload acts on
// the cluster as it. See docs/engineering/auth.md, Service accounts.
//
// - An account is in no space. Its permissions are held for the cluster.
// - An account holds what the grants that select it give
// (AuthzExactServiceAccounts). A grant for every user does
// not select it.
// - An account holds no credential. A deployment names the account it runs
// as (ContainerSpec.service_account), and the node that runs an instance
// of it creates a session for the instance (InstanceSession).
// - An account that a deployment names, or that a grant selects, is not
// deleted.
type ServiceAccount {
    id@1: u64
    name@2: string
    law service_account_name (Entity)
    law delete_needs_unused (Global): A ServiceAccount cannot be deleted while
        a Deployment runs as it, or an AuthzGrant or an AuthzGrantTemplate
        names it.
    law permissions (Access): Viewing a ServiceAccount requires
        service_account.view. Creating one requires service_account.manage.
        Updating or deleting one requires both.
}
"####,
        holds: &[],
    },
    Type {
        name: "ServiceAccountWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type ServiceAccountWrapper {
    metadata@1: WriteMetadata
    value@2: ServiceAccount
}
"####,
        holds: &["WriteMetadata", "ServiceAccount"],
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
    // User for User and Agent sessions, service account for Instance.
    principal_id@4: u64
}
"####,
        holds: &["SessionInfo.SessionKind"],
    },
    Type {
        name: "SessionInfo.SessionKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum SessionInfo.SessionKind { User=1, Agent=2, Instance=3 }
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
        name: "SigningContext",
        entity: None,
        linked: false,
        split: false,
        text: r####"// Fresh, connection-bound WebAuthn challenge material. Only the
// authenticated owner receives this context. Signing keys are public.
type SigningContext {
    tenant@1: [32]u8
    nonce@2: [32]u8
    relying_party_id@3: string
    credentials@4: []UserKey
    signing_keys@5: []UserSigningKey
    issued_at@6: i64
    agent_keys@7: []AgentSigningKey
    // Only cluster administrators receive candidate public credentials.
    pending_keys@8: []UserKey
    // The owner signs profile edits over the exact resulting body.
    // Other account fields come from AccountView.
    user_version@9: u32
    invite@10: ?u64
    user_handle@11: bytes
    write_trust@12: ControlPolicy.WriteTrust
}
"####,
        holds: &[
            "UserKey",
            "UserSigningKey",
            "AgentSigningKey",
            "ControlPolicy.WriteTrust",
        ],
    },
    Type {
        name: "SourceCheck",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SourceCheck {
    source@1: oneof { Repository@1: SourceCheck.Repository | Image@2: SourceCheck.Image }
}
"####,
        holds: &["SourceCheck.Repository", "SourceCheck.Image"],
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
        name: "Space",
        entity: Some(8),
        linked: true,
        split: false,
        text: r####"// There is no space 0. What the cluster itself holds, the system secrets,
// is in no space. Creation reserves the first pending CustodialKey
// in the same block. An assigned custodian initiates its mint later.
type Space {
    id@1: u64
    name@2: string
    law builtin_space_not_updated (Instance): The default space (1) cannot be
        updated.
    law builtin_space_undeletable (Instance): The default space (1) cannot be
        deleted.
    law space_name (Entity)
    law delete_needs_unused (Global): A Space cannot be deleted while a
        Deployment, Secret, PlainValue, VaultDirectory, Asset or
        AssetDirectory is in it, or while an address reference of a
        Deployment, a NetworkPolicy, a NodeAccessPolicy, a SpaceDomainPolicy,
        an AuthzGrant, an AuthzGrantTemplate or an explicit space list in a
        CustodyAssignment names it.
    law permissions (Access): Viewing a Space requires it to be visible.
        Creating, updating or deleting one requires space.manage.
}
"####,
        holds: &[],
    },
    Type {
        name: "SpaceDomainPolicy",
        entity: Some(21),
        linked: true,
        split: false,
        text: r####"type SpaceDomainPolicy {
    id@1: u64
    name@2: string
    disabled@3: bool
    rule@4: SpaceDomainPolicy.SpaceDomainRule
    law domain_policy_name (Entity)
    law permissions (Access): Viewing a SpaceDomainPolicy requires
        space_domain_policy.view. Creating one requires
        space_domain_policy.manage. Updating or deleting one requires both.
}
"####,
        holds: &["SpaceDomainPolicy.SpaceDomainRule"],
    },
    Type {
        name: "SpaceDomainPolicy.SpaceDomainRule",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SpaceDomainPolicy.SpaceDomainRule {
    effect@1: SpaceDomainPolicy.SpaceDomainRule.SpaceDomainEffect
    selector@2: SpaceDomainPolicy.SpaceDomainRule.SpaceDomainSelector
}
"####,
        holds: &[
            "SpaceDomainPolicy.SpaceDomainRule.SpaceDomainEffect",
            "SpaceDomainPolicy.SpaceDomainRule.SpaceDomainSelector",
        ],
    },
    Type {
        name: "SpaceDomainPolicy.SpaceDomainRule.SpaceDomainEffect",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum SpaceDomainPolicy.SpaceDomainRule.SpaceDomainEffect { Allow=1, Deny=2 }
"####,
        holds: &[],
    },
    Type {
        name: "SpaceDomainPolicy.SpaceDomainRule.SpaceDomainSelector",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SpaceDomainPolicy.SpaceDomainRule.SpaceDomainSelector {
    spaces@1: oneof { AuthzSpaceValues@1: AuthzSpaceValues | AuthzAllSpaces@2: AuthzAllSpaces }
    domains@2: oneof { ExactDomains@1: SpaceDomainPolicy.SpaceDomainRule.SpaceDomainSelector.ExactDomains | AllDomains@2: SpaceDomainPolicy.SpaceDomainRule.SpaceDomainSelector.AllDomains }
    law spaces_max_256_values (Value): The list of spaces holds no more than
        256 values.
    law spaces_sorted_unique (Value): The list of spaces is in ascending order
        and holds no value twice.
}
"####,
        holds: &[
            "AuthzSpaceValues",
            "AuthzAllSpaces",
            "SpaceDomainPolicy.SpaceDomainRule.SpaceDomainSelector.ExactDomains",
            "SpaceDomainPolicy.SpaceDomainRule.SpaceDomainSelector.AllDomains",
        ],
    },
    Type {
        name: "SpaceDomainPolicy.SpaceDomainRule.SpaceDomainSelector.AllDomains",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SpaceDomainPolicy.SpaceDomainRule.SpaceDomainSelector.AllDomains {
    // Every domain but these.
    excluding@1: []string
    law max_256_values (Value)
    law sorted_unique (Value): excluding is in ascending order and holds no
        value twice.
}
"####,
        holds: &[],
    },
    Type {
        name: "SpaceDomainPolicy.SpaceDomainRule.SpaceDomainSelector.ExactDomains",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SpaceDomainPolicy.SpaceDomainRule.SpaceDomainSelector.ExactDomains {
    domains@1: []string
    law not_empty (Value)
    law max_256_values (Value)
    law sorted_unique (Value): domains is in ascending order and holds no
        value twice.
}
"####,
        holds: &[],
    },
    Type {
        name: "SpaceDomainPolicyWrapper",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SpaceDomainPolicyWrapper {
    metadata@1: WriteMetadata
    value@2: SpaceDomainPolicy
}
"####,
        holds: &["WriteMetadata", "SpaceDomainPolicy"],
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
        name: "StreamBlock.WriteEvent.Mutation",
        entity: None,
        linked: false,
        split: false,
        text: r####"type StreamBlock.WriteEvent.Mutation {
    header@1: StreamBlock.WriteEvent.Mutation.MutationHeader
    // Native entity encoding, absent on delete. See StoredMutationBody.
    body@2: StreamBlock.WriteEvent.Mutation.MutationBody
    law payload_of_a_change (Value)
}
"####,
        holds: &[
            "StreamBlock.WriteEvent.Mutation.MutationHeader",
            "StreamBlock.WriteEvent.Mutation.MutationBody",
        ],
    },
    Type {
        name: "StreamBlock.WriteEvent.Mutation.MutationBody",
        entity: None,
        linked: false,
        split: false,
        text: r####"type StreamBlock.WriteEvent.Mutation.MutationBody {
    payload@1: ?bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "StreamBlock.WriteEvent.Mutation.MutationHeader",
        entity: None,
        linked: false,
        split: false,
        text: r####"type StreamBlock.WriteEvent.Mutation.MutationHeader {
    // Global entity tag.
    entity_type@1: u32
    kind@2: StreamBlock.WriteEvent.Mutation.MutationHeader.MutationKind
    entity_id@3: u64
    // Create and Clone start at 1. Update and Delete add 1.
    version@4: u32
    source_id@5: u64
    law fields_of_a_kind (Value)
}
"####,
        holds: &["StreamBlock.WriteEvent.Mutation.MutationHeader.MutationKind"],
    },
    Type {
        name: "StreamBlock.WriteEvent.Mutation.MutationHeader.MutationKind",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum StreamBlock.WriteEvent.Mutation.MutationHeader.MutationKind { Create=1, Update=2, Delete=3, Clone=4 }
"####,
        holds: &[],
    },
    Type {
        name: "StreamHead",
        entity: None,
        linked: false,
        split: false,
        text: r####"// An absent stream keeps its previous head. H denotes
// SHA-256 over concatenated inputs. Encode records in canonical tag order.
// M = H(H(mutation header), accepted body commitment)
// E = H(H(event header), M..., H(signature bytes or empty))
// hash = H(previous hash, stream tag, block_seq, time, E...)
// Hash the stream tag as big-endian u32 (core 3, reported 4) and epoch,
// block sequence and time as big-endian 64-bit integers.
type StreamHead {
    // Advances once per event in this stream.
    write_seq@1: u64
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
        name: "SymmetricWrap",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The recipient and key purpose determine the symmetric wrapping key.
type SymmetricWrap {
    nonce@1: bytes
    ciphertext@2: bytes
}
"####,
        holds: &[],
    },
    Type {
        name: "SystemConfig",
        entity: Some(14),
        linked: true,
        split: true,
        text: r####"type SystemConfig {
    id@1: u8
    settings@2: SystemConfig.ClusterSettings
    network_ula_prefix@3: [6]u8
    // Selected at genesis for every space and the system scope.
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
    law primary_credentials (Global): SystemConfig may pin only administrator-
        managed system secrets. A primary must be able to open them without a
        release through a custodian.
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
    repo@1: SystemConfig.ClusterSettings.RepoSettings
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
}
"####,
        holds: &[
            "SystemConfig.ClusterSettings.RepoSettings",
            "HostStore",
            "S3Target",
            "SystemConfig.ClusterSettings.AuthSettings",
            "SystemConfig.ClusterSettings.ArchiveOff",
            "SystemConfig.ClusterSettings.ArchiveOn",
            "SystemConfig.ClusterSettings.ManagedHost",
            "SystemConfig.ClusterSettings.SelfHosted",
            "RetentionPolicy",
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
    // on: a user signs in with a passkey alone, and an invite or a
    // recovery sets one
    require_passkey@1: BoolSetting
}
"####,
        holds: &["BoolSetting"],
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
        name: "SystemConfig.ClusterSettings.RepoSettings",
        entity: None,
        linked: false,
        split: false,
        text: r####"type SystemConfig.ClusterSettings.RepoSettings {
    github_token@1: ?SecretRef
}
"####,
        holds: &["SecretRef"],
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
    // The names by which clients reach the cluster: the
    // names of the certificate of LocalCa and of Acme, and
    // the origins of passkeys.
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
// A rejected user releases its name and email. No user is deleted.
// See docs/engineering/auth.md.
// A passkey of the user is a UserKey record. This record holds the
// WebAuthn user handle, which every passkey of the user is registered under.
type User {
    id@1: u64
    name@2: ?string  [redacted partition]
    web_authn_id@3: bytes  [redacted partition]
    email@4: ?string  [redacted partition]
    password_hash@5: ?string  [redacted partition]
    status@6: User.UserStatus
    // the invite the user followed
    invite@7: ?u64
    law unapproved_followed_an_invite (Value)
    law not_unapproved_again (Instance)
    law fixed_after_creation (Instance)
    law rejected_from_unapproved (Instance)
    law rejected_is_final (Instance)
    law never_deleted (Instance)
    law user_name (Entity)
    law user_email (Entity)
    law rename (Access): Only the user (themselves and not their agent)
        renames a User, and not while the user is Rejected. Every other change
        of a User is made by the UserApproval operation or an account
        operation, which state their own access.
    law view (Access): A User views itself. Viewing another User requires
        user.view. Viewing another User that is not Active requires a cluster
        admin as well.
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
// - For signed links link_key is empty. The administrator pre-signs a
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
    revoked_at@6: ?i64
    grants@7: []oneof { AuthzRules@1: AuthzRules | AuthzTemplateGrant@2: AuthzGrant.AuthzTemplateGrant }
    // Legacy bearer. An empty value disables bearer redemption. Signed
    // redemption proves possession of the corresponding UserInviteKey.
    link_key@8: string  [redacted partition]
    law uses_within_limit (Value)
    law uses_only_grow (Instance)
    law revoked_once (Instance)
    law never_deleted (Instance)
    law fixed_after_creation (Instance)
    law permissions (Access): Only a cluster admin views, creates or revokes a
        UserInvite.
}
"####,
        holds: &["AuthzRules", "AuthzGrant.AuthzTemplateGrant"],
    },
    Type {
        name: "UserInviteKey",
        entity: Some(47),
        linked: true,
        split: false,
        text: r####"// One copy of a UserInvite link. The issuer signs the create with
// ID zero at copy time. Registration assigns the ID independently of
// redemption. Both operations require a live issuer and an open parent.
type UserInviteKey {
    id@1: u64
    invite_id@2: u64
    issuer_signing_key_id@3: u64
    public_key@4: [32]u8
    law issuer (Access): Only a live cluster administrator's own
        UserSigningKey can sign this create. Each use must recheck that
        authority and the parent policy.
    law unique_copy (Global): The public key must be unique across
        UserInviteKey, UserRecoveryKey and NodeInviteKey records, including
        spent and expired copies.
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
// VerifiedWrites endorses the initial set by root or admission signature.
// On upgrade the accepted prefix supplies the live permanent keys.
// Registering a further key requires a fresh proof by a live key of this user.
// A WebAuthnKey is a passkey of the user and also signs the user in.
// Under TrustedPrimary the primary creates and revokes a key on the word of
// a session, an invite or a recovery.
type UserKey {
    id@1: u64
    user_id@2: u64
    material@3: oneof { WebAuthnKey@1: UserKey.WebAuthnKey | ExternalSigningKey@2: UserKey.ExternalSigningKey }
    revoked_at@4: ?i64
    // A name the account page shows. No one types it.
    label@5: string
    law binding (Instance)
    law revoke_once (Instance)
    law permanent (Instance)
    law credential_id (Entity)
}
"####,
        holds: &["UserKey.WebAuthnKey", "UserKey.ExternalSigningKey"],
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
        name: "UserLink",
        entity: None,
        linked: false,
        split: false,
        text: r####"type UserLink {
    token@1: string
}
"####,
        holds: &[],
    },
    Type {
        name: "UserRecovery",
        entity: Some(28),
        linked: true,
        split: true,
        text: r####"// A link the user it names follows once to set new credentials. The write is
// authored by the recovery: it drops every credential and session the user
// held and makes the user RecoveringLocked until a cluster admin approves.
// The grants stay on the user throughout.
// See docs/engineering/auth.md.
//
// - A recovery is created by a cluster admin, as an ordinary write.
// - For signed links link_key is empty. The administrator pre-signs a
// UserRecoveryKey create for each copy. Registration records the create
// without consuming a use. The private seed stays in the URL fragment.
type UserRecovery {
    id@1: u64
    user_id@2: u64
    expires_at@3: i64
    revoked_at@4: ?i64
    // one use
    redeemed_at@5: ?i64
    // Legacy bearer. An empty value disables bearer redemption. Signed
    // redemption proves possession of the corresponding UserRecoveryKey.
    link_key@6: string  [redacted partition]
    law revoked_once (Instance)
    law redeemed_once (Instance)
    law never_deleted (Instance)
    law fixed_after_creation (Instance)
    law permissions (Access): Only a cluster admin views, creates or revokes a
        UserRecovery.
}
"####,
        holds: &[],
    },
    Type {
        name: "UserRecoveryKey",
        entity: Some(48),
        linked: true,
        split: false,
        text: r####"// One copy of a UserRecovery link. The issuer signs the create with
// ID zero at copy time. Registration assigns the ID independently of
// redemption. Both operations require a live issuer and an open parent.
type UserRecoveryKey {
    id@1: u64
    recovery_id@2: u64
    issuer_signing_key_id@3: u64
    public_key@4: [32]u8
    target_user_id@5: u64
    law issuer (Access): Only a live cluster administrator's own
        UserSigningKey can sign this create. Each use must recheck that
        authority and the parent policy.
    law unique_copy (Global): The public key must be unique across
        UserInviteKey, UserRecoveryKey and NodeInviteKey records, including
        spent and expired copies.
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
    expires_at@4: i64
    revoked_at@5: ?i64
    requesting_address@6: string  [redacted partition]
    user_agent@7: string  [redacted partition]
    token_hash@8: ?bytes  [redacted partition]
    // The passkey of the sign-in. A password sign-in names none.
    user_key_id@9: ?u64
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
// the create. A session ID is an association, independent of read access.
// Revoking the parent invalidates every child immediately.
type UserSigningKey {
    id@1: u64
    user_id@2: u64
    user_key_id@3: u64
    session_id@4: u64
    public_key@5: [32]u8
    expires_at@6: i64
    revoked_at@7: ?i64
    law binding (Instance)
    law revoke_once (Instance)
    law permanent (Instance)
}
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
// and sends nothing outside it. No viewer takes a keyslot, a root key,
// a custody record or a chunk record.
// - The part holds the view state of a list and not the list. Where a tree
// holds more of a list than its view state, a descriptor states how many
// elements the list holds.
// - Viewer leaves omit secret contents, user credentials and token hashes.
// An authorized viewer receives the link key with each invite or recovery.
// Asset views omit storage keys, archive settings and upload session bindings.
// - The block metadata includes the stream seals. The paths have no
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
    // Only viewers with cluster.view receive these flags.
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
    // Derived from the accepted ControlRecord for visible nodes.
    leader@3: bool
    standby@4: bool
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
    // the master key is loaded
    unlocked@1: bool
    // a root key that is not revoked exists
    root_key_configured@2: bool
    // no user authored the root key that is not revoked
    root_key_rotation_due@3: bool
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
        name: "WrapKey",
        entity: None,
        linked: false,
        split: false,
        text: r####"// The root's encryption scheme is independent of the custody suite.
// HPKE with X25519 is the classical candidate for custodial recovery.
// ML-KEM-768 is the proposed post-quantum option. The complete encryption
// profiles and key derivations still require cryptographic review.
type WrapKey {
    scheme@1: WrapKey.RecoveryScheme
    public_key@2: bytes
}
"####,
        holds: &["WrapKey.RecoveryScheme"],
    },
    Type {
        name: "WrapKey.RecoveryScheme",
        entity: None,
        linked: false,
        split: false,
        text: r####"enum WrapKey.RecoveryScheme { MlKem768=1, HpkeX25519=2 }
"####,
        holds: &[],
    },
    Type {
        name: "WriteMetadata",
        entity: None,
        linked: false,
        split: false,
        text: r####"// State trees retain acceptance and authorship. Proofs stay in the log.
type WriteMetadata {
    // Block position, stream position and leader acceptance time.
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
versions are outside deployment history. Within a block, list configurations
then statuses, newest write first in each stream. Break status ties by
instance ID then newest version. Include final instances. The node observation
time does not order writes.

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
        name: "PasswordLogin",
        number: 8,
        text: r####"PasswordLogin: operation 8, 65544 in a frame

Authenticate this connection after session creation commits. Refuse while
another operation that binds a session is pending.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: PasswordCredentials  Processing
    Processing  primary  Authenticated@2: SignedIn       end
    Processing  primary  Refused@3: Failure              end

With the Python module
    reply = c.call("PasswordLogin", {"username": "", "password": ""})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["PasswordCredentials", "SignedIn", "Failure"],
    },
    Operation {
        name: "RevokeSession",
        number: 9,
        text: r####"RevokeSession: operation 9, 65545 in a frame

Revoke the named user session and terminate its connections.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: u64      Processing
    Processing  primary  Result@2: Empty     end
    Processing  primary  Refused@3: Failure  end

Rules
    own_session (Access): A user (themselves and not their agent) revokes a
        session of their own that is not yet revoked.

With the Python module
    reply = c.call("RevokeSession", 0)
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Empty", "Failure"],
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
        name: "RenameAccount",
        number: 11,
        text: r####"RenameAccount: operation 11, 65547 in a frame

Set the name of the bound user.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: string     Processing
    Processing  primary  Result@2: BlockFrame  end
    Processing  primary  Refused@3: Failure    end

Rules
    own_account (Access): A user (themselves and not their agent) renames
        their own account.

With the Python module
    reply = c.call("RenameAccount", "")
    # Refused or Failed raises od.Refused.
"####,
        holds: &["BlockFrame", "Failure"],
    },
    Operation {
        name: "ChangePassword",
        number: 12,
        text: r####"ChangePassword: operation 12, 65548 in a frame

Set the password of the bound user.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: PasswordChange  Processing
    Processing  primary  Result@2: Empty            end
    Processing  primary  Refused@3: Failure         end

Rules
    own_account (Access): A user (themselves and not their agent) who is
        Active changes the credentials of their own account.

With the Python module
    reply = c.call("ChangePassword", {"current": None, "next": ""})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["PasswordChange", "Empty", "Failure"],
    },
    Operation {
        name: "PasskeyRegister",
        number: 13,
        text: r####"PasskeyRegister: operation 13, 65549 in a frame

Bind the registration challenge to the signed-in user. Create the UserKey of
the passkey and return the updated account.

Sequence: the state, who sends, the message, the state after
    start          you      Begin@1: Empty                    Starting
    Starting       primary  Challenge@2: RegistrationOptions  AwaitingProof
    Starting       primary  Refused@5: Failure                end
    AwaitingProof  you      Proof@3: PasskeyRegistration      Verifying
    Verifying      primary  Registered@4: AccountView         end
    Verifying      primary  Refused@5: Failure                end

Rules
    own_account (Access): A user (themselves and not their agent) who is
        Active changes the credentials of their own account.

With the Python module
    exchange = c.open("PasskeyRegister", message="Begin")
    message, value = c.next("PasskeyRegister", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
    # c.send("PasskeyRegister", exchange, value, message="Proof") sends Proof.
"####,
        holds: &[
            "Empty",
            "RegistrationOptions",
            "PasskeyRegistration",
            "AccountView",
            "Failure",
        ],
    },
    Operation {
        name: "DeletePasskey",
        number: 14,
        text: r####"DeletePasskey: operation 14, 65550 in a frame

Revoke the UserKey of the WebAuthn credential ID, subject to the active sign-
in policy.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: bytes    Processing
    Processing  primary  Result@2: Empty     end
    Processing  primary  Refused@3: Failure  end

Rules
    own_account (Access): A user (themselves and not their agent) removes a
        passkey of their own account.

With the Python module
    reply = c.call("DeletePasskey", b'')
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Empty", "Failure"],
    },
    Operation {
        name: "RootAdmins",
        number: 15,
        text: r####"RootAdmins: operation 15, 65551 in a frame

List accounts eligible for root recovery.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: RootProof   Processing
    Processing  primary  Result@2: []RootAdmin  end
    Processing  primary  Refused@3: Failure     end

Rules
    root_key (Access): The author is a root key that is not revoked.

With the Python module
    reply = c.call("RootAdmins", {"root_key_id": 0, "proof": b''})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["RootProof", "RootAdmin", "Failure"],
    },
    Operation {
        name: "CreateRootAdmin",
        number: 16,
        text: r####"CreateRootAdmin: operation 16, 65552 in a frame

Create the user and grant and authenticate this connection.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: NewAdmin        Processing
    Processing  primary  Authenticated@2: SignedIn  end
    Processing  primary  Refused@3: Failure         end

Rules
    root_key (Access): The author is a root key that is not revoked.

With the Python module
    reply = c.call("CreateRootAdmin", {"proof": {"root_key_id": 0, "proof": b''}, "name": "", "password": None})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["NewAdmin", "SignedIn", "Failure"],
    },
    Operation {
        name: "RecoverRootAdmin",
        number: 17,
        text: r####"RecoverRootAdmin: operation 17, 65553 in a frame

Replace credentials, invalidate existing sessions and authenticate this
connection.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AdminRecovery   Processing
    Processing  primary  Authenticated@2: SignedIn  end
    Processing  primary  Refused@3: Failure         end

Rules
    root_key (Access): The author is a root key that is not revoked. The user
        to recover is an approved user who is a cluster admin.

With the Python module
    reply = c.call("RecoverRootAdmin", {"proof": {"root_key_id": 0, "proof": b''}, "user_id": 0, "password": None})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AdminRecovery", "SignedIn", "Failure"],
    },
    Operation {
        name: "RotateRootKey",
        number: 18,
        text: r####"RotateRootKey: operation 18, 65554 in a frame

Authenticate the administrator's choice of key and strategy before preparing
recovery. Only Symmetric takes the Slots and Wrapped steps. For Asymmetric the
holders wrap their SMKs to the new public key. The customer checks the
proposed root and each recovery path locally. Confirmation binds the exact
prepared set to the replacement root. Recheck the administrator, previous root
and coverage at commit. Cancellation leaves the active root unchanged but
cannot retract recovery material already delivered.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: RootReplacement  Preparing
    Preparing   primary  Slots@6: RootSlotRequest    Wrapping
    Wrapping    you      Wrapped@7: []SymmetricWrap  Staging
    Staging     primary  Prepared@2: PreparedRoot    Checking
    Staging     primary  Refused@5: Failure          end
    Preparing   primary  Prepared@2: PreparedRoot    Checking
    Preparing   primary  Refused@5: Failure          end
    Checking    you      Confirm@3: RootProof        Committing
    Committing  primary  Result@4: u64               end
    Committing  primary  Refused@5: Failure          end

Rules
    cluster_admin (Access): The author is a cluster admin acting in person. An
        agent session cannot rotate the root key.

With the Python module
    exchange = c.open("RotateRootKey", {
        "kdf_salt": b'',
        "recovery_public_key": {"scheme": "MlKem768", "public_key": b''},
        "smk_recovery": "Symmetric",
    })
    message, value = c.next("RotateRootKey", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
    # c.send("RotateRootKey", exchange, value, message="Confirm") sends Confirm.
    # c.send("RotateRootKey", exchange, value, message="Wrapped") sends Wrapped.
"####,
        holds: &[
            "RootReplacement",
            "PreparedRoot",
            "RootProof",
            "Failure",
            "RootSlotRequest",
            "SymmetricWrap",
        ],
    },
    Operation {
        name: "LinkInfo",
        number: 19,
        text: r####"LinkInfo: operation 19, 65555 in a frame

Return public details of a live invite or recovery link.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: UserLink    Processing
    Processing  primary  Result@2: LinkDetails  end
    Processing  primary  Refused@3: Failure     end

Rules
    link (Access): The author is a user invite that is not revoked, expired or
        used up, or a user recovery that is not revoked, redeemed or expired.

With the Python module
    reply = c.call("LinkInfo", {"token": ""})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["UserLink", "LinkDetails", "Failure"],
    },
    Operation {
        name: "AcceptInvite",
        number: 20,
        text: r####"AcceptInvite: operation 20, 65556 in a frame

Consume one invite use with user creation. If a passkey is requested, require
its proof before acceptance. Return the locked user ID. Approval and sign-in
are separate operations.

Sequence: the state, who sends, the message, the state after
    start        you      Begin@1: InviteAcceptance         Checking
    Checking     primary  Challenge@2: RegistrationOptions  Registering
    Checking     primary  PendingApproval@4: u64            end
    Checking     primary  Refused@5: Failure                end
    Registering  you      Proof@3: PasskeyRegistration      Verifying
    Verifying    primary  PendingApproval@4: u64            end
    Verifying    primary  Refused@5: Failure                end

Rules
    link (Access): The author is a user invite.

With the Python module
    exchange = c.open("AcceptInvite", {
        "link": {"token": ""},
        "name": "",
        "credentials": {"password": None, "register_passkey": False},
    }, message="Begin")
    message, value = c.next("AcceptInvite", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
    # c.send("AcceptInvite", exchange, value, message="Proof") sends Proof.
"####,
        holds: &[
            "InviteAcceptance",
            "RegistrationOptions",
            "PasskeyRegistration",
            "Failure",
        ],
    },
    Operation {
        name: "RedeemRecovery",
        number: 21,
        text: r####"RedeemRecovery: operation 21, 65557 in a frame

Consume the recovery link, replace credentials and revoke existing sessions.
If a passkey is requested, require its proof before acceptance. Return the
locked user ID. Approval and sign-in are separate operations.

Sequence: the state, who sends, the message, the state after
    start        you      Begin@1: RecoveryRedemption       Checking
    Checking     primary  Challenge@2: RegistrationOptions  Registering
    Checking     primary  PendingApproval@4: u64            end
    Checking     primary  Refused@5: Failure                end
    Registering  you      Proof@3: PasskeyRegistration      Verifying
    Verifying    primary  PendingApproval@4: u64            end
    Verifying    primary  Refused@5: Failure                end

Rules
    link (Access): The author is a user recovery that is not revoked, redeemed
        or expired. Its user is an approved user.

With the Python module
    exchange = c.open("RedeemRecovery", {
        "link": {"token": ""},
        "credentials": {"password": None, "register_passkey": False},
    }, message="Begin")
    message, value = c.next("RedeemRecovery", exchange)
    # c.next gives one message of the sequence at a time, as its name and value.
    # c.send("RedeemRecovery", exchange, value, message="Proof") sends Proof.
"####,
        holds: &[
            "RecoveryRedemption",
            "RegistrationOptions",
            "PasskeyRegistration",
            "Failure",
        ],
    },
    Operation {
        name: "CreateInvite",
        number: 22,
        text: r####"CreateInvite: operation 22, 65558 in a frame

The proposed grants take effect only through approval.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Invitation  Processing
    Processing  primary  Result@2: CreatedLink  end
    Processing  primary  Refused@3: Failure     end

Rules
    cluster_admin (Access): The author is a cluster admin.

With the Python module
    reply = c.call("CreateInvite", {"label": None, "max_uses": 0, "expires_in_days": None, "grants": []})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Invitation", "CreatedLink", "Failure"],
    },
    Operation {
        name: "CreateRecovery",
        number: 23,
        text: r####"CreateRecovery: operation 23, 65559 in a frame

Create a recovery link for the requested user ID.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: u64         Processing
    Processing  primary  Result@2: CreatedLink  end
    Processing  primary  Refused@3: Failure     end

Rules
    cluster_admin (Access): The author is a cluster admin.

With the Python module
    reply = c.call("CreateRecovery", 0)
    # Refused or Failed raises od.Refused.
"####,
        holds: &["CreatedLink", "Failure"],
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
    link (Access): The author is an agent session invite. The request is for
        the user of the invite.

With the Python module
    reply = c.call("RequestAgentSession", {"link": "", "signing_key": None})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AgentAccessRequest", "AgentRequest", "Failure"],
    },
    Operation {
        name: "CollectAgentSession",
        number: 25,
        text: r####"CollectAgentSession: operation 25, 65561 in a frame

Present the opaque pickup secret returned by RequestAgentSession. Only the
first successful collection may yield its credential.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AgentCollection  Processing
    Processing  primary  Result@2: AgentPickup       end
    Processing  primary  Refused@3: Failure          end

Rules
    pickup (Access): The author is the requester of the agent session. Reading
        the outcome requires that the token is not yet collected, that a
        pending request has not expired, and that an approval is less than 15
        minutes old. Collecting the token requires, as well, the session to be
        Approved and its user to be Active.

With the Python module
    reply = c.call("CollectAgentSession", {"pickup_secret": b'', "activation": None})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AgentCollection", "AgentPickup", "Failure"],
    },
    Operation {
        name: "CreateAgentSession",
        number: 26,
        text: r####"CreateAgentSession: operation 26, 65562 in a frame

Create an immediately usable delegation for the bound user.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Empty           Processing
    Processing  primary  Result@2: AgentCredential  end
    Processing  primary  Refused@3: Failure         end

Rules
    own_user (Access): A user (themselves and not their agent) creates an
        agent session for themselves alone.

With the Python module
    reply = c.call("CreateAgentSession")
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Empty", "AgentCredential", "Failure"],
    },
    Operation {
        name: "RevokeAgentSession",
        number: 27,
        text: r####"RevokeAgentSession: operation 27, 65563 in a frame

Reject a pending request or revoke an active delegation.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: u64      Processing
    Processing  primary  Result@2: Empty     end
    Processing  primary  Refused@3: Failure  end

Rules
    owner (Access): An agent session is revoked by its user (themselves and
        not their agent), or by the agent session itself.

With the Python module
    reply = c.call("RevokeAgentSession", 0)
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Empty", "Failure"],
    },
    Operation {
        name: "EntityWrites",
        number: 28,
        text: r####"EntityWrites: operation 28, 65564 in a frame

Create, update or delete eligible entities in one write. Reference only
entities live before this write. A pin may use a version updated here. Neither
placeholders nor guessed IDs may refer to a create in this write. On a Node
update, retain reported.key_material if omitted. In VerifiedWrites the
author's permanent UserKey must sign the entire write if it creates a service
account, changes a grant or grant template, or accepts a worker's enrolment
(EnrollmentRequested to MemberActive). An Ingress targets existing
deployments. Its edit writes no deployment version and requires no replacement
instance.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    mutations (Access): Each mutation passes the access laws of its root.

With the Python module
    reply = c.call("EntityWrites", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "BlockFrame", "OperationError"],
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
    view (Access): Reading the versions of a Deployment requires
        deployment.view on it. The deployment is live.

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
    cluster_configure (Access): Resetting the Nix stores requires
        cluster.configure.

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

Check the supplied source and requested selections. A configured repository
token stays on the server.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: SourceCheck    Processing
    Processing  primary  Result@2: SourceFindings  end
    Processing  primary  Refused@3: Failure        end

Rules
    may_deploy (Access): Validating a repository requires deployment.write in
        at least one live space.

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

Recheck the binding and reveal authorization for this exact version.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: ReleaseRequest  Processing
    Processing  primary  Result@2: ReleasedValue    end
    Processing  primary  Refused@3: Failure         end

Rules
    reveal (Access): Revealing a Secret requires secret.reveal on it.
        Revealing a system secret that is not internal requires
        cluster.configure. An internal secret is revealed to no author.

With the Python module
    reply = c.call("RevealSecret", {
        "context": {
            "cluster": bytes(32),
            "requester": "UserSession",
            "requester_id": 0,
            "reference": {"secret_id": 0, "version": 0},
            "content_hash": bytes(32),
            "expires_at": 0,
            "observed_core_head": bytes(32),
            "purpose": "SessionReveal",
            "custodial": False,
            "issued_at": 0,
        },
        "recipient": {"public_key": bytes(32), "request_id": bytes(32)},
        "signature": None,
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
        name: "UnlockSecrets",
        number: 46,
        text: r####"UnlockSecrets: operation 46, 65582 in a frame

A root proof authorizes opening the local machine slots. If the machine key is
lost, the customer must restore the slots offline.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: RootProof     Processing
    Processing  primary  Result@2: SecretsStatus  end
    Processing  primary  Refused@3: Failure       end

Rules
    root_key (Access): The author is a root key that is not revoked.

With the Python module
    reply = c.call("UnlockSecrets", {"root_key_id": 0, "proof": b''})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["RootProof", "SecretsStatus", "Failure"],
    },
    Operation {
        name: "ClusterCaFingerprint",
        number: 47,
        text: r####"ClusterCaFingerprint: operation 47, 65583 in a frame

A caller allowed to create nodes can obtain the SHA-256 digest of the cluster
CA public key encoded as DER SubjectPublicKeyInfo.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Empty    Processing
    Processing  primary  Result@2: [32]u8    end
    Processing  primary  Refused@3: Failure  end

Rules
    may_enrol (Access): Reading the fingerprint of the cluster authority
        requires node.enrol.

With the Python module
    reply = c.call("ClusterCaFingerprint")
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Empty", "Failure"],
    },
    Operation {
        name: "EnrollmentRequest",
        number: 48,
        text: r####"EnrollmentRequest: operation 48, 65584 in a frame

Verify the invite and signed CSR against the proposed node identifier. The
committed receipt contains only the requested node.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: Enrollment      Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    link (Access): The author is a node invite. The identifier of the node is
        that of the key in the certificate request.
    signing_identity (Access): For a signed invitation, verify the
        NodeInviteKey signature over the proposal and a separate proof from
        the proposed signing key. The signed CSR binds Node.signing_public_key
        through its organizational unit. Admission approves that exact key.

With the Python module
    reply = c.call("EnrollmentRequest", {
        "invite": "",
        "write": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "mutations": [],
            "signature": None,
        },
        "certificate_request": b'',
        "cluster_protocol_version": 0,
        "worker_signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["Enrollment", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "EnrollmentStatus",
        number: 49,
        text: r####"EnrollmentStatus: operation 49, 65585 in a frame

Poll with a signed CSR for the same key, including after restart or expiry. A
current secondary member receives a freshly issued certificate.

Sequence: the state, who sends, the message, the state after
    start     you      Request@1: CertificateRequest  Checking
    Checking  primary  Unknown@2: Empty               end
    Checking  primary  Pending@3: Empty               end
    Checking  primary  Rejected@4: Empty              end
    Checking  primary  Accepted@5: NodeCertificate    end
    Checking  primary  Refused@6: Failure             end

Rules
    key (Access): The author is the machine of the node asked about.

With the Python module
    reply = c.call("EnrollmentStatus", {
        "certificate_request": b'',
        "cluster_protocol_version": 0,
        "software_version": "",
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["CertificateRequest", "Empty", "NodeCertificate", "Failure"],
    },
    Operation {
        name: "DeploymentMove",
        number: 50,
        text: r####"DeploymentMove: operation 50, 65586 in a frame

Move a deployment and update its references. Delete or retarget every Ingress
naming the deployment before moving it across spaces. In VerifiedWrites a move
that changes a grant or grant template requires the author's permanent UserKey
to sign the entire write.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    cluster_admin (Access): The author is a cluster admin.

With the Python module
    reply = c.call("DeploymentMove", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "PlainValueMove",
        number: 51,
        text: r####"PlainValueMove: operation 51, 65587 in a frame

Move a plain value and update its references.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    cluster_admin (Access): The author is a cluster admin.

With the Python module
    reply = c.call("PlainValueMove", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "AssetMove",
        number: 52,
        text: r####"AssetMove: operation 52, 65588 in a frame

Move an asset and update its references.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    cluster_admin (Access): The author is a cluster admin.

With the Python module
    reply = c.call("AssetMove", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "SecretValue",
        number: 53,
        text: r####"SecretValue: operation 53, 65589 in a frame

Create one secret or update its value and optionally repin deployments and
ingress certificates. For custody, sign the placement and encrypted parts as
specified by CustodialWriteParts. For primary credentials the leader replaces
value with PrimarySealed.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: SecretWrite     Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    mutations (Access): The secret and each Deployment or Ingress updated with
        it pass the access laws of their roots.

With the Python module
    reply = c.call("SecretValue", {
        "write": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "mutations": [],
            "signature": None,
        },
        "parts": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["SecretWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "SecretPlacement",
        number: 54,
        text: r####"SecretPlacement: operation 54, 65590 in a frame

Sign the new placement with value and sealed absent. Copy the entire seal from
the preceding version, even after key rotation.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    mutations (Access): Each secret passes what the access laws of Secret
        require for updating.

With the Python module
    reply = c.call("SecretPlacement", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "SecretMove",
        number: 55,
        text: r####"SecretMove: operation 55, 65591 in a frame

The authorized client opens the pinned source and supplies fresh encrypted
parts for the destination. Omit value and sealed in the clone. Use the
custodial digest and seal the wrap against the clone's new ID. Include each
referring Ingress with only its certificate pin changed to the clone and
version 1.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: SecretWrite     Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    cluster_admin (Access): The author is a cluster admin. A system secret
        does not move, and no secret becomes one. Each certificate pin update
        also requires ingress management on the target deployment and
        secret.view in the destination space.

With the Python module
    reply = c.call("SecretMove", {
        "write": {
            "author_kind": "User",
            "author": 0,
            "session": None,
            "author_time": 0,
            "mutations": [],
            "signature": None,
        },
        "parts": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["SecretWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "ViewedUpdates",
        number: 56,
        text: r####"ViewedUpdates: operation 56, 65592 in a frame

Sign the visible update. Restore omitted credentials, token hashes and link
keys from the preceding version.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    mutations (Access): Each update passes what the access laws of its root
        require for it: the revocation of a link or of a session, the decision
        on an agent session, or the rename of the author's own user.

With the Python module
    reply = c.call("ViewedUpdates", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "UserApproval",
        number: 57,
        text: r####"UserApproval: operation 57, 65593 in a frame

Approve a user with grants or reject the pending account. The approver signs
the decision and all grant creates together. In VerifiedWrites activation
after invitation or recovery requires the approver's permanent UserKey.
Rejection uses a UserSigningKey. Both bind the pending user's unrevoked
credentials by admission digest. Retain the user's preceding authentication
data and password hash.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

Rules
    cluster_admin (Access): The author is a cluster admin.

With the Python module
    reply = c.call("UserApproval", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "CustodialKey",
        number: 58,
        text: r####"CustodialKey: operation 58, 65594 in a frame

Return the established write key. A pending latest epoch returns Unavailable
until the custodian completes its exchange.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: u64               Processing
    Processing  primary  Result@2: CustodyKeyContext  end
    Processing  primary  Refused@3: Failure           end

Rules
    session (Access): An authenticated session can request a public space
        encryption key. The write checks access.

With the Python module
    reply = c.call("CustodialKey", 0)
    # Refused or Failed raises od.Refused.
"####,
        holds: &["CustodyKeyContext", "Failure"],
    },
    Operation {
        name: "PrepareReveal",
        number: 59,
        text: r####"PrepareReveal: operation 59, 65595 in a frame

Return the release context of a reveal of this version, which the requester
binds its ReleaseRequest to.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: SecretRef      Processing
    Processing  primary  Result@2: ReleaseContext  end
    Processing  primary  Refused@3: Failure        end

Rules
    session (Access): Preparing a release requires the same authority as
        revealing the exact version.

With the Python module
    reply = c.call("PrepareReveal", {"secret_id": 0, "version": 0})
    # Refused or Failed raises od.Refused.
"####,
        holds: &["SecretRef", "ReleaseContext", "Failure"],
    },
    Operation {
        name: "EnableWrites",
        number: 60,
        text: r####"EnableWrites: operation 60, 65596 in a frame

Authorise one temporary public key using an existing permanent credential.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

With the Python module
    reply = c.call("EnableWrites", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "RevokeSigningSession",
        number: 61,
        text: r####"RevokeSigningSession: operation 61, 65597 in a frame

Sign all live key revocations of one session. Also close the reported bearer.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite  Processing
    Processing  primary  Result@2: Empty           end
    Processing  primary  Refused@3: Failure        end

With the Python module
    reply = c.call("RevokeSigningSession", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "Empty", "Failure"],
    },
    Operation {
        name: "RevokeUserKey",
        number: 62,
        text: r####"RevokeUserKey: operation 62, 65598 in a frame

Revoke one permanent key using a live permanent credential of its owner.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

With the Python module
    reply = c.call("RevokeUserKey", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "RegisterUserKey",
        number: 63,
        text: r####"RegisterUserKey: operation 63, 65599 in a frame

Endorse a new permanent key with an existing credential of its owner.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite   Processing
    Processing  primary  Written@2: BlockFrame      end
    Processing  primary  Refused@3: OperationError  end

With the Python module
    reply = c.call("RegisterUserKey", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "BlockFrame", "OperationError"],
    },
    Operation {
        name: "AdmitAdmin",
        number: 64,
        text: r####"AdmitAdmin: operation 64, 65600 in a frame

The founding administrative key signs a new user, its cluster administrator
grant and one permanent ES256 credential. No login.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite  Processing
    Processing  primary  Result@2: Empty           end
    Processing  primary  Refused@3: Failure        end

With the Python module
    reply = c.call("AdmitAdmin", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "Empty", "Failure"],
    },
    Operation {
        name: "CheckSignedLink",
        number: 65,
        text: r####"CheckSignedLink: operation 65, 65601 in a frame

Check the signed key create and return only public inputs for redemption.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite     Processing
    Processing  primary  Result@2: RedemptionContext  end
    Processing  primary  Refused@3: Failure           end

With the Python module
    reply = c.call("CheckSignedLink", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "RedemptionContext", "Failure"],
    },
    Operation {
        name: "CreateSignedLink",
        number: 66,
        text: r####"CreateSignedLink: operation 66, 65602 in a frame

Submit a signed CreateInvite or CreateRecovery and return its allocated parent
ID.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite  Processing
    Processing  primary  Result@2: u64             end
    Processing  primary  Refused@3: Failure        end

With the Python module
    reply = c.call("CreateSignedLink", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "Failure"],
    },
    Operation {
        name: "SubmitSignedLink",
        number: 67,
        text: r####"SubmitSignedLink: operation 67, 65603 in a frame

Submit AcceptInvite or RedeemRecovery signed by the stored copy key. Return
the locked user ID.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite  Processing
    Processing  primary  Result@2: u64             end
    Processing  primary  Refused@3: Failure        end

With the Python module
    reply = c.call("SubmitSignedLink", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "Failure"],
    },
    Operation {
        name: "RegisterLinkKey",
        number: 68,
        text: r####"RegisterLinkKey: operation 68, 65604 in a frame

Submit a UserInviteKey, UserRecoveryKey or NodeInviteKey in the issuer's
signed EntityWrites create with ID zero. Return its committed ID, reusing the
same record for the same copy. This neither consumes a use nor changes
credentials.

Sequence: the state, who sends, the message, the state after
    start       you      Request@1: AuthoredWrite  Processing
    Processing  primary  Result@2: u64             end
    Processing  primary  Refused@3: Failure        end

With the Python module
    reply = c.call("RegisterLinkKey", {
        "author_kind": "User",
        "author": 0,
        "session": None,
        "author_time": 0,
        "mutations": [],
        "signature": None,
    })
    # Refused or Failed raises od.Refused.
"####,
        holds: &["AuthoredWrite", "Failure"],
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
      8  PasswordLogin         Authenticate this connection after session
                               creation commits.
      9  RevokeSession         Revoke the named user session and terminate its
                               connections.
     10  Account               Return the account of the bound user: its name,
                               its sign-in methods, its passkeys and its
                               signing context.
     11  RenameAccount         Set the name of the bound user.
     12  ChangePassword        Set the password of the bound user.
     13  PasskeyRegister       Bind the registration challenge to the signed-
                               in user.
     14  DeletePasskey         Revoke the UserKey of the WebAuthn credential
                               ID, subject to the active sign-in policy.
     15  RootAdmins            List accounts eligible for root recovery.
     16  CreateRootAdmin       Create the user and grant and authenticate this
                               connection.
     17  RecoverRootAdmin      Replace credentials, invalidate existing
                               sessions and authenticate this connection.
     18  RotateRootKey         Authenticate the administrator's choice of key
                               and strategy before preparing recovery.
     19  LinkInfo              Return public details of a live invite or
                               recovery link.
     20  AcceptInvite          Consume one invite use with user creation.
     21  RedeemRecovery        Consume the recovery link, replace credentials
                               and revoke existing sessions.
     22  CreateInvite          The proposed grants take effect only through
                               approval.
     23  CreateRecovery        Create a recovery link for the requested user
                               ID.
     24  RequestAgentSession   Consume an agent invite and start a pending
                               request.
     25  CollectAgentSession   Present the opaque pickup secret returned by
                               RequestAgentSession.
     26  CreateAgentSession    Create an immediately usable delegation for the
                               bound user.
     27  RevokeAgentSession    Reject a pending request or revoke an active
                               delegation.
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
     34  ValidateRepository    Check the supplied source and requested
                               selections.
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
     44  RevealSecret          Recheck the binding and reveal authorization
                               for this exact version.
     45  CheckCertificate      Primary credentials only.
     46  UnlockSecrets         A root proof authorizes opening the local
                               machine slots.
     47  ClusterCaFingerprint  A caller allowed to create nodes can obtain the
                               SHA-256 digest of the cluster CA public key
                               encoded as DER SubjectPublicKeyInfo.
     48  EnrollmentRequest     Verify the invite and signed CSR against the
                               proposed node identifier.
     49  EnrollmentStatus      Poll with a signed CSR for the same key,
                               including after restart or expiry.
     50  DeploymentMove        Move a deployment and update its references.
     51  PlainValueMove        Move a plain value and update its references.
     52  AssetMove             Move an asset and update its references.
     53  SecretValue           Create one secret or update its value and
                               optionally repin deployments and ingress
                               certificates.
     54  SecretPlacement       Sign the new placement with value and sealed
                               absent.
     55  SecretMove            The authorized client opens the pinned source
                               and supplies fresh encrypted parts for the
                               destination.
     56  ViewedUpdates         Sign the visible update.
     57  UserApproval          Approve a user with grants or reject the
                               pending account.
     58  CustodialKey          Return the established write key.
     59  PrepareReveal         Return the release context of a reveal of this
                               version, which the requester binds its
                               ReleaseRequest to.
     60  EnableWrites          Authorise one temporary public key using an
                               existing permanent credential.
     61  RevokeSigningSession  Sign all live key revocations of one session.
     62  RevokeUserKey         Revoke one permanent key using a live permanent
                               credential of its owner.
     63  RegisterUserKey       Endorse a new permanent key with an existing
                               credential of its owner.
     64  AdmitAdmin            The founding administrative key signs a new
                               user, its cluster administrator grant and one
                               permanent ES256 credential.
     65  CheckSignedLink       Check the signed key create and return only
                               public inputs for redemption.
     66  CreateSignedLink      Submit a signed CreateInvite or CreateRecovery
                               and return its allocated parent ID.
     67  SubmitSignedLink      Submit AcceptInvite or RedeemRecovery signed by
                               the stored copy key.
     68  RegisterLinkKey       Submit a UserInviteKey, UserRecoveryKey or
                               NodeInviteKey in the issuer's signed
                               EntityWrites create with ID zero.

Entities, each at /agent/type/<name>.txt or <number>.txt

     1 Deployment              2 Instance                3 Node
     4 Secret                  5 PlainValue              6 Asset
     7 NetworkPolicy           8 Space                   9 User
    10 VaultDirectory         11 AssetDirectory         12 AuthzGrantTemplate
    13 AuthzGrant             14 SystemConfig           15 InstanceStatus
    16 NodeObservedStatus     17 AgentSession           18 UserSession
    19 NixStoreGeneration     20 SecretKeyslot          21 SpaceDomainPolicy
    22 NodeAccessPolicy       23 LogChunk               24 DeploymentMetricsChunk
    25 NodeMetricsChunk       26 AcmeIssuanceAttempt    27 UserInvite
    28 UserRecovery           29 NodeInvite             30 NodeProfile
    31 NodeReportedStatus     32 ServiceAccount         33 InstanceSession
    34 RootKey                35 AgentSessionInvite     36 AssetContent
    37 CustodialKey           38 CustodialKeyRecovery   39 CustodyAssignment
    40 CustodianPair          41 CustodianContribution  42 ControlRecord
    43 Ingress                44 UserKey                45 UserSigningKey
    46 AgentSigningKey        47 UserInviteKey          48 UserRecoveryKey
    49 NodeInviteKey
"####;
