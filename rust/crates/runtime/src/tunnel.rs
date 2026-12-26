//! Translate a single external tunnel to the application inbox. The host
//! binds a trusted connection once and routes outputs by ConnectionId.
use crate::{
    Application, ConnectionId, Continuation, Credential, Exchange, ExchangeId, Message, NodeQuery,
    NodeReply, NodeRequest, Reply,
};
use ::application::limits;
use ::protocol::{
    Exchanges, Forwarded, Frame, Header, Message as M, Peer, Received as R, Sent, msg as m,
    payload as p, tag, view::*,
};
use bytes::Bytes;
use datamodel::{operation_id::client as c, views::Buffer, wire};
use engine::{Caller, Error, Operation};
use std::io;

mod authentication;
mod observe;
mod replies;
mod requests;

pub(crate) enum Action {
    Open(Exchange),
    Continue(Continuation),
    Respond(NodeReply),
    Refuse(Frame),
}

#[derive(Debug)]
pub struct Tunnel {
    pub connection: ConnectionId,
    exchanges: Exchanges,
}

fn invalid(_: ::protocol::Error) -> io::Error {
    io::ErrorKind::InvalidData.into()
}

impl Tunnel {
    pub fn new(connection: ConnectionId) -> Self {
        Self {
            connection,
            exchanges: Exchanges::default(),
        }
    }

    fn send(&mut self, id: ExchangeId, message: M) -> io::Result<Frame> {
        let frame = Frame { id, message };
        self.exchanges
            .advance(Peer::Server, &frame)
            .map_err(invalid)?;
        Ok(frame)
    }

    pub fn reverse(&mut self, id: ExchangeId, query: NodeQuery) -> io::Result<Frame> {
        self.send(id, observe::query(query))
    }

    /// The end of a rewrap the leader asked for: the receipt of the write
    /// of the member, or its refusal.
    pub fn answer(
        &mut self,
        id: ExchangeId,
        result: Result<p::NodeReceipt, wire::OperationError>,
    ) -> io::Result<Frame> {
        let message = match result {
            Ok(receipt) => m::RewrapCustody::Written(receipt),
            Err(error) => m::RewrapCustody::Refused(error),
        };
        self.send(id, message.into())
    }

    /// The host sends any immediate refusal and closes the tunnel on a protocol error.
    pub fn receive(&mut self, app: &Application, frame: Frame) -> io::Result<Option<Frame>> {
        let Some((id, action)) = self.read(&frame.encode().into())? else {
            return Ok(None);
        };
        match action {
            Action::Open(open) => app.open(self.connection, id, open)?,
            Action::Continue(step) => app.send(self.connection, id, step)?,
            Action::Respond(reply) => app.respond(self.connection, id, reply)?,
            Action::Refuse(out) => return Ok(Some(out)),
        }
        Ok(None)
    }

    // A stop can cross a final notification in flight.
    fn crossed(&self, header: Header) -> bool {
        self.exchanges.operation(header.id).is_none()
            && matches!(
                (header.operation, header.tag),
                (c::SUBSCRIBE, tag::Subscribe::Stop)
                    | (c::SUBSCRIBE_STATE, tag::SubscribeState::Stop)
            )
    }

    /// The exchange graph is asked from the header. Only a message it
    /// accepts is read, and it is validated where it arrived. None is a
    /// stop to ignore. The flag states whether the message opens its exchange.
    pub(crate) fn accept<'a>(
        &mut self,
        bytes: &'a [u8],
    ) -> Result<Option<(Header, bool, R<'a>)>, ::protocol::Error> {
        let (header, body) = Frame::split(bytes)?;
        let crossed = self.crossed(header);
        let opens = self.exchanges.operation(header.id).is_none();
        if !crossed {
            self.exchanges.admit(Peer::Client, header)?;
        }
        let message = R::validate(header.operation, body)?;
        Ok((!crossed).then_some((header, opens, message)))
    }

    pub(crate) fn read(&mut self, bytes: &Bytes) -> io::Result<Option<(ExchangeId, Action)>> {
        let Some((header, opens, message)) = self.accept(bytes).map_err(invalid)? else {
            return Ok(None);
        };
        let Header { id, operation, .. } = header;
        let read = if message.largest_write() > limits::mutations_per_write(operation) {
            Err(Error::Form(wire::MalformedReason::TooManyMutations))
        } else {
            act(operation, &bytes.clone().into(), message)
        };
        let action = match read {
            Ok(action) => action,
            Err(e) if opens => Action::Refuse(self.send(id, refusal(operation, e)?)?),
            Err(_) => return Err(io::ErrorKind::InvalidData.into()),
        };
        Ok(Some((id, action)))
    }

    #[cfg(test)]
    pub(crate) fn translate(&mut self, frame: Frame) -> io::Result<Option<Action>> {
        Ok(self.read(&frame.encode().into())?.map(|(_, action)| action))
    }

    fn forward(
        &mut self,
        id: ExchangeId,
        operation: u32,
        tag: u32,
        value: Buffer,
    ) -> io::Result<Sent> {
        let header = Header { id, operation, tag };
        self.exchanges
            .admit(Peer::Server, header)
            .map_err(invalid)?;
        Ok(Sent::Forwarded(Forwarded { header, value }))
    }

    pub fn output(&mut self, message: Message<ExchangeId>) -> io::Result<Sent> {
        let op = |id| {
            self.exchanges
                .operation(id)
                .ok_or(io::ErrorKind::InvalidData)
        };
        let (id, v) = match message {
            Message::Reply { id, result } => {
                let operation = op(id)?;
                (
                    id,
                    match result {
                        Ok(r) => match replies::reply(operation, r)? {
                            replies::Out::Message(v) => v,
                            replies::Out::Forwarded(tag, value) => {
                                return self.forward(id, operation, tag, value);
                            }
                        },
                        Err(e) => refusal(operation, e)?,
                    },
                )
            }
            Message::Sidecars { id, state } => (id, m::SubscribeState::Sidecars(state).into()),
            Message::Update { id, state } => (id, m::SubscribeState::Update(state).into()),
            Message::Committed { id, seq } => (id, m::Subscribe::Committed(seq).into()),
            Message::End { id } if op(id)? == c::SUBSCRIBE => {
                (id, m::Subscribe::Stopped(p::Empty {}).into())
            }
            Message::End { id } => (id, m::SubscribeState::Stopped(p::Empty {}).into()),
        };
        self.send(id, v).map(Sent::Frame)
    }
}

fn act(op: u32, frame: &Buffer, message: R<'_>) -> engine::Result<Action> {
    let most = limits::items_per_message(op);
    let step = match message {
        R::AcquireCustody(AcquireCustodyView::ConfirmMint(v)) => Continuation::Acquire(Box::new(
            m::AcquireCustody::ConfirmMint(v.owned_within(most).ok_or(requests::TOO_MANY)?),
        )),
        R::AcquireCustody(AcquireCustodyView::ConfirmJoin(v)) => {
            Continuation::Acquire(Box::new(m::AcquireCustody::ConfirmJoin(v.owned())))
        }
        R::TransferCustody(TransferCustodyView::Result(v)) => {
            return Ok(Action::Respond(NodeReply::Transfer(v.owned())));
        }
        R::Contribute(ContributeView::Result(v)) => {
            return Ok(Action::Respond(NodeReply::Contribution(v.owned())));
        }
        R::RewrapCustody(RewrapCustodyView::Write(v)) => {
            return Ok(Action::Respond(NodeReply::Rewrap(Box::new(
                v.owned_within(most).ok_or(requests::TOO_MANY)?,
            ))));
        }
        R::QueryLogs(QueryLogsView::Result(rows)) => {
            return Ok(Action::Respond(NodeReply::Logs(rows.held(frame))));
        }
        R::QueryLogs(QueryLogsView::CompressedResult(payload)) => {
            return Ok(Action::Respond(NodeReply::CompressedLogs(
                payload.held(frame),
            )));
        }
        R::QueryMetrics(QueryMetricsView::Result(rows)) => {
            return Ok(Action::Respond(NodeReply::Metrics(rows.held(frame))));
        }
        R::ClusterPrepareOutput(ClusterPrepareOutputView::Chunk(bytes)) => {
            return Ok(Action::Respond(NodeReply::Chunk(frame.part(bytes))));
        }
        R::ClusterPrepareOutput(ClusterPrepareOutputView::Finished(_)) => {
            return Ok(Action::Respond(NodeReply::Finished));
        }
        R::TransferCustody(TransferCustodyView::Refused(_))
        | R::Contribute(ContributeView::Refused(_))
        | R::RewrapCustody(RewrapCustodyView::Declined(_))
        | R::QueryLogs(QueryLogsView::Refused(_))
        | R::QueryMetrics(QueryMetricsView::Refused(_))
        | R::ClusterPrepareOutput(ClusterPrepareOutputView::Failed(_)) => {
            return Ok(Action::Respond(NodeReply::Failed));
        }
        R::Subscribe(SubscribeView::Stop(_)) | R::SubscribeState(SubscribeStateView::Stop(_)) => {
            Continuation::Stop
        }
        R::PasskeyLogin(PasskeyLoginView::Proof(v)) => authentication::assertion(v.owned()),
        R::KeyLogin(KeyLoginView::Proof(v)) => Continuation::KeyAssertion(v.owned()),
        R::RotateClusterCa(RotateClusterCaView::Request(v)) => {
            Continuation::CommitCa(Box::new(v.owned_within(most).ok_or(requests::TOO_MANY)?))
        }
        R::RootRecovery(RootRecoveryView::Proof(v)) => Continuation::RecoveryProof(v.owned()),
        R::RootAdmins(RootAdminsView::Proof(v)) => Continuation::RootSignature(v.owned()),
        R::RecoveryCopies(RecoveryCopiesView::Proof(v)) => {
            Continuation::CopiesProof(Box::new(v.owned_within(most).ok_or(requests::TOO_MANY)?))
        }
        opening => return requests::open(op, frame, opening).map(Action::Open),
    };
    Ok(Action::Continue(step))
}

/// The requester signed under a control head. `Stale` tells it to sign
/// again under the current one.
fn signed_under_control_head(op: u32) -> bool {
    use datamodel::operation_id::cluster as n;
    matches!(
        op,
        c::SUBMIT_CONTROL
            | c::ROTATE_CLUSTER_CA
            | c::ADMIT_ADMIN
            | c::RECOVER_ROOT_ADMIN
            | c::REWRAP_RECOVERY
            | c::RETIRE_RECOVERY_COPIES
            | c::RESTORE_CUSTODY
            | n::ACQUIRE_CUSTODY
            | n::ACQUIRE_PRIMARY_MATERIAL
    )
}

fn refusal(op: u32, e: Error) -> io::Result<M> {
    use wire::OperationErrorRejection as R;
    let reason = match e {
        Error::Denied | Error::Access(_) => p::Reason::Denied,
        Error::Missing { .. } => p::Reason::Missing,
        Error::Stale if signed_under_control_head(op) => p::Reason::Stale,
        Error::Version { .. } | Error::Stale | Error::Referenced { .. } => p::Reason::Conflict,
        Error::Malformed
        | Error::Form(_)
        | Error::Invalid(_)
        | Error::Request(_)
        | Error::Exhausted(_)
        | Error::Law(_)
        | Error::Rule(_) => p::Reason::Invalid,
        Error::Busy => p::Reason::Busy,
        _ => p::Reason::Unavailable,
    };
    let detail = match e {
        Error::Busy => "The server is busy. Try again in a moment.",
        Error::Law(law) => law.name,
        Error::Access(law) => law.name,
        _ => "",
    };
    if let Some(v) = M::refused(
        op,
        p::Failure {
            reason,
            detail: detail.into(),
        },
    ) {
        return Ok(v);
    }
    // Engine errors currently identify the class, without per-mutation paths.
    let rejection = match e {
        Error::Denied | Error::Access(_) => {
            R::AccessRejection(wire::AccessRejection { items: vec![] })
        }
        Error::Version { .. } | Error::Stale => R::Stale(wire::Stale { mutations: vec![] }),
        Error::Busy => R::Busy(wire::Busy {}),
        Error::Rule(rule) => R::RuleRejection(wire::RuleRejection {
            operation_id: op,
            rule,
            mutations: vec![],
            entities: vec![],
        }),
        // The engine stops at the first law and does not state the mutation.
        Error::Law(law) => R::LawViolations(wire::LawViolations {
            mutations: vec![wire::MutationViolations {
                violations: vec![wire::Violation {
                    law: law.identity.clone(),
                    paths: vec![],
                }],
            }],
            truncated: true,
        }),
        Error::Malformed => R::Malformed(wire::Malformed {
            reason: wire::MalformedReason::Body,
            at: vec![],
        }),
        Error::Form(reason) => R::Malformed(wire::Malformed { reason, at: vec![] }),
        Error::Invalid(_)
        | Error::Request(_)
        | Error::Exhausted(_)
        | Error::Missing { .. }
        | Error::Referenced { .. } => R::LawViolations(wire::LawViolations {
            mutations: vec![],
            truncated: true,
        }),
        _ => return Err(io::ErrorKind::ConnectionAborted.into()),
    };
    M::rejected(op, wire::OperationError { rejection }).ok_or(io::ErrorKind::InvalidData.into())
}

#[test]
fn writes_cannot_be_redirected_to_a_different_operation() {
    use datamodel::{
        block::{AuthorKind, EventHeaderSession},
        entities::core::NonEmptyBytes,
        operations::{EntityType, Mutation},
    };
    let proposal = |operation_id, signature| p::ProposedWrite {
        header: p::ProposalHeader {
            author_kind: AuthorKind::User,
            author: 1,
            session: Some(EventHeaderSession::UserSessionId(3)),
            author_time: 10,
            operation_id,
            nonce: [4; 8],
        },
        mutations: vec![
            Mutation::Delete {
                entity_type: EntityType::Space,
                id: 2,
                version: 3,
            }
            .into(),
        ],
        signature,
    };
    let receive = |write| {
        let mut tunnel = Tunnel::new(ConnectionId {
            application: 0,
            id: 1,
        });
        let frame = Frame {
            id: ExchangeId(1),
            message: m::EntityWrites::Request(write).into(),
        };
        tunnel.read(&frame.encode().into()).unwrap().unwrap().1
    };
    for signature in [None, Some(NonEmptyBytes(vec![5; 64]))] {
        let write = proposal(c::DEPLOYMENT_MOVE, signature.clone());
        let Action::Refuse(frame) = receive(write) else {
            panic!()
        };
        let M::EntityWrites(m::EntityWrites::Refused(error)) = frame.message else {
            panic!()
        };
        assert!(matches!(
            error.rejection,
            wire::OperationErrorRejection::Malformed(wire::Malformed {
                reason: wire::MalformedReason::Header,
                ..
            })
        ));

        let valid = proposal(c::ENTITY_WRITES, signature);
        let Action::Open(Exchange::Write(op)) = receive(valid.clone()) else {
            panic!()
        };
        assert_eq!(op.header, valid.header.into());
        assert_eq!(op.signature, valid.signature);
    }
}

#[test]
fn a_write_of_a_peer_holds_no_more_mutations_than_the_cap() {
    use datamodel::{
        block::{AuthorKind, EventHeaderSession},
        entities::core,
        operation_id::cluster,
        operations::{EntityType, Mutation},
    };
    use wire::{MalformedReason::TooManyMutations, OperationErrorRejection as R};
    let cap = ::application::limits::mutations_per_write(c::ENTITY_WRITES);
    let write = |operation_id, count: usize| p::ProposedWrite {
        header: p::ProposalHeader {
            author_kind: AuthorKind::User,
            author: 1,
            session: Some(EventHeaderSession::UserSessionId(3)),
            author_time: 10,
            operation_id,
            nonce: [4; 8],
        },
        mutations: (1..=count as u64)
            .map(|id| {
                Mutation::Delete {
                    entity_type: EntityType::Space,
                    id,
                    version: 3,
                }
                .into()
            })
            .collect(),
        signature: None,
    };
    let tunnel = || {
        Tunnel::new(ConnectionId {
            application: 0,
            id: 1,
        })
    };
    let read = |tunnel: &mut Tunnel, id, message: M| {
        let frame = Frame {
            id: ExchangeId(id),
            message,
        };
        tunnel.read(&frame.encode().into())
    };
    let entity_writes = |count| m::EntityWrites::Request(write(c::ENTITY_WRITES, count)).into();

    let mut client = tunnel();
    let Ok(Some((_, Action::Open(Exchange::Write(op))))) = read(&mut client, 1, entity_writes(cap))
    else {
        panic!()
    };
    assert_eq!(op.changes.len(), cap);
    let Ok(Some((_, Action::Refuse(frame)))) = read(&mut client, 3, entity_writes(cap + 1)) else {
        panic!()
    };
    let M::EntityWrites(m::EntityWrites::Refused(error)) = frame.message else {
        panic!()
    };
    assert!(matches!(
        error.rejection,
        R::Malformed(wire::Malformed {
            reason: TooManyMutations,
            ..
        })
    ));

    // A write inside the request of another operation.
    let collect = |count| {
        m::CollectAgentSession::Request(p::AgentCollection {
            pickup_secret: vec![1],
            activation: Some(write(c::COLLECT_AGENT_SESSION, count)),
        })
        .into()
    };
    assert!(matches!(
        read(&mut client, 5, collect(cap)),
        Ok(Some((_, Action::Open(_))))
    ));
    let Ok(Some((_, Action::Refuse(frame)))) = read(&mut client, 7, collect(cap + 1)) else {
        panic!()
    };
    let M::CollectAgentSession(m::CollectAgentSession::Refused(failure)) = frame.message else {
        panic!()
    };
    assert_eq!(failure.reason, p::Reason::Invalid);

    // A later message of an exchange has no refusal of its own.
    for count in [cap, cap + 1] {
        let mut member = tunnel();
        let id = ExchangeId(1);
        let request = m::AcquireCustody::Request(p::AcquireRequest {
            request: p::KeyRequest {
                control_head: [0; 32],
                principal_id: 1,
                material: p::KeyRequestMaterial::ScopeShare(p::ScopeShare {
                    entitlement_id: 1,
                    key_id: 1,
                }),
                standby_assignment_id: None,
                recipient: datamodel::entities::core::NonEmptyBytes(vec![2]),
                signature: [0; 64],
            },
            offset_seed: None,
        });
        assert!(matches!(
            read(&mut member, 1, request.into()),
            Ok(Some((_, Action::Open(_))))
        ));
        let offer = core::MintOffer {
            terms: core::MintTerms {
                cluster: [1; 32],
                leader: 1,
                leadership_epoch: datamodel::control::EntityVersion(1),
                holder: core::MintTermsHolder::CustodyEntitlementId(1),
                suite: core::CustodySuite::Standard,
                key_id: 1,
                scope: datamodel::custody::Scope::Leader.into(),
                key_epoch: core::PositiveU64(1),
                recovery_recipient: core::WrappingKeyRef {
                    recipient_id: 1,
                    version: datamodel::control::EntityVersion(1),
                },
                recovery_key_hash: [3; 32],
                leader_point: None,
                attempt: [4; 32],
            },
            signature: [0; 64],
        };
        member
            .send(id, m::AcquireCustody::Mint(offer).into())
            .unwrap();
        let confirmation = p::MintConfirmation {
            write: write(cluster::ACQUIRE_CUSTODY, count),
            recovery: core::SealedCopy {
                encapsulation: core::NonEmptyBytes(vec![5]),
                nonce: core::NonEmptyBytes(vec![6]),
                ciphertext: core::NonEmptyBytes(vec![7]),
            },
        };
        let step = read(
            &mut member,
            1,
            m::AcquireCustody::ConfirmMint(confirmation).into(),
        );
        assert_eq!(
            matches!(
                step,
                Ok(Some((_, Action::Continue(Continuation::Acquire(_)))))
            ),
            count == cap
        );
        assert_eq!(step.is_err(), count > cap);
    }
}

#[test]
fn signed_link_exchange_requires_the_underlying_parent_operation() {
    use datamodel::{
        control::WriteTrust,
        entities::core::{NonEmptyBytes, UserRecovery},
        operations::Mutation,
    };
    let session = p::SessionInfo {
        kind: p::SessionKind::User,
        principal_id: 1,
        session_id: 3,
        expires_at: 100,
        cluster: [7; 32],
        write_trust: WriteTrust::VerifiedWrites,
        observed_block: 1,
    };
    let recovery = UserRecovery {
        id: 0,
        user_id: 2,
        expires_at: 90,
        status: datamodel::entities::core::UserRecoveryStatus::Active,
    };
    let open = |op| {
        let mut write = session.write(op, 10, [Mutation::Create(recovery.clone().into())]);
        write.signature = Some(NonEmptyBytes(vec![5; 64]));
        let bytes = datamodel::Record::encoded(&m::CreateSignedLink::Request(write));
        let bytes = Buffer::from(bytes);
        requests::open(
            c::CREATE_SIGNED_LINK,
            &bytes,
            R::validate(c::CREATE_SIGNED_LINK, bytes.as_ref()).unwrap(),
        )
    };
    for id in [c::CREATE_SIGNED_LINK, c::CREATE_INVITE] {
        assert!(matches!(
            open(id),
            Err(Error::Form(wire::MalformedReason::Header))
        ));
    }
    let Exchange::CreateSignedLink(op) = open(c::CREATE_RECOVERY).unwrap() else {
        panic!()
    };
    assert_eq!(op.header.operation_id, c::CREATE_RECOVERY);
}

#[test]
fn busy_has_a_refusal_of_its_own_for_a_request_and_for_a_write() {
    let frame = |operation| {
        let id = ExchangeId(1);
        let message = refusal(operation, Error::Busy).unwrap();
        Frame::decode(&Frame { id, message }.encode())
            .unwrap()
            .message
    };
    let M::Head(m::Head::Refused(failure)) = frame(c::HEAD) else {
        panic!()
    };
    assert_eq!(failure.reason, p::Reason::Busy);
    assert!(!failure.detail.is_empty());
    let M::RegisterUserKey(m::RegisterUserKey::Refused(error)) = frame(c::REGISTER_USER_KEY) else {
        panic!()
    };
    assert_eq!(
        error.rejection,
        wire::OperationErrorRejection::Busy(wire::Busy {})
    );
}

#[test]
fn an_unchanged_entity_is_refused_by_the_rule_of_its_operation() {
    let unchanged = Error::Rule(wire::OperationRule::Unchanged);
    let message = refusal(c::ENTITY_WRITES, unchanged).unwrap();
    let frame = Frame {
        id: ExchangeId(1),
        message,
    };
    let M::EntityWrites(m::EntityWrites::Refused(error)) =
        Frame::decode(&frame.encode()).unwrap().message
    else {
        panic!()
    };
    assert_eq!(
        error.rejection,
        wire::OperationErrorRejection::RuleRejection(wire::RuleRejection {
            operation_id: c::ENTITY_WRITES,
            rule: wire::OperationRule::Unchanged,
            mutations: vec![],
            entities: vec![],
        })
    );
}

#[test]
fn log_compression_passes_through_the_primary_unchanged() {
    use crate::observability::{Completion, LogQuery, Observation, Plan};
    use futures_util::FutureExt;

    let gzip = Some(p::Compression::Gzip);
    for accepted in [None, gzip] {
        let M::QueryLogs(m::QueryLogs::Request(query)) =
            observe::query(NodeQuery::QueryLogs(LogQuery {
                accept_compression: accepted,
                ..Default::default()
            }))
        else {
            panic!()
        };
        let (client, mut driver) = client::Client::connect();
        let mut pending = std::pin::pin!(client.deployment_logs(query));
        assert!(pending.as_mut().now_or_never().is_none());
        let mut browser = Tunnel::new(ConnectionId {
            application: 0,
            id: 1,
        });
        let mut worker = Tunnel::new(ConnectionId {
            application: 0,
            id: 2,
        });
        let request = driver.outgoing.try_recv().unwrap();
        let id = request.id;
        let Action::Open(Exchange::Observe(Observation::DeploymentLogs(query))) =
            browser.translate(request).unwrap().unwrap()
        else {
            panic!()
        };
        let plan = Plan {
            nodes: vec![1],
            query: NodeQuery::QueryLogs(query),
            completion: Completion::Direct,
        };
        let call = worker.reverse(ExchangeId(2), plan.query.clone()).unwrap();
        let M::QueryLogs(m::QueryLogs::Request(q)) = call.message else {
            panic!()
        };
        assert_eq!(q.accept_compression, accepted);
        let rows = p::LogResults {
            records: vec![p::LogRecord {
                message: "hello".repeat(2000),
                raw: Some(vec![1; 10000]),
                ..Default::default()
            }],
            warnings: vec!["partial".into()],
            stats: p::Stats {
                matched: 1,
                ..Default::default()
            },
            ..Default::default()
        };
        let result = client::logs::reply(rows.clone(), q.accept_compression).unwrap();
        let response = Frame {
            id: call.id,
            message: result.clone().into(),
        };
        let Action::Respond(reply) = worker.translate(response).unwrap().unwrap() else {
            panic!()
        };
        let result_for_client = plan.finish([(1, reply)].into());
        let out = browser
            .output(Message::Reply {
                id,
                result: result_for_client,
            })
            .unwrap();
        let out = Frame::decode(&out.encode()).unwrap();
        match (accepted, result, &out.message) {
            (
                Some(_),
                m::QueryLogs::CompressedResult(sent),
                M::DeploymentLogs(m::DeploymentLogs::CompressedResult(received)),
            ) => {
                assert_eq!(&sent, received);
            }
            (None, m::QueryLogs::Result(_), M::DeploymentLogs(m::DeploymentLogs::Result(_))) => {}
            _ => panic!("unexpected log result format"),
        }
        driver
            .receive(Frame::decode(&out.encode()).unwrap())
            .unwrap();
        assert_eq!(pending.now_or_never().unwrap().unwrap(), rows);
    }
}

#[test]
fn only_a_message_the_exchange_graph_accepts_is_read() {
    use ::protocol::Error::{Malformed, UnexpectedMessage, WrongInitiator};
    use datamodel::{codec, operation_id::cluster};

    fn framed(id: u64, operation: u32, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        codec::put_varint(&mut out, id);
        codec::put_varint(&mut out, operation.into());
        codec::put_len_prefixed(&mut out, body);
        out
    }
    let tunnel = |id| Tunnel::new(ConnectionId { application: 0, id });
    let answer = |id| {
        let rows = p::LogResults {
            records: vec![p::LogRecord::default(); 10_000],
            ..Default::default()
        };
        let message = m::QueryLogs::Result(rows).into();
        Frame { id, message }.encode()
    };
    let undecodable = |operation, tag: u32| framed(1, operation, &[(tag << 3 | 2) as u8, 0xff]);

    let mut client = tunnel(1);
    for bytes in [
        answer(ExchangeId(1)),
        undecodable(cluster::QUERY_LOGS, tag::QueryLogs::Result),
        undecodable(c::DEPLOYMENT_LOGS, tag::DeploymentLogs::Result),
    ] {
        assert_eq!(client.accept(&bytes).unwrap_err(), UnexpectedMessage);
        let refused = client.read(&bytes.clone().into()).err().unwrap();
        assert_eq!(refused.kind(), io::ErrorKind::InvalidData);
    }
    let request = undecodable(c::DEPLOYMENT_LOGS, tag::DeploymentLogs::Request);
    assert_eq!(client.accept(&request).unwrap_err(), Malformed);

    let stop = Frame {
        id: ExchangeId(7),
        message: m::Subscribe::Stop(p::Empty {}).into(),
    };
    assert!(matches!(client.read(&stop.encode().into()), Ok(None)));
    assert!(matches!(client.translate(stop), Ok(None)));

    let mut worker = tunnel(2);
    let id = ExchangeId(2);
    assert_eq!(worker.accept(&answer(id)).unwrap_err(), WrongInitiator);
    worker
        .reverse(id, NodeQuery::QueryLogs(Default::default()))
        .unwrap();
    let Ok(Some((_, Action::Respond(NodeReply::Logs(rows))))) = worker.read(&answer(id).into())
    else {
        panic!()
    };
    assert_eq!(rows.records().len(), 10_000);
    assert_eq!(worker.accept(&answer(id)).unwrap_err(), WrongInitiator);
}

#[test]
fn what_a_peer_sends_is_read_within_the_length_of_its_frame_and_a_constant() {
    use crate::observability::{
        Completion, LogQuery, MetricData, MetricResults, MetricsQuery, Mode, Observation, Plan,
        Range, Scope, Series, TimeRange,
    };
    use ::protocol::{Forwarded, framing};
    use alloc_count::asked;
    use datamodel::{
        block::{AuthorKind, EventHeaderSession},
        codec,
        operation_id::cluster,
        operations::{EntityType, Mutation},
    };

    const SLACK: usize = 16 * 1024;
    let tunnel = |id| Tunnel::new(ConnectionId { application: 0, id });

    let cap = limits::mutations_per_write(c::ENTITY_WRITES);
    let write = p::ProposedWrite {
        header: p::ProposalHeader {
            author_kind: AuthorKind::User,
            author: 1,
            session: Some(EventHeaderSession::UserSessionId(3)),
            author_time: 10,
            operation_id: c::ENTITY_WRITES,
            nonce: [4; 8],
        },
        mutations: (1..=cap as u64)
            .map(|id| {
                Mutation::Delete {
                    entity_type: EntityType::Space,
                    id,
                    version: 3,
                }
                .into()
            })
            .collect(),
        signature: None,
    };
    let frame: Bytes = Frame {
        id: ExchangeId(1),
        message: m::EntityWrites::Request(write).into(),
    }
    .encode()
    .into();
    let (read, used) = asked(|| tunnel(1).read(&frame));
    let Ok(Some((_, Action::Open(Exchange::Write(op))))) = read else {
        panic!()
    };
    assert_eq!(op.changes.len(), cap);
    let changes = cap * size_of::<engine::Change>();
    assert!(used <= frame.len() + changes + SLACK, "{used}");

    let mut browser = tunnel(1);
    let mut worker = tunnel(2);
    let M::QueryLogs(m::QueryLogs::Request(query)) =
        observe::query(NodeQuery::QueryLogs(LogQuery::default()))
    else {
        panic!()
    };
    let request = Frame {
        id: ExchangeId(1),
        message: m::DeploymentLogs::Request(query).into(),
    };
    let Action::Open(Exchange::Observe(Observation::DeploymentLogs(query))) =
        browser.translate(request).unwrap().unwrap()
    else {
        panic!()
    };
    let plan = Plan {
        nodes: vec![1],
        query: NodeQuery::QueryLogs(query),
        completion: Completion::Direct,
    };
    worker.reverse(ExchangeId(2), plan.query.clone()).unwrap();
    let mut rows = Vec::new();
    codec::put_len_field(&mut rows, 1, &vec![0; framing::SESSION_LIMIT - 32]);
    let mut body = Vec::new();
    codec::put_len_field(&mut body, tag::QueryLogs::Result, &rows);
    let mut answer = vec![2];
    codec::put_varint(&mut answer, cluster::QUERY_LOGS.into());
    codec::put_len_prefixed(&mut answer, &body);
    assert!(answer.len() <= framing::SESSION_LIMIT);
    let answer = Bytes::from(answer);
    let (sent, used) = asked(|| {
        let Ok(Some((_, Action::Respond(reply)))) = worker.read(&answer) else {
            panic!()
        };
        let result = plan.finish([(1, reply)].into());
        let id = ExchangeId(1);
        browser
            .output(Message::Reply { id, result })
            .unwrap()
            .encode()
    });
    assert_eq!(sent.len(), answer.len());
    assert!(used <= answer.len() + SLACK, "{used}");

    let gaps = 1_000_000;
    let rows = MetricResults {
        data: MetricData::Range(Range {
            start: 0,
            step_ms: 1,
            buckets: gaps,
            series: vec![Series {
                source: Default::default(),
                field: "cpu".into(),
                kind: 1,
                values: vec![None; gaps as usize],
            }],
            scanned_rows: 0,
            took_ms: 0,
        }),
        warnings: vec![],
    };
    let query = NodeQuery::QueryMetrics(MetricsQuery {
        scope: Scope::Nodes(None),
        mode: Mode::Range {
            time: TimeRange {
                start: Some(0),
                end: Some(i64::from(gaps)),
            },
            step_ms: 1,
        },
        fields: vec![],
    });
    let plan = Plan {
        nodes: vec![1],
        query: query.clone(),
        completion: Completion::Direct,
    };
    worker.reverse(ExchangeId(4), query).unwrap();
    let answer: Bytes = Frame {
        id: ExchangeId(4),
        message: m::QueryMetrics::Result(rows).into(),
    }
    .encode()
    .into();
    assert!(answer.len() < 2 * gaps as usize);
    let (sent, used) = asked(|| {
        let Ok(Some((_, Action::Respond(reply)))) = worker.read(&answer) else {
            panic!()
        };
        let Ok(replies::Out::Forwarded(tag, value)) = plan
            .finish([(1, reply)].into())
            .and_then(|r| replies::reply(c::METRICS, r).map_err(|_| Error::Unavailable))
        else {
            panic!()
        };
        let header = Header {
            id: ExchangeId(3),
            operation: c::METRICS,
            tag,
        };
        Sent::Forwarded(Forwarded { header, value }).encode()
    });
    assert!(sent.len() >= gaps as usize);
    assert!(used <= answer.len() + SLACK, "{used}");
}

#[test]
#[ignore = "measure an optimized build with --ignored --nocapture"]
fn measure_the_read_of_a_write_and_the_forward_of_a_log_result() {
    use crate::observability::{Completion, LogQuery, Observation, Plan};
    use datamodel::{
        block::{AuthorKind, EventHeaderSession},
        entities::reported::*,
        operations::{EntityType, Mutation},
    };
    use std::{hint::black_box, time::Instant};

    fn measure<T>(label: &str, rounds: u32, mut f: impl FnMut() -> T) {
        let start = Instant::now();
        for _ in 0..rounds {
            black_box(f());
        }
        eprintln!(
            "{label} {} us/op",
            start.elapsed().as_micros() / u128::from(rounds)
        );
    }
    let tunnel = |id| Tunnel::new(ConnectionId { application: 0, id });

    let cap = limits::mutations_per_write(c::ENTITY_WRITES) as u64;
    let deletes = (1..=cap).map(|id| Mutation::Delete {
        entity_type: EntityType::Space,
        id,
        version: 3,
    });
    let statuses = (1..=cap).map(|instance_id| {
        Mutation::Create(
            InstanceStatus::from(LogicalInstanceStatus {
                instance_id,
                updated_at: 23,
                preparer: None,
                runner: Some(RunnerStatus {
                    running_pid: None,
                    running_artifact: None,
                    status: RunningStatus::Running,
                    number_of_restarts: 3,
                    last_restart_at: Some(17),
                    exit_code: None,
                    crash_reason: None,
                    devices: vec![],
                }),
            })
            .into(),
        )
    });
    let writes: [(&str, Vec<Mutation>); 2] = [
        ("deletes", deletes.collect()),
        ("status creates", statuses.collect()),
    ];
    for (label, mutations) in writes {
        let write = p::ProposedWrite {
            header: p::ProposalHeader {
                author_kind: AuthorKind::User,
                author: 1,
                session: Some(EventHeaderSession::UserSessionId(3)),
                author_time: 10,
                operation_id: c::ENTITY_WRITES,
                nonce: [4; 8],
            },
            mutations: mutations.into_iter().map(Into::into).collect(),
            signature: None,
        };
        let frame: Bytes = Frame {
            id: ExchangeId(1),
            message: m::EntityWrites::Request(write).into(),
        }
        .encode()
        .into();
        eprintln!("write of {cap} {label}, {} bytes", frame.len());
        measure("write read from its frame", 200, || {
            tunnel(1).read(&frame).unwrap()
        });
        measure("write decoded owned and encoded into changes", 200, || {
            let Frame { message, .. } = Frame::decode(&frame).unwrap();
            let M::EntityWrites(m::EntityWrites::Request(write)) = message else {
                panic!()
            };
            let typed = write.mutations.into_iter().map(Mutation::try_from);
            let changes = typed.map(|m| m.map(engine::Change::from));
            changes.collect::<Result<Vec<_>, _>>().unwrap()
        });
    }

    let record = p::LogRecord {
        message: "request served in 12 ms with status 200 for /v1/health".into(),
        raw: Some(vec![b'x'; 120]),
        ..Default::default()
    };
    let rows = p::LogResults {
        records: vec![record; 40_000],
        ..Default::default()
    };
    let M::QueryLogs(m::QueryLogs::Request(query)) =
        observe::query(NodeQuery::QueryLogs(LogQuery::default()))
    else {
        panic!()
    };
    let request = Frame {
        id: ExchangeId(1),
        message: m::DeploymentLogs::Request(query).into(),
    };
    let answer: Bytes = Frame {
        id: ExchangeId(2),
        message: m::QueryLogs::Result(rows).into(),
    }
    .encode()
    .into();
    eprintln!("log result of 40000 records, {} bytes", answer.len());
    measure("log result forwarded", 20, || {
        let mut browser = tunnel(1);
        let mut worker = tunnel(2);
        let Action::Open(Exchange::Observe(Observation::DeploymentLogs(query))) =
            browser.translate(request.clone()).unwrap().unwrap()
        else {
            panic!()
        };
        let plan = Plan {
            nodes: vec![1],
            query: NodeQuery::QueryLogs(query),
            completion: Completion::Direct,
        };
        worker.reverse(ExchangeId(2), plan.query.clone()).unwrap();
        let Ok(Some((_, Action::Respond(reply)))) = worker.read(&answer) else {
            panic!()
        };
        let result = plan.finish([(1, reply)].into());
        let id = ExchangeId(1);
        browser
            .output(Message::Reply { id, result })
            .unwrap()
            .encode()
    });
    measure("log result decoded owned and encoded", 20, || {
        let Frame { message, .. } = Frame::decode(&answer).unwrap();
        let M::QueryLogs(m::QueryLogs::Result(rows)) = message else {
            panic!()
        };
        Frame {
            id: ExchangeId(1),
            message: m::DeploymentLogs::Result(rows).into(),
        }
        .encode()
    });
}
