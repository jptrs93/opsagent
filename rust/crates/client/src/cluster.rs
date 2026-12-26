//! Member-facing operations on a tunnel authenticated by the transport.
use crate::{ClusterClient, Error, ExchangeId, Frame, Message, msg, payload};
use datamodel::wire::{OperationError, ProjectionFrame, ProjectionNode, ProjectionNodeKind};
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
    Transfer(
        Box<payload::TransferRequest>,
        Responder<msg::TransferCustody>,
    ),
    Contribute(
        Box<payload::ContributionRequest>,
        Responder<msg::Contribute>,
    ),
    Rewrap(Box<payload::RewrapRequest>, Responder<msg::RewrapCustody>),
    /// The leader ends a rewrap after the write of this node: the receipt of
    /// the write, or its refusal.
    Rewrapped(Result<payload::NodeReceipt, OperationError>),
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
            Message::TransferCustody(msg::TransferCustody::Request(call)) => {
                ReverseRequest::Transfer(call, self.responder(id))
            }
            Message::Contribute(msg::Contribute::Request(call)) => {
                ReverseRequest::Contribute(call, self.responder(id))
            }
            Message::RewrapCustody(msg::RewrapCustody::Request(call)) => {
                ReverseRequest::Rewrap(Box::new(call), self.responder(id))
            }
            Message::RewrapCustody(msg::RewrapCustody::Written(receipt)) => {
                ReverseRequest::Rewrapped(Ok(receipt))
            }
            Message::RewrapCustody(msg::RewrapCustody::Refused(refused)) => {
                ReverseRequest::Rewrapped(Err(refused))
            }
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
}

/// Wire leaf values keyed by their full path. An empty leaf is meaningful,
/// for example a serving entry. Only a removal withdraws it.
#[derive(Debug, Default)]
pub struct NodeProjection {
    pub block_seq: u64,
    pub leaves: BTreeMap<Vec<u64>, Vec<u8>>,
}

impl NodeProjection {
    pub fn apply(&mut self, frame: ProjectionFrame, snapshot: bool) -> Result<(), Error> {
        // Validate the whole external update before changing the current view.
        // Every live frame advances one block, including an empty delta.
        if frame.snapshot != snapshot
            || (!snapshot && self.block_seq.checked_add(1) != Some(frame.block_seq))
            || frame
                .entries
                .iter()
                .any(|entry| entry.removed != entry.node.is_none())
        {
            return Err(protocol::Error::Malformed.into());
        }
        if snapshot {
            self.leaves.clear()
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
