//! Per-tenant projection streams and drain waits. Only the engine thread
//! accesses these, including while the tenant has a block in flight.
use crate::{
    ConnectionId, Output, Reply, RequestId,
    node_subscription::{Data, Publication, Read, Subscription},
};
use blocklog::TenantId;
use datamodel::protocols::SubscriptionMode;
use datamodel::{
    entities::core::{ControlRecord, ControlStatementParent},
    protocols::NetworkProgress,
};
use engine::{Engine, Error, Result};
use projection::{Delta, EntityScope, Forest, NodeForest};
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
    pub(super) control: Vec<ControlRecord>,
    pub(super) members: BTreeMap<u64, ConnectionId>,
    pub(super) sessions: BTreeMap<ConnectionId, u64>,
    pub(super) streams: BTreeMap<u64, Subscription>,
    pub(super) primary: u64,
    projection: Option<NodeForest>,
    // Initialised at the handoff. Reconnect always gets a fresh scope.
    entities: BTreeMap<u64, EntityScope>,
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
            self.end(node);
        }
    }

    pub(super) fn disconnect(&mut self, node: u64, connection: ConnectionId) -> bool {
        if self.members.get(&node) != Some(&connection) {
            return false;
        }
        self.members.remove(&node);
        self.sessions.remove(&connection);
        self.end(node);
        true
    }

    fn end(&mut self, node: u64) {
        if let Some(session) = self.streams.remove(&node) {
            self.entities.remove(&node);
            self.tracker.clear(session.connection, None);
            if self.streams.is_empty() {
                self.projection = None;
            }
        }
    }

    pub(super) fn mode(&self, engine: &Engine, node: u64) -> Result<SubscriptionMode> {
        let entities = self
            .streams
            .get(&node)
            .is_some_and(|s| s.mode == SubscriptionMode::Entities);
        self.select(engine, node, entities)
    }

    fn select(&self, engine: &Engine, node: u64, entities: bool) -> Result<SubscriptionMode> {
        if engine
            .control()?
            .is_some_and(|r| r.statement.standbys.iter().any(|m| m.node_id == node))
        {
            return Ok(SubscriptionMode::Full);
        }
        // member_opening checks admission. Worker participation is
        // immutable, and a control-only voter cannot opt in.
        if entities {
            let member = engine
                .latest::<datamodel::entities::core::Node>(node)?
                .and_then(|v| v.value)
                .ok_or(Error::Denied)?;
            if !member.unredacted.operator.worker {
                return Err(Error::Denied);
            }
            return Ok(SubscriptionMode::Entities);
        }
        // The local worker shares a host with the primary's own key store.
        Ok(
            if node != self.primary && engine.assignment(node)?.is_some() {
                SubscriptionMode::Redacted
            } else {
                SubscriptionMode::Projection
            },
        )
    }

    pub(super) fn stream(&mut self, connection: ConnectionId) -> Option<&mut Subscription> {
        let node = self.sessions.get(&connection)?;
        self.streams.get_mut(node)
    }

    /// A successor takes effect immediately after its signed resume point.
    fn epoch_at(&self, seq: u64) -> Option<&ControlRecord> {
        if seq == 0 || seq > self.seq {
            return None;
        }
        self.control
            .iter()
            .rev()
            .find(|record| match &record.statement.parent {
                ControlStatementParent::ControlGenesis(_) => true,
                ControlStatementParent::ControlSuccessor(p) => seq > p.resume_from.block_seq.0,
            })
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
            || self.streams.contains_key(&node)
        {
            return Err(Error::Invalid("invalid member greeting"));
        }
        let opening = engine.member_opening(node)?;
        let mode = self.select(engine, node, hello.entities)?;
        let through = match mode {
            SubscriptionMode::Redacted | SubscriptionMode::Entities => match hello.redacted_through
            {
                None => 0,
                Some(c)
                    if self
                        .epoch_at(c.block_seq.0)
                        .is_some_and(|r| r.statement.digest() == c.control_hash) =>
                {
                    c.block_seq.0
                }
                Some(_) => return Ok(Reply::Rebase(self.control.clone())),
            },
            SubscriptionMode::Full => match hello.full_through {
                None => 0,
                Some(c)
                    if self
                        .epoch_at(c.block_seq.0)
                        .is_some_and(|r| r.statement.sequence == c.epoch)
                        && (c.block_seq.0 != self.seq
                            || engine.block_reference().as_ref() == Some(&c)) =>
                {
                    c.block_seq.0
                }
                Some(_) => return Ok(Reply::Rebase(self.control.clone())),
            },
            SubscriptionMode::Projection => self.seq,
        };
        if through > self.seq {
            return Ok(Reply::Rebase(self.control.clone()));
        }
        self.streams.insert(
            node,
            Subscription::new(connection, id, mode, through, self.seq),
        );
        Ok(Reply::Welcome(Box::new(
            datamodel::protocols::NodeWelcome {
                cluster_protocol_version: crate::enrollment::PROTOCOL_VERSION,
                opening,
                mode,
                head: self.seq,
                api: datamodel::wire::ApiEndpoint {
                    scheme: String::new(),
                    host: String::new(),
                    port: 0,
                    ca_pem: String::new(),
                },
            },
        )))
    }

    pub(super) fn advance(
        &mut self,
        tenant: TenantId,
        forest: &Forest,
        connection: ConnectionId,
        out: &mut VecDeque<Output>,
    ) -> Option<Read> {
        let &node = self.sessions.get(&connection)?;
        let stream = self.streams.get_mut(&node)?;
        let mode = stream.mode;
        stream.advance(
            tenant,
            self.seq,
            || {
                // All live workers participate in route withdrawals, even
                // when they derive their own projections from entities.
                let projection = self
                    .projection
                    .get_or_insert_with(|| NodeForest::build(forest));
                if mode == SubscriptionMode::Entities {
                    let scope = self.entities.entry(node).or_default();
                    return Data::EntitySnapshot(scope.snapshot(forest, node, self.seq));
                }
                let mut frame = projection.snapshot(node, self.seq).unwrap();
                if mode == SubscriptionMode::Projection {
                    frame.control = self.control.clone();
                }
                Data::Projection(frame, None)
            },
            out,
        )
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
        block: &datamodel::block::Block,
        bytes: u64,
        out: &mut VecDeque<Output>,
    ) -> Vec<(u64, ConnectionId)> {
        let seq = block.block_seq.0;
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
        let withdrawing = new.clone().next().is_some();
        let mut publication = if let Some(projection) = &mut self.projection {
            projection.publish(
                forest,
                delta,
                self.streams.iter().filter_map(|(&n, s)| {
                    (s.projecting() && (s.mode != SubscriptionMode::Entities || withdrawing))
                        .then_some(n)
                }),
                seq,
                new.clone(),
            )
        } else {
            projection::NodePublication::default()
        };
        for instance in new {
            let awaiting = publication
                .withdrawals
                .remove(&instance)
                .into_iter()
                .flatten()
                .map(|node| self.streams[&node].connection)
                .collect();
            self.tracker.start(instance, seq, awaiting);
        }
        let changed = block
            .core
            .as_ref()
            .and_then(|c| c.events.first())
            .is_some_and(|e| e.header.operation_id == engine::control::APPLY_CONTROL);
        let published = Publication::new(block, bytes);
        let mut slow = vec![];
        for (&node, stream) in &mut self.streams {
            let mut frame = publication.frames.remove(&node);
            if changed
                && stream.mode == SubscriptionMode::Projection
                && let Some(f) = &mut frame
            {
                f.control.push(self.control.last().unwrap().clone());
            }
            let entities = || {
                // Only core can change this scope. Reported-only blocks
                // still advance every member's cursor with an empty delta.
                if block.core.is_none() {
                    return datamodel::protocols::EntityFrame {
                        block_seq: seq,
                        entries: vec![],
                    };
                }
                self.entities
                    .get_mut(&node)
                    .unwrap()
                    .update(forest, node, seq)
            };
            if !stream.published(&published, frame, entities, out) {
                slow.push((node, stream.connection));
            }
        }
        slow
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
        nodes.streams.insert(
            1,
            Subscription::new(a, RequestId(1), SubscriptionMode::Projection, 0, 0),
        );
        nodes.streams.insert(
            2,
            Subscription::new(b, RequestId(2), SubscriptionMode::Projection, 0, 0),
        );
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
        nodes.streams.insert(
            1,
            Subscription::new(next, RequestId(3), SubscriptionMode::Projection, 0, 0),
        );
        nodes.tracker.start(44, 108, BTreeSet::from([next, b]));
        assert!(!nodes.disconnect(1, a));
        nodes.report(a, progress(110, None));
        assert!(nodes.disconnect(2, b));
        assert!(!nodes.ready());
        assert!(nodes.disconnect(1, next));
        assert_eq!(nodes.take_releases(), [44]);
    }
}
