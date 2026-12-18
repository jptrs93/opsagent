//! Translate a single external tunnel to the application inbox. The host
//! binds a trusted connection once and routes outputs by ConnectionId.
use crate::{
    Application, ConnectionId, Continuation, Credential, Exchange, ExchangeId, Message, NodeQuery,
    NodeReply, NodeRequest, Reply,
};
use ::protocol::{Exchanges, Frame, Message as M, Peer, msg as m, payload as p};
use datamodel::{block::EventHeader, operation_id::client as c, wire};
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
    Ignore,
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

    /// The host sends any immediate refusal and closes the tunnel on a protocol error.
    pub fn receive(&mut self, app: &Application, frame: Frame) -> io::Result<Option<Frame>> {
        let id = frame.id;
        match self.translate(frame)? {
            Action::Open(open) => app.open(self.connection, id, open)?,
            Action::Continue(step) => app.send(self.connection, id, step)?,
            Action::Respond(reply) => app.respond(self.connection, id, reply)?,
            Action::Refuse(out) => return Ok(Some(out)),
            Action::Ignore => {}
        }
        Ok(None)
    }

    pub(crate) fn translate(&mut self, frame: Frame) -> io::Result<Action> {
        let id = frame.id;
        let op = frame.message.operation_id();
        // A stop can cross a final notification in flight.
        if self.exchanges.operation(id).is_none()
            && matches!(
                frame.message,
                M::Subscribe(m::Subscribe::Stop(_)) | M::SubscribeState(m::SubscribeState::Stop(_))
            )
        {
            return Ok(Action::Ignore);
        }
        self.exchanges
            .advance(Peer::Client, &frame)
            .map_err(invalid)?;
        let step = match frame.message {
            M::AcquirePrimaryMaterial(m::AcquirePrimaryMaterial::InstallSlot(w)) => {
                Continuation::InstallSlot(Box::new(w))
            }
            M::AcquireCustody(
                proof @ (m::AcquireCustody::ConfirmMint(_) | m::AcquireCustody::ConfirmJoin(_)),
            ) => Continuation::Acquire(Box::new(proof)),
            M::TransferCustody(m::TransferCustody::Result(v)) => {
                return Ok(Action::Respond(NodeReply::Transfer(v)));
            }
            M::TransferCustody(m::TransferCustody::Refused(_)) => {
                return Ok(Action::Respond(NodeReply::Failed));
            }
            M::Contribute(m::Contribute::Result(v)) => {
                return Ok(Action::Respond(NodeReply::Contribution(v)));
            }
            M::Contribute(m::Contribute::Refused(_)) => {
                return Ok(Action::Respond(NodeReply::Failed));
            }
            M::QueryLogs(m::QueryLogs::Result(rows)) => {
                return Ok(Action::Respond(NodeReply::Logs(rows)));
            }
            M::QueryLogs(m::QueryLogs::CompressedResult(payload)) => {
                return Ok(Action::Respond(NodeReply::CompressedLogs(payload)));
            }
            M::QueryMetrics(m::QueryMetrics::Result(rows)) => {
                return Ok(Action::Respond(NodeReply::Metrics(rows)));
            }
            M::ClusterPrepareOutput(m::ClusterPrepareOutput::Chunk(bytes)) => {
                return Ok(Action::Respond(NodeReply::Chunk(bytes)));
            }
            M::ClusterPrepareOutput(m::ClusterPrepareOutput::Finished(_)) => {
                return Ok(Action::Respond(NodeReply::Finished));
            }
            M::QueryLogs(m::QueryLogs::Refused(_))
            | M::QueryMetrics(m::QueryMetrics::Refused(_))
            | M::ClusterPrepareOutput(m::ClusterPrepareOutput::Failed(_)) => {
                return Ok(Action::Respond(NodeReply::Failed));
            }
            M::Subscribe(m::Subscribe::Stop(_)) | M::SubscribeState(m::SubscribeState::Stop(_)) => {
                Continuation::Stop
            }
            M::PasskeyLogin(m::PasskeyLogin::Proof(v)) => authentication::assertion(v),
            M::PasskeyRegister(m::PasskeyRegister::Proof(v))
            | M::AcceptInvite(m::AcceptInvite::Proof(v))
            | M::RedeemRecovery(m::RedeemRecovery::Proof(v)) => authentication::registration(v),
            opening => match requests::open(op, opening) {
                Ok(exchange) => return Ok(Action::Open(exchange)),
                Err(e) => return self.send(id, refusal(op, e)?).map(Action::Refuse),
            },
        };
        Ok(Action::Continue(step))
    }

    pub fn output(&mut self, message: Message<ExchangeId>) -> io::Result<Frame> {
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
                        Ok(r) => replies::reply(operation, r)?,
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
        self.send(id, v)
    }
}

fn refusal(op: u32, e: Error) -> io::Result<M> {
    use wire::OperationErrorRejection as R;
    let reason = match e {
        Error::Denied => p::Reason::Denied,
        Error::Missing { .. } => p::Reason::Missing,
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
    let detail = match reason {
        p::Reason::Busy => "The server is busy. Try again in a moment.",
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
        Error::Denied => R::AccessRejection(wire::AccessRejection { items: vec![] }),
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
            browser.translate(request).unwrap()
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
        let Action::Respond(reply) = worker
            .translate(Frame::decode(&response.encode()).unwrap())
            .unwrap()
        else {
            panic!()
        };
        let result_for_client = plan.finish([(1, reply)].into());
        let out = browser
            .output(Message::Reply {
                id,
                result: result_for_client,
            })
            .unwrap();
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
