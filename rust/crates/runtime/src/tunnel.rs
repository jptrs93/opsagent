//! Translate a single external tunnel to the application inbox. The host
//! binds a trusted connection once and routes outputs by ConnectionId.
use crate::{
    Application, ConnectionId, Continuation, Credential, Exchange, ExchangeId, Message, NodeQuery,
    NodeReply, NodeRequest, Reply,
};
use ::protocol::{Exchanges, Frame, Message as M, Peer, msg as m, payload as p};
use datamodel::{
    block::EventHeader,
    operation_id::{client as c, cluster as n},
    wire,
};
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
                M::Subscribe(m::Subscribe::Stop(_))
                    | M::SubscribeState(m::SubscribeState::Stop(_))
                    | M::FollowProjection(m::FollowProjection::Stop(_))
            )
        {
            return Ok(Action::Ignore);
        }
        self.exchanges
            .advance(Peer::Client, &frame)
            .map_err(invalid)?;
        let step = match frame.message {
            M::QueryLogs(m::QueryLogs::Result(rows)) => {
                return Ok(Action::Respond(NodeReply::Logs(rows)));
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
            M::Subscribe(m::Subscribe::Stop(_))
            | M::SubscribeState(m::SubscribeState::Stop(_))
            | M::FollowProjection(m::FollowProjection::Stop(_)) => Continuation::Stop,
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
            Message::End { id } if op(id)? == n::FOLLOW_PROJECTION => {
                (id, m::FollowProjection::Stopped(p::Empty {}).into())
            }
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
        Error::Version { .. } | Error::Referenced { .. } => p::Reason::Conflict,
        Error::Malformed | Error::Invalid(_) => p::Reason::Invalid,
        _ => p::Reason::Unavailable,
    };
    if let Some(v) = M::refused(
        op,
        p::Failure {
            reason,
            detail: String::new(),
        },
    ) {
        return Ok(v);
    }
    // Engine errors currently identify the class, without per-mutation paths.
    let rejection = match e {
        Error::Denied => R::AccessRejection(wire::AccessRejection { items: vec![] }),
        Error::Version { .. } => R::Stale(wire::Stale { mutations: vec![] }),
        Error::Malformed => R::Malformed(wire::Malformed {
            reason: wire::MalformedReason::Body,
            at: vec![],
        }),
        Error::Invalid(_) | Error::Missing { .. } | Error::Referenced { .. } => {
            R::LawViolations(wire::LawViolations {
                mutations: vec![],
                truncated: true,
            })
        }
        _ => return Err(io::ErrorKind::ConnectionAborted.into()),
    };
    M::rejected(op, wire::OperationError { rejection }).ok_or(io::ErrorKind::InvalidData.into())
}
