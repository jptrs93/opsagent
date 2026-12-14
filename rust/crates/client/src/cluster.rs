//! Member-facing operations on a tunnel authenticated by the transport.
use crate::{ClusterClient, Error, Exchange, ExchangeId, Frame, Message, msg, payload};
use datamodel::wire::{ProjectionFrame, ProjectionNode, ProjectionNodeKind};
use std::{collections::BTreeMap, marker::PhantomData};

/// The responder carries the exchange ID and the connection it belongs to.
/// A host can move it to a task while the tunnel continues to receive requests.
#[derive(Debug)]
pub struct Responder<M> {
    client: ClusterClient,
    id: ExchangeId,
    kind: PhantomData<M>,
}

impl<M: Into<Message>> Responder<M> {
    pub fn is_closed(&self) -> bool {
        let crate::Client(state) = &self.client.0;
        state
            .lock()
            .unwrap()
            .as_ref()
            .is_none_or(|conn| conn.exchanges.operation(self.id).is_none())
    }

    pub fn send(&self, message: M) -> Result<(), Error> {
        self.client.0.respond(self.id, message)
    }
}

#[derive(Debug)]
pub enum ReverseRequest {
    Logs(payload::LogQuery, Responder<msg::QueryLogs>),
    Metrics(payload::MetricsQuery, Responder<msg::QueryMetrics>),
    PrepareOutput(
        payload::DeploymentVersion,
        Responder<msg::ClusterPrepareOutput>,
    ),
}

impl ClusterClient {
    fn responder<M>(&self, id: ExchangeId) -> Responder<M> {
        Responder {
            client: self.clone(),
            id,
            kind: PhantomData,
        }
    }

    /// Translate a reverse opening returned by the connection driver.
    pub fn reverse(&self, frame: Frame) -> Result<ReverseRequest, Error> {
        let id = frame.id;
        Ok(match frame.message {
            Message::QueryLogs(msg::QueryLogs::Request(query)) => {
                ReverseRequest::Logs(query, self.responder(id))
            }
            Message::QueryMetrics(msg::QueryMetrics::Request(query)) => {
                ReverseRequest::Metrics(query, self.responder(id))
            }
            Message::ClusterPrepareOutput(msg::ClusterPrepareOutput::Request(version)) => {
                ReverseRequest::PrepareOutput(version, self.responder(id))
            }
            _ => return Err(protocol::Error::UnexpectedMessage.into()),
        })
    }

    /// A fresh member or distributor connection always starts from a snapshot.
    /// Only the worker knows when it can acknowledge persistence or application.
    pub async fn follow_node_state(&self) -> Result<Following, Error> {
        let mut stream = self.follow_projection()?;
        match stream.next().await? {
            msg::FollowProjection::Snapshot(frame) => {
                let mut projection = NodeProjection::default();
                projection.apply(frame, true)?;
                Ok(Following { projection, stream })
            }
            msg::FollowProjection::Refused(e) => Err(e.into()),
            _ => unreachable!("opening completes with a snapshot or a refusal"),
        }
    }
}

#[derive(Debug)]
pub struct Following {
    pub projection: NodeProjection,
    stream: Exchange<msg::FollowProjection>,
}

impl Following {
    pub async fn advance(&mut self) -> Result<bool, Error> {
        Ok(self.advance_entries().await?.is_some())
    }

    /// Apply the next frame and return the number of changed leaves, or
    /// None at the end. An unrelated block advances the sequence without
    /// requiring any work from the machine reconciler.
    pub async fn advance_entries(&mut self) -> Result<Option<usize>, Error> {
        match self.stream.next().await? {
            msg::FollowProjection::Update(frame) => {
                let entries = frame.entries.len();
                self.projection.apply(frame, false)?;
                Ok(Some(entries))
            }
            msg::FollowProjection::Stopped(_) => Ok(None),
            _ => unreachable!("only updates and a stop follow the snapshot"),
        }
    }

    pub async fn stop(mut self) -> Result<NodeProjection, Error> {
        if !self.stream.ended {
            match self
                .stream
                .send(msg::FollowProjection::Stop(payload::Empty {}))
            {
                Ok(()) | Err(Error::Ended) => {}
                Err(e) => return Err(e),
            }
            while self.advance().await? {}
        }
        Ok(self.projection)
    }
}

/// Wire leaf values keyed by their full path. An empty leaf is meaningful,
/// for example a serving entry. Only a removal withdraws it.
#[derive(Debug, Default)]
pub struct NodeProjection {
    pub block_seq: u64,
    pub leaves: BTreeMap<Vec<u64>, Vec<u8>>,
}

impl NodeProjection {
    fn apply(&mut self, frame: ProjectionFrame, snapshot: bool) -> Result<(), Error> {
        // Validate the whole external update before changing the current view.
        // Invisible blocks can leave gaps between successive frames.
        if frame.snapshot != snapshot
            || (!snapshot && frame.block_seq <= self.block_seq)
            || frame
                .entries
                .iter()
                .any(|entry| entry.removed != entry.node.is_none())
        {
            return Err(protocol::Error::Malformed.into());
        }
        for entry in frame.entries {
            let path = entry.path.elements;
            if !snapshot {
                for key in crate::viewer::paths_under(&self.leaves, &path) {
                    self.leaves.remove(&key);
                }
            }
            if let Some(node) = entry.node {
                self.insert(path, node);
            }
        }
        self.block_seq = frame.block_seq;
        Ok(())
    }

    fn insert(&mut self, path: Vec<u64>, node: ProjectionNode) {
        match node.kind {
            ProjectionNodeKind::Leaf => {
                self.leaves.insert(path, node.leaf);
            }
            ProjectionNodeKind::Branch => {
                for child in node.children {
                    let mut next = path.clone();
                    next.push(child.key);
                    self.insert(next, child);
                }
            }
        }
    }
}
