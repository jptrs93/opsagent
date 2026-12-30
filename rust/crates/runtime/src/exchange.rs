//! Application-side state for the exchanges supported by the in-memory peer.
use crate::access::Access;
use crate::enrollment::{self, Action as Cluster, Command};
use crate::root::Call;
use crate::{
    ConnectionId, Credential, Message, Query, Reply, Request, RequestId, git, passkey, registry,
    services::{Task, Waiting},
};
use datamodel::entities::core::{AssetRef, SecretRef};
use engine::{Error, Operation, Result};
use std::collections::{BTreeMap, HashMap};

pub use ::protocol::ExchangeId;

/// Decoded openings. Only the application can issue private engine queries.
/// Write carries a trusted, already decoded operation with its own operation ID.
#[derive(Debug)]
pub enum Exchange {
    Observe(crate::Observation),
    ArchiveStatus,
    Node(crate::NodeRequest),
    MemberSubscribe(datamodel::protocols::SubscriptionRequest),
    NetworkStatus(datamodel::protocols::NetworkProgress),
    EnrollmentRequest(Box<enrollment::Enrollment>),
    EnrollmentStatus(enrollment::CertificateRequest),
    RootAdmins,
    RootRecovery,
    RestoreCustody(datamodel::protocols::CustodyRestoreRequest),
    SubmitControl(Box<datamodel::protocols::ControlSubmission>),
    Connect(datamodel::protocols::MemberHello),
    ReadControl(datamodel::protocols::ControlQuery),
    ControlStatus,
    RecoveryCopies,
    RewrapRecovery(datamodel::protocols::ProposedWrite),
    RetireRecoveryCopies(datamodel::protocols::ProposedWrite),
    CheckSignedLink(datamodel::protocols::SignedLinkCheck),
    CreateSignedLink(Operation),
    RegisterLinkKey(engine::Operation),
    SubmitSignedLink(engine::Operation),
    RequestAgentSession(datamodel::protocols::AgentAccessRequest),
    CollectAgentSession(Credential, Option<Operation>),
    ResumeSession(Credential),
    ValidateRepository(datamodel::protocols::SourceCheck),
    DeploymentHistory(u64),
    RecentlyDeleted(engine::DeletedFilter),
    ResetNixStore(String),
    DeploymentVersions {
        deployment_id: u64,
        selected_branch: Option<String>,
    },
    Releases(String),
    AuthMethods,
    KeyLogin,
    PasskeyLogin,
    Account,
    UploadAsset(u64),
    DownloadAsset(AssetRef),
    CustodialKey(datamodel::custody::Scope),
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
    /// Openings that attempt to authenticate or prove possession of a link.
    pub(super) fn credential_attempt(&self) -> bool {
        use datamodel::operation_id::client::{ADMIT_ADMIN, RECOVER_ROOT_ADMIN};
        if let Self::Write(op) = self {
            return matches!(op.header.operation_id, ADMIT_ADMIN | RECOVER_ROOT_ADMIN);
        }
        matches!(
            self,
            Self::KeyLogin
                | Self::PasskeyLogin
                | Self::RootAdmins
                | Self::RootRecovery
                | Self::SubmitControl(_)
                | Self::RecoveryCopies
                | Self::RewrapRecovery(_)
                | Self::RetireRecoveryCopies(_)
                | Self::RestoreCustody(_)
                | Self::CheckSignedLink(_)
                | Self::SubmitSignedLink(_)
                | Self::RequestAgentSession(..)
                | Self::EnrollmentRequest(_)
        )
    }
}

/// A client message on an existing exchange.
#[derive(Debug)]
pub enum Continuation {
    Acquire(Box<datamodel::protocols::messages::AcquireCustody>),
    Stop,
    Assertion(Box<passkey::PublicKeyCredential>),
    KeyAssertion(datamodel::protocols::KeyAssertion),
    RootSignature(datamodel::protocols::RootSignerAnswer),
    RecoveryProof(datamodel::protocols::RootSignerAnswer),
    CopiesProof(Box<datamodel::protocols::RecoveryCopiesRequest>),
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
    pub logins: HashMap<ConnectionId, RequestId>,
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
        if self.members.contains_key(&connection)
            != matches!(
                opening,
                Exchange::Node(_)
                    | Exchange::Connect(_)
                    | Exchange::MemberSubscribe(_)
                    | Exchange::NetworkStatus(_)
            )
        {
            return Err(Error::Denied);
        }
        let id = RequestId(self.next_request + 1);
        if matches!(
            &opening,
            Exchange::ResumeSession(_) | Exchange::KeyLogin | Exchange::PasskeyLogin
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
            Exchange::EnrollmentRequest(data) => {
                let invite = data.write.header.author;
                step(
                    Task::Cluster(Cluster::Submit(
                        Box::new(data.write),
                        data.certificate_request,
                    )),
                    Command::Prepare {
                        version: data.cluster_protocol_version,
                        invite: Some(invite),
                    }
                    .request(),
                )
            }
            Exchange::EnrollmentStatus(data) => step(
                Task::Cluster(Cluster::Status(data.certificate_request, data.checkpoint)),
                Command::Prepare {
                    version: data.cluster_protocol_version,
                    invite: None,
                }
                .request(),
            ),
            Exchange::RootAdmins => step(Task::RootAdmins, Request::StartLogin),
            Exchange::RootRecovery => step(Task::RootRecovery, Request::Root(Call::Begin)),
            Exchange::RestoreCustody(input) => Request::Root(Call::RestoreCustody(input)),
            Exchange::SubmitControl(submission) => Request::Root(Call::Submit(submission)),
            Exchange::ReadControl(pin) => Request::Root(Call::Sequence(pin)),
            Exchange::ControlStatus => Request::Root(Call::Status),
            Exchange::RecoveryCopies => step(Task::RecoveryCopies, Request::Root(Call::Begin)),
            Exchange::RewrapRecovery(write) => Request::Root(Call::Rewrap(write)),
            Exchange::RetireRecoveryCopies(write) => Request::Root(Call::Retire(write)),
            Exchange::CheckSignedLink(v) => Request::Access(Access::CheckSignedLink(v)),
            Exchange::CreateSignedLink(v) => Request::Access(Access::CreateSignedLink(v)),
            Exchange::RegisterLinkKey(v) => Request::Access(Access::RegisterLinkKey(v)),
            Exchange::SubmitSignedLink(v) => Request::Access(Access::SubmitSignedLink(v)),
            Exchange::RequestAgentSession(request) => {
                Request::Access(Access::RequestAgent(request))
            }
            Exchange::CollectAgentSession(secret, proof) => {
                Request::Access(Access::CollectAgent(secret, proof))
            }
            Exchange::ResumeSession(credential) => Request::ResumeSession(credential),
            Exchange::ValidateRepository(check) => {
                use datamodel::protocols::SourceCheckSource;
                let task = match &check.source {
                    SourceCheckSource::Repository(r) => Task::Git(git::Check {
                        url: r.url.clone(),
                        branch: r.branch.clone(),
                        commit: r.commit.clone(),
                        flake_path: r.flake_path.clone(),
                        list_branches: r.list_branches,
                        list_commits: r.list_commits,
                    }),
                    SourceCheckSource::Image(i) => Task::Image(registry::Check {
                        image: i.image.clone(),
                        list_tags: i.list_tags,
                    }),
                };
                step(task, Request::AuthorizeSource(Box::new(check)))
            }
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
            Exchange::KeyLogin => step(Task::KeyLogin, Request::StartLogin),
            Exchange::PasskeyLogin => step(Task::Login, Request::StartLogin),
            Exchange::Account => Request::Account,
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
            Exchange::Protected(op, parts) => Request::Protected(op, parts),
            Exchange::Logout => Request::Logout,
            Exchange::Head => Request::Query(Query::Head),
            Exchange::Write(op) => Request::Write(op),
            Exchange::StateSnapshot => Request::StateSnapshot,
            Exchange::Connect(hello) => Request::Connect(hello),
            Exchange::MemberSubscribe(hello) => Request::MemberSubscribe(hello),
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
                ) {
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
            use datamodel::entities::core::*;
            use datamodel::protocols::{Repository, SourceCheck, SourceCheckSource};
            Exchange::ValidateRepository(SourceCheck {
                space_id: SpaceNumber(1),
                definition: SourceRef {
                    source_id: 1,
                    version: PositiveU32(1),
                },
                source: SourceCheckSource::Repository(Repository {
                    url: "https://github.com/team/project".into(),
                    branch: None,
                    commit: None,
                    flake_path: None,
                    list_commits: false,
                    list_branches: false,
                }),
            })
        };
        let (id, request) = calls.open(A, ExchangeId(11), validate()).unwrap();
        assert!(matches!(request, Request::AuthorizeSource(_)));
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
