//! Application-side state for the exchanges supported by the in-memory peer.
use crate::access::{Access, Invitation, NewCredentials};
use crate::enrollment::{self, Action as Cluster, Command};
use crate::root::{Action, Call};
use crate::{
    ConnectionId, Credential, Message, Query, Reply, Request, RequestId, git, passkey, registry,
    services::{Task, Waiting},
};
use datamodel::entities::core::{AssetRef, SecretRef};
use engine::{Error, Operation, Result, account::Change};
use std::collections::{BTreeMap, HashMap};

pub use ::protocol::ExchangeId;

/// Decoded openings. Only the application can issue private engine queries.
/// Write carries a trusted, already decoded operation with its own operation ID.
#[derive(Debug)]
pub enum Exchange {
    Observe(crate::Observation),
    ArchiveStatus,
    Node(crate::NodeRequest),
    MemberHello(datamodel::protocols::NodeHello),
    NetworkStatus(datamodel::protocols::NetworkProgress),
    ClusterCaFingerprint,
    EnrollmentRequest(Box<enrollment::Enrollment>),
    EnrollmentStatus(enrollment::CertificateRequest),
    RenewCertificate,
    RootAdmins(Credential),
    CreateRootAdmin {
        proof: Credential,
        name: String,
        password: Option<Credential>,
    },
    RecoverRootAdmin {
        proof: Credential,
        user: u64,
        password: Option<Credential>,
    },
    RotateRootKey,
    UnlockSecrets(Credential),
    CheckSignedLink(datamodel::protocols::AuthoredWrite),
    CreateSignedLink(Operation),
    RegisterLinkKey(datamodel::protocols::AuthoredWrite),
    SubmitSignedLink(datamodel::protocols::AuthoredWrite),
    LinkInfo(Credential),
    CreateInvite(Invitation),
    CreateRecovery(u64),
    AcceptInvite {
        link: Credential,
        name: String,
        credentials: NewCredentials,
    },
    RedeemRecovery {
        link: Credential,
        credentials: NewCredentials,
    },
    RequestAgentSession(Credential, Option<[u8; 32]>),
    CollectAgentSession(Credential, Option<Operation>),
    CreateAgentSession,
    RevokeAgentSession(u64),
    ResumeSession(Credential),
    ValidateRepository(git::Check),
    ValidateImage(registry::Check),
    DeploymentHistory(u64),
    RecentlyDeleted(engine::DeletedFilter),
    ResetNixStore(String),
    DeploymentVersions {
        deployment_id: u64,
        selected_branch: Option<String>,
    },
    Releases(String),
    AuthMethods,
    PasswordLogin {
        username: String,
        password: Credential,
    },
    PasskeyLogin,
    PasskeyRegister,
    Account,
    RevokeSession(u64),
    RenameAccount(String),
    DeletePasskey(Vec<u8>),
    ChangePassword {
        current: Option<Credential>,
        next: Credential,
    },
    UploadAsset(u64),
    DownloadAsset(AssetRef),
    CustodialKey(u64),
    PrepareReveal(SecretRef),
    RevealSecret(Box<datamodel::protocols::ReleaseRequest>),
    Protected(Operation, Box<datamodel::protocols::CustodialWriteParts>),
    CheckCertificate {
        secret: SecretRef,
        hostname: String,
    },

    Logout,
    Head,
    StateSnapshot,
    SubscribeState,
    Subscribe {
        series: Option<u32>,
    },
    Write(Operation),
}

impl Exchange {
    /// Openings that verify a password, a root key or a link.
    pub(super) fn credential_attempt(&self) -> bool {
        matches!(
            self,
            Self::PasswordLogin { .. }
                | Self::ChangePassword { .. }
                | Self::RootAdmins(_)
                | Self::CreateRootAdmin { .. }
                | Self::RecoverRootAdmin { .. }
                | Self::UnlockSecrets(_)
                | Self::AcceptInvite { .. }
                | Self::RedeemRecovery { .. }
                | Self::RequestAgentSession(..)
                | Self::EnrollmentRequest(_)
        )
    }
}

/// A client message on an existing exchange.
#[derive(Debug)]
pub enum Continuation {
    InstallSlot(Box<datamodel::protocols::AuthoredWrite>),
    Acquire(Box<datamodel::protocols::messages::AcquireCustody>),
    Stop,
    Assertion(Box<passkey::PublicKeyCredential>),
    Registration(Box<passkey::RegisterPublicKeyCredential>),
}

#[derive(Debug, PartialEq)]
enum Phase {
    Opening,
    Following,
    Stopping,
}

#[derive(Debug)]
struct Subscription {
    request: RequestId,
    phase: Phase,
}

/// Ordinary requests and subscriptions need only an ID mapping.
/// A service exchange has exactly one outstanding step.
#[derive(Debug)]
pub(super) enum Service {
    Observing,
    Engine(Task),
    Working,
    Transfer([u8; 32]),
    Claim(crate::application::transfer::Approval),
    Transferring {
        _cancel: tokio::sync::oneshot::Sender<()>,
    },
    Waiting(Box<Waiting>),
}

/// Allocated once per application thread. Idle tunnels need no exchange storage.
#[derive(Debug, Default)]
pub(super) struct Exchanges {
    next_request: u64,
    // Ordered by connection so disconnect only visits that connection's work.
    pub active: BTreeMap<(ConnectionId, ExchangeId), RequestId>,
    pub pending: HashMap<RequestId, ExchangeId>,
    pub services: HashMap<RequestId, Service>,
    pub members: HashMap<ConnectionId, u64>,
    pub peers: HashMap<ConnectionId, std::sync::Arc<[u8]>>,
    logins: HashMap<ConnectionId, RequestId>,
    subscriptions: HashMap<ConnectionId, Subscription>,
}

impl Exchanges {
    pub(super) fn contains(&self, connection: ConnectionId, exchange: ExchangeId) -> bool {
        self.active.contains_key(&(connection, exchange))
    }

    pub(super) fn open(
        &mut self,
        connection: ConnectionId,
        exchange: ExchangeId,
        opening: Exchange,
    ) -> Result<(RequestId, Request)> {
        if self.peers.contains_key(&connection) != matches!(opening, Exchange::RenewCertificate)
            || self.members.contains_key(&connection)
                != matches!(
                    opening,
                    Exchange::Node(_) | Exchange::MemberHello(_) | Exchange::NetworkStatus(_)
                )
        {
            return Err(Error::Denied);
        }
        let id = RequestId(self.next_request + 1);
        if matches!(
            &opening,
            Exchange::CreateRootAdmin { .. }
                | Exchange::RecoverRootAdmin { .. }
                | Exchange::ResumeSession(_)
                | Exchange::PasswordLogin { .. }
                | Exchange::PasskeyLogin
        ) {
            if self.logins.contains_key(&connection) {
                return Err(Error::Request("login already in progress"));
            }
            self.logins.insert(connection, id);
        }
        let mut step = |task, request| {
            self.services.insert(id, Service::Engine(task));
            request
        };
        let request = match opening {
            Exchange::Observe(q) => {
                self.services.insert(id, Service::Observing);
                Request::Observe(q)
            }
            Exchange::ArchiveStatus => step(
                Task::Archive(crate::archive::Action::Status),
                Request::ArchiveStatus,
            ),
            Exchange::Node(req) => {
                let (request, task) = crate::node::Call::open(self.members[&connection], req);
                if let Some(task) = task {
                    step(task, request)
                } else {
                    request
                }
            }
            Exchange::ClusterCaFingerprint => step(
                Task::Cluster(Cluster::Fingerprint),
                Command::Fingerprint.request(),
            ),
            Exchange::EnrollmentRequest(data) => {
                let invite = match (
                    data.invite.0.is_empty(),
                    data.write.signature.is_some(),
                    data.worker_signature.is_some(),
                ) {
                    (true, true, true) => enrollment::Invite::Signed(data.write.header.author),
                    (false, false, false) => enrollment::Invite::Bearer(data.invite),
                    _ => return Err(Error::Denied),
                };
                step(
                    Task::Cluster(Cluster::Submit(
                        Box::new(data.write),
                        data.certificate_request,
                        data.worker_signature,
                    )),
                    Command::Prepare {
                        version: data.cluster_protocol_version,
                        invite: Some(invite),
                    }
                    .request(),
                )
            }
            Exchange::EnrollmentStatus(data) => step(
                Task::Cluster(Cluster::Status(data.certificate_request)),
                Command::Prepare {
                    version: data.cluster_protocol_version,
                    invite: None,
                }
                .request(),
            ),
            Exchange::RenewCertificate => step(
                Task::Cluster(Cluster::Peer(self.peers[&connection].clone())),
                Command::PeerCa.request(),
            ),
            Exchange::RootAdmins(code) => {
                step(Task::Root(Action::List(code)), Request::Root(Call::Records))
            }
            Exchange::CreateRootAdmin {
                proof,
                name,
                password,
            } => step(
                Task::Root(Action::Create {
                    proof,
                    name,
                    password,
                }),
                Request::Root(Call::Records),
            ),
            Exchange::RecoverRootAdmin {
                proof,
                user,
                password,
            } => step(
                Task::Root(Action::Recover {
                    proof,
                    user,
                    password,
                }),
                Request::Root(Call::Records),
            ),
            Exchange::UnlockSecrets(code) => step(
                Task::Root(Action::Unlock(code)),
                Request::Root(Call::Records),
            ),
            Exchange::RotateRootKey => step(
                Task::Root(Action::Rotate),
                Request::Root(Call::PrepareRotation),
            ),
            Exchange::CheckSignedLink(v) => Request::Access(Access::CheckSignedLink(v)),
            Exchange::CreateSignedLink(v) => Request::Access(Access::CreateSignedLink(v)),
            Exchange::RegisterLinkKey(v) => Request::Access(Access::RegisterLinkKey(v)),
            Exchange::SubmitSignedLink(v) => Request::Access(Access::SubmitSignedLink(v)),
            Exchange::LinkInfo(link) => Request::Access(Access::Info(link)),
            Exchange::CreateInvite(i) => Request::Access(Access::CreateInvite(i)),
            Exchange::CreateRecovery(id) => Request::Access(Access::CreateRecovery(id)),
            Exchange::AcceptInvite {
                link,
                name,
                credentials,
            } => step(
                Task::Enroll(Some(name), credentials),
                Request::Access(Access::Prepare {
                    link,
                    recovery: false,
                }),
            ),
            Exchange::RedeemRecovery { link, credentials } => step(
                Task::Enroll(None, credentials),
                Request::Access(Access::Prepare {
                    link,
                    recovery: true,
                }),
            ),
            Exchange::RequestAgentSession(link, key) => {
                Request::Access(Access::RequestAgent(link, key))
            }
            Exchange::CollectAgentSession(secret, proof) => {
                Request::Access(Access::CollectAgent(secret, proof))
            }
            Exchange::CreateAgentSession => Request::Access(Access::CreateAgent),
            Exchange::RevokeAgentSession(id) => Request::Access(Access::RevokeAgent(id)),
            Exchange::ResumeSession(credential) => Request::ResumeSession(credential),
            Exchange::ValidateRepository(check) => step(
                Task::Git(check),
                Request::Query(Query::GithubCheckTokenUsage),
            ),
            Exchange::ValidateImage(check) => step(Task::Image(check), Request::AuthorizeImage),
            Exchange::DeploymentHistory(id) => Request::DeploymentHistory(id),
            Exchange::RecentlyDeleted(filter) => Request::RecentlyDeleted(filter),
            Exchange::ResetNixStore(repo) => Request::ResetNixStore(repo),
            Exchange::DeploymentVersions {
                deployment_id,
                selected_branch,
            } => step(
                Task::Versions(selected_branch),
                Request::DeploymentSource(deployment_id),
            ),
            Exchange::Releases(tag) => step(Task::Releases(tag), Request::AuthorizeReleases),
            Exchange::AuthMethods => step(Task::Methods, Request::AuthMethods),
            Exchange::PasswordLogin { username, password } => {
                step(Task::Password(password), Request::PasswordRecord(username))
            }
            Exchange::PasskeyLogin => step(Task::Login, Request::StartPasskeyLogin),
            Exchange::PasskeyRegister => step(Task::Register, Request::OwnRecord),
            Exchange::Account => Request::Account,
            Exchange::RevokeSession(session) => Request::Change(Change::Revoke(session)),
            Exchange::RenameAccount(name) => Request::Change(Change::Rename(name)),
            Exchange::DeletePasskey(key) => Request::Change(Change::DeleteKey(key)),
            Exchange::ChangePassword { current, next } => {
                step(Task::ChangePassword(current, next), Request::OwnRecord)
            }
            Exchange::UploadAsset(size) => step(Task::Upload(size), Request::AuthorizeUpload),
            Exchange::DownloadAsset(r) => {
                step(Task::Download(r.clone(), None), Request::Download(r))
            }
            Exchange::RevealSecret(r) => Request::Reveal(r, None),
            Exchange::CheckCertificate { secret, hostname } => step(
                Task::Certificate(hostname),
                Request::CertificateData(secret),
            ),
            Exchange::CustodialKey(space) => Request::CustodialKey(space),
            Exchange::PrepareReveal(reference) => Request::PrepareReveal(reference),
            Exchange::Protected(op, parts) => Request::Protected(op, parts),
            Exchange::Logout => Request::Logout,
            Exchange::Head => Request::Query(Query::Head),
            Exchange::Write(op) => Request::Write(op),
            Exchange::StateSnapshot => Request::StateSnapshot,
            Exchange::MemberHello(hello) => Request::MemberHello(hello),
            Exchange::NetworkStatus(progress) => Request::NetworkStatus(progress),
            Exchange::Subscribe { .. } | Exchange::SubscribeState => {
                if self.subscriptions.contains_key(&connection) {
                    return Err(Error::Request("subscription already open"));
                }
                self.subscriptions.insert(
                    connection,
                    Subscription {
                        request: id,
                        phase: Phase::Opening,
                    },
                );
                match opening {
                    Exchange::Subscribe { series } => Request::Subscribe { series },
                    _ => Request::SubscribeState,
                }
            }
        };
        self.next_request = id.0;
        self.pending.insert(id, exchange);
        self.active.insert((connection, exchange), id);
        Ok((id, request))
    }

    pub(super) fn advance(
        &mut self,
        connection: ConnectionId,
        exchange: ExchangeId,
        message: Continuation,
    ) -> Option<(RequestId, Request)> {
        match message {
            Continuation::InstallSlot(w) => {
                let id = *self.active.get(&(connection, exchange))?;
                let node = *self.members.get(&connection)?;
                Some((
                    id,
                    crate::node::Call::run(node, crate::NodeRequest::InstallSlot(w)),
                ))
            }
            Continuation::Acquire(proof) => {
                let id = *self.active.get(&(connection, exchange))?;
                let node = *self.members.get(&connection)?;
                Some((
                    id,
                    crate::node::Call::run(node, crate::NodeRequest::Confirm(proof)),
                ))
            }
            Continuation::Stop => {
                // A stop may cross the server's terminal message.
                let stream = self.subscriptions.get_mut(&connection)?;
                if stream.phase != Phase::Following
                    || self.active.get(&(connection, exchange)) != Some(&stream.request)
                {
                    return None;
                }
                stream.phase = Phase::Stopping;
                self.next_request += 1;
                Some((
                    RequestId(self.next_request),
                    Request::Unsubscribe {
                        subscription: stream.request,
                    },
                ))
            }
            _ => None,
        }
    }

    pub(super) fn renew(&mut self, connection: ConnectionId, id: RequestId) -> RequestId {
        self.next_request += 1;
        let next = RequestId(self.next_request);
        let exchange = self.pending.remove(&id).unwrap();
        self.pending.insert(next, exchange);
        self.active.insert((connection, exchange), next);
        if self.logins.get(&connection) == Some(&id) {
            self.logins.insert(connection, next);
        }
        next
    }

    pub(super) fn receive(
        &mut self,
        connection: ConnectionId,
        message: Message,
    ) -> Message<ExchangeId> {
        match message {
            Message::Reply { id, result } => {
                let exchange = if matches!(
                    &result,
                    Ok(Reply::Welcome(_)
                        | Reply::Resets(_)
                        | Reply::NodeData(_)
                        | Reply::MintOffer(_)
                        | Reply::JoinOffer(_))
                ) || matches!(&result,Ok(Reply::PrimaryMaterial(v)) if matches!(**v,datamodel::protocols::messages::AcquirePrimaryMaterial::MasterKey(_)))
                {
                    self.pending[&id]
                } else if matches!(result, Ok(Reply::Subscribed(_) | Reply::Following(_))) {
                    self.subscriptions.get_mut(&connection).unwrap().phase = Phase::Following;
                    self.pending[&id]
                } else {
                    self.finish(connection, id)
                };
                Message::Reply {
                    id: exchange,
                    result,
                }
            }
            Message::Sidecars { id, state } => Message::Sidecars {
                id: self.pending[&id],
                state,
            },
            Message::Update { id, state } => Message::Update {
                id: self.pending[&id],
                state,
            },
            Message::Committed { id, seq } => Message::Committed {
                id: self.pending[&id],
                seq,
            },
            Message::End { id } => Message::End {
                id: self.finish(connection, id),
            },
        }
    }

    fn finish(&mut self, connection: ConnectionId, id: RequestId) -> ExchangeId {
        self.services.remove(&id);
        let exchange = self.pending.remove(&id).unwrap();
        self.active.remove(&(connection, exchange));
        if self.logins.get(&connection) == Some(&id) {
            self.logins.remove(&connection);
        }
        if self
            .subscriptions
            .get(&connection)
            .is_some_and(|s| s.request == id)
        {
            self.subscriptions.remove(&connection);
        }
        exchange
    }

    pub(super) fn disconnect(&mut self, connection: ConnectionId) {
        self.peers.remove(&connection);
        self.members.remove(&connection);
        self.logins.remove(&connection);
        self.subscriptions.remove(&connection);
        let range = (connection, ExchangeId(0))..=(connection, ExchangeId(u64::MAX));
        for (_, id) in self.active.extract_if(range, |_, _| true) {
            self.pending.remove(&id);
            self.services.remove(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: ConnectionId = ConnectionId {
        application: 0,
        id: 1,
    };
    const B: ConnectionId = ConnectionId {
        application: 0,
        id: 2,
    };

    #[test]
    fn authentication_reservation_lasts_until_reply_and_is_local_to_the_tunnel() {
        let mut calls = Exchanges::default();
        let resume = || Exchange::ResumeSession(Credential(vec![]));
        let (a, _) = calls.open(A, ExchangeId(41), resume()).unwrap();
        assert!(matches!(
            calls.open(A, ExchangeId(43), resume()),
            Err(Error::Request(_))
        ));
        let (b, _) = calls.open(B, ExchangeId(41), resume()).unwrap();
        let (head, _) = calls.open(A, ExchangeId(45), Exchange::Head).unwrap();
        assert_ne!(a, b);

        // A different call finishing first must not release the login slot.
        assert!(matches!(
            calls.receive(
                A,
                Message::Reply {
                    id: head,
                    result: Ok(Reply::Head(None))
                }
            ),
            Message::Reply {
                id: ExchangeId(45),
                ..
            }
        ));
        assert!(calls.open(A, ExchangeId(43), resume()).is_err());
        assert!(matches!(
            calls.receive(
                A,
                Message::Reply {
                    id: a,
                    result: Err(Error::Denied)
                }
            ),
            Message::Reply {
                id: ExchangeId(41),
                result: Err(Error::Denied)
            }
        ));
        calls.open(A, ExchangeId(43), resume()).unwrap();
        calls.disconnect(A);
        assert!(!calls.contains(A, ExchangeId(43)));
        assert_eq!(calls.pending.len(), 1);
        assert!(calls.contains(B, ExchangeId(41)));
        calls.disconnect(B);
        assert!(calls.pending.is_empty());
        assert!(calls.logins.is_empty());
    }

    #[test]
    fn repository_exchange_consumes_private_replies_and_cleans_up_on_disconnect() {
        let mut calls = Exchanges::default();

        let validate = || {
            Exchange::ValidateRepository(git::Check {
                url: "https://github.com/team/project".into(),
                ..Default::default()
            })
        };
        let (id, request) = calls.open(A, ExchangeId(11), validate()).unwrap();
        assert!(matches!(
            request,
            Request::Query(Query::GithubCheckTokenUsage)
        ));
        calls.open(B, ExchangeId(11), validate()).unwrap();
        calls.disconnect(B);
        assert_eq!(calls.services.len(), 1);
        let next = calls.renew(A, id);
        calls.services.remove(&id);
        calls.services.insert(next, Service::Working);
        calls.disconnect(A);
        assert!(calls.services.is_empty());
        assert!(!calls.contains(A, ExchangeId(11)));
    }

    #[test]
    fn opening_a_subscription_reserves_the_slot_until_refusal_or_end() {
        let mut calls = Exchanges::default();
        let open = || Exchange::Subscribe { series: None };
        let (first, _) = calls.open(A, ExchangeId(41), open()).unwrap();
        assert!(calls.open(A, ExchangeId(43), open()).is_err());
        assert!(
            calls
                .advance(A, ExchangeId(41), Continuation::Stop)
                .is_none()
        );
        calls.receive(
            A,
            Message::Reply {
                id: first,
                result: Err(Error::Denied),
            },
        );
        let (stream, _) = calls.open(A, ExchangeId(43), open()).unwrap();
        calls.receive(
            A,
            Message::Reply {
                id: stream,
                result: Ok(Reply::Subscribed(None)),
            },
        );
        assert!(
            calls
                .advance(A, ExchangeId(41), Continuation::Stop)
                .is_none()
        );
        assert!(
            calls
                .advance(B, ExchangeId(43), Continuation::Stop)
                .is_none()
        );
        let (id, stop) = calls
            .advance(A, ExchangeId(43), Continuation::Stop)
            .unwrap();
        assert_ne!(id, stream);
        assert_eq!(stop.operation_id(), 0x0004_0002);
        assert!(matches!(stop, Request::Unsubscribe { subscription } if subscription == stream));
        assert!(
            calls
                .advance(A, ExchangeId(43), Continuation::Stop)
                .is_none()
        );
        assert!(calls.open(A, ExchangeId(47), open()).is_err());
        assert!(matches!(
            calls.receive(A, Message::Committed { id: stream, seq: 9 }),
            Message::Committed {
                id: ExchangeId(43),
                seq: 9
            }
        ));
        assert!(matches!(
            calls.receive(A, Message::End { id: stream }),
            Message::End { id: ExchangeId(43) }
        ));
        assert!(
            calls
                .advance(A, ExchangeId(43), Continuation::Stop)
                .is_none()
        );
        // A completed exchange ID can be reused even with the stop reply pending.
        let (next, _) = calls.open(A, ExchangeId(43), open()).unwrap();
        assert_ne!(next, stream);
        calls.disconnect(A);
        assert!(calls.subscriptions.is_empty());
        assert!(calls.pending.is_empty());
    }
}
