//! Per-tenant projection streams and drain waits. Only the engine thread
//! accesses these, including while the tenant has a block in flight.
use crate::{ConnectionId, Message, Output, Reply, RequestId};
use datamodel::protocols::NetworkProgress;
use engine::{Engine, Error, Result};
use projection::{Delta, Forest, NodeForest};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug)]
struct Drain {
    seq: u64,
    awaiting: BTreeSet<ConnectionId>,
}

#[derive(Debug, Default)]
struct Tracker {
    waiting: BTreeMap<u64, Drain>,
    released: Vec<u64>,
}

impl Tracker {
    fn start(&mut self, instance: u64, seq: u64, awaiting: BTreeSet<ConnectionId>) {
        if awaiting.is_empty() {
            self.released.push(instance);
        } else {
            self.waiting.insert(instance, Drain { seq, awaiting });
        }
    }

    fn clear(&mut self, session: ConnectionId, through: Option<u64>) {
        self.waiting.retain(|&instance, drain| {
            if through.is_none_or(|seq| drain.seq <= seq)
                && drain.awaiting.remove(&session)
                && drain.awaiting.is_empty()
            {
                self.released.push(instance);
                return false;
            }
            true
        });
    }
}

#[derive(Debug, Default)]
pub(super) struct Nodes {
    pub(super) seq: u64,
    pub(super) members: BTreeMap<u64, ConnectionId>,
    sessions: BTreeMap<ConnectionId, u64>,
    pub(super) control: BTreeMap<ConnectionId, RequestId>,
    streams: BTreeMap<u64, (ConnectionId, RequestId)>,
    projection: Option<NodeForest>,
    tracker: Tracker,
}

impl Nodes {
    pub(super) fn ready(&self) -> bool {
        !self.tracker.released.is_empty()
    }

    pub(super) fn take_releases(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.tracker.released)
    }

    pub(super) fn connect(&mut self, node: u64, connection: ConnectionId) {
        self.sessions.insert(connection, node);
        if let Some(old) = self.members.insert(node, connection) {
            self.sessions.remove(&old);
            self.control.remove(&old);
            self.end(node);
        }
    }

    pub(super) fn disconnect(&mut self, node: u64, connection: ConnectionId) -> bool {
        if self.members.get(&node) != Some(&connection) {
            return false;
        }
        self.members.remove(&node);
        self.sessions.remove(&connection);
        self.control.remove(&connection);
        self.end(node);
        true
    }

    fn end(&mut self, node: u64) {
        if let Some((session, _)) = self.streams.remove(&node) {
            self.tracker.clear(session, None);
            if self.streams.is_empty() {
                self.projection = None;
            }
        }
    }

    pub(super) fn stop(&mut self, connection: ConnectionId, id: RequestId) -> bool {
        let Some(&node) = self.sessions.get(&connection) else {
            return false;
        };
        if self.streams.get(&node) != Some(&(connection, id)) {
            return false;
        }
        self.end(node);
        true
    }

    pub(super) fn welcome(
        &mut self,
        engine: &Engine,
        connection: ConnectionId,
        id: RequestId,
        hello: datamodel::protocols::NodeHello,
    ) -> Result<Reply> {
        let &node = self.sessions.get(&connection).ok_or(Error::Denied)?;
        if hello.cluster_protocol_version != crate::enrollment::PROTOCOL_VERSION
            || self.control.contains_key(&connection)
        {
            return Err(Error::Invalid("invalid member greeting"));
        }
        let opening = engine.member_opening(node)?;
        self.control.insert(connection, id);
        Ok(Reply::Welcome(Box::new(
            datamodel::protocols::NodeWelcome {
                cluster_protocol_version: crate::enrollment::PROTOCOL_VERSION,
                opening,
                api: datamodel::wire::ApiEndpoint {
                    scheme: String::new(),
                    host: String::new(),
                    port: 0,
                    ca_pem: String::new(),
                },
            },
        )))
    }

    pub(super) fn follow(
        &mut self,
        forest: &Forest,
        connection: ConnectionId,
        id: RequestId,
    ) -> Result<Reply> {
        let &node = self.sessions.get(&connection).ok_or(Error::Denied)?;
        let projection = self
            .projection
            .get_or_insert_with(|| NodeForest::build(forest));
        let frame = projection.snapshot(node, self.seq).ok_or(Error::Denied)?;
        self.streams.insert(node, (connection, id));
        Ok(Reply::Projection(Box::new(frame)))
    }

    pub(super) fn report(&mut self, connection: ConnectionId, progress: NetworkProgress) {
        if progress.reconciliation_error.is_none() {
            self.tracker.clear(connection, Some(progress.applied_seq));
        }
    }

    pub(super) fn publish(
        &mut self,
        forest: &Forest,
        delta: &Delta,
        engine: &Engine,
        seq: u64,
        out: &mut VecDeque<Output>,
    ) {
        self.seq = seq;
        let drains = &engine.indexes().drains;
        // A timeout or eviction can finish a drain while a report is queued.
        self.tracker
            .waiting
            .retain(|instance, _| drains.contains_key(instance));
        self.tracker
            .released
            .retain(|instance| drains.contains_key(instance));
        let new = drains
            .iter()
            .filter_map(|(&id, d)| (d.block_seq == seq).then_some(id));
        let Some(projection) = &mut self.projection else {
            self.tracker.released.extend(new);
            return;
        };
        let mut publication = projection.publish(
            forest,
            delta,
            self.streams.keys().copied(),
            seq,
            new.clone(),
        );
        for instance in new {
            let awaiting = publication
                .withdrawals
                .remove(&instance)
                .into_iter()
                .flatten()
                .map(|node| self.streams[&node].0)
                .collect();
            self.tracker.start(instance, seq, awaiting);
        }
        for (node, frame) in publication.frames {
            let (connection, id) = self.streams[&node];
            out.push_back(Output::Send {
                connection,
                message: Message::Reply {
                    id,
                    result: Ok(Reply::Projection(Box::new(frame))),
                },
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_drains_follow_the_subscribed_session() {
        let mut nodes = Nodes::default();
        let a = ConnectionId {
            application: 0,
            id: 1,
        };
        let b = ConnectionId {
            application: 1,
            id: 1,
        };
        let next = ConnectionId {
            application: 1,
            id: 2,
        };
        nodes.connect(1, a);
        nodes.connect(2, b);
        nodes.streams.insert(1, (a, RequestId(1)));
        nodes.streams.insert(2, (b, RequestId(2)));
        nodes.tracker.start(41, 99, BTreeSet::new());
        assert_eq!(nodes.take_releases(), [41]);
        nodes.tracker.start(42, 100, BTreeSet::from([a, b]));
        nodes.tracker.start(43, 105, BTreeSet::from([a]));
        let progress = |applied_seq, reconciliation_error| NetworkProgress {
            persisted_seq: 110,
            applied_seq,
            reconciliation_error,
        };
        nodes.report(b, progress(110, None));
        nodes.report(a, progress(110, Some("failed".into())));
        nodes.report(a, progress(99, None));
        assert!(!nodes.ready());
        nodes.report(a, progress(100, None));
        assert_eq!(nodes.take_releases(), [42]);
        nodes.connect(1, next);
        assert_eq!(nodes.take_releases(), [43]);
        nodes.streams.insert(1, (next, RequestId(3)));
        nodes.tracker.start(44, 108, BTreeSet::from([next, b]));
        assert!(!nodes.disconnect(1, a));
        nodes.report(a, progress(110, None));
        assert!(nodes.stop(b, RequestId(2)));
        assert!(!nodes.ready());
        assert!(nodes.disconnect(1, next));
        assert_eq!(nodes.take_releases(), [44]);
    }
}
