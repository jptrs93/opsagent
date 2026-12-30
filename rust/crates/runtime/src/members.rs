//! Per-tenant projection streams and drain waits. Only the engine thread
//! accesses these, including while the tenant has a block in flight.
use crate::{
    ConnectionId, Output, Reply, RequestId,
    decisions::Decisions,
    drains::Tracker,
    node_subscription::{Data, Publication, Read, Subscription},
};
use blocklog::TenantId;
use datamodel::protocols::SubscriptionMode;
use datamodel::{
    Record,
    entities::core::Node,
    protocols::{NetworkProgress, SubscriptionRequest},
    wire::CheckpointPin,
};
use engine::{Engine, Error, Result, series::NODE};
use projection::{Delta, EntityScope, Forest, NodeForest};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Default)]
pub(super) struct Nodes {
    pub(super) seq: u64,
    pub(super) decisions: Decisions,
    /// Connections admitted by control state alone, without worker enrolment.
    pub(super) participants: BTreeSet<u64>,
    pub(super) standbys: BTreeSet<u64>,
    pub(super) members: BTreeMap<u64, ConnectionId>,
    pub(super) sessions: BTreeMap<ConnectionId, u64>,
    /// Position and routes sent in the final greeting, until Subscribe.
    pub(super) greeted: BTreeMap<ConnectionId, (u32, datamodel::wire::ClusterConnectivity)>,
    pub(super) streams: BTreeMap<u64, Subscription>,
    pub(super) primary: u64,
    projection: Option<NodeForest>,
    // Initialised at the welcome. Reconnect always gets a fresh scope.
    entities: BTreeMap<u64, EntityScope>,
    tracker: Tracker,
}

fn history(engine: &Engine, scope: &mut EntityScope, id: u64) -> Result<()> {
    for row in engine.history::<Node>(id)? {
        if let Some(value) = row.value {
            scope.record(id, row.metadata.authorship.version.0, value.encoded());
        }
    }
    Ok(())
}

impl Nodes {
    pub(super) fn ready(&self) -> bool {
        self.tracker.ready()
    }

    pub(super) fn take_releases(&mut self) -> Vec<u64> {
        self.tracker.take_releases()
    }

    pub(super) fn connect(&mut self, node: u64, connection: ConnectionId) {
        self.sessions.insert(connection, node);
        if let Some(old) = self.members.insert(node, connection) {
            self.greeted.remove(&old);
            self.sessions.remove(&old);
            self.end(node);
        }
    }

    pub(super) fn disconnect(&mut self, node: u64, connection: ConnectionId) -> bool {
        self.greeted.remove(&connection);
        self.sessions.remove(&connection);
        if self.members.get(&node) != Some(&connection) {
            return false;
        }
        self.members.remove(&node);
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
            .is_some_and(|s| s.requested_entities);
        let mode = self.select(engine, node, entities)?;
        if let Some(scope) = self.entities.get(&node)
            && scope.distributor != Self::distributor(engine, node)
        {
            return Err(Error::Denied);
        }
        Ok(mode)
    }

    pub(super) fn refresh(&mut self, engine: &Engine) {
        let state = &engine.control().expect("a founded cluster").state;
        self.participants = state
            .principals
            .iter()
            .map(|e| &e.value)
            .filter(|p| {
                p.keys.tls_key_fingerprint.is_some() && control::has_participant_role(state, p.id)
            })
            .map(|p| engine.participant_route(p.id))
            .filter(|&r| engine::hosting::standalone(r))
            .collect();
        self.standbys = control::standbys(state)
            .map(|p| engine.participant_route(p.id))
            .collect();
    }

    fn distributor(engine: &Engine, node: u64) -> bool {
        let state = &engine.control().unwrap().state;
        engine
            .member_principal(node)
            .is_some_and(|id| control::is_distributor(state, id))
    }

    fn select(&self, engine: &Engine, node: u64, entities: bool) -> Result<SubscriptionMode> {
        use datamodel::{control::VerificationLevel, protocols::SubscriptionMode::*};
        let state = &engine.control().expect("a founded cluster").state;
        let roles = control::responsibilities(state, engine.member_principal(node));
        if engine::hosting::standalone(node) {
            if !self.participants.contains(&node) || entities {
                return Err(engine::Error::Denied);
            }
            return if roles.leadership == control::Leadership::Standby {
                Ok(Full)
            } else if roles.distributor {
                Ok(Entities)
            } else if roles.custodian {
                Ok(Core)
            } else {
                Err(engine::Error::Denied)
            };
        }
        let member = engine
            .latest_view::<Node>(node)?
            .and_then(|v| v.value)
            .ok_or(engine::Error::Denied)?;
        if roles.leadership == control::Leadership::Standby {
            return Ok(Full);
        }
        if entities && !member.unredacted().worker() {
            return Err(engine::Error::Denied);
        }
        // The local agent shares its host's authenticated engine and vault.
        if entities {
            return Ok(Entities);
        }
        if node == self.primary {
            return Ok(if state.verification.value.leader_projections {
                Projection
            } else {
                Entities
            });
        }
        Ok(match roles.worker_minimum {
            VerificationLevel::Entities => Entities,
            VerificationLevel::Projection => Projection,
        })
    }
    pub(super) fn stream(&mut self, connection: ConnectionId) -> Option<&mut Subscription> {
        let node = self.sessions.get(&connection)?;
        self.streams
            .get_mut(node)
            .filter(|stream| stream.connection == connection)
    }

    pub(super) fn rebase(&self, engine: &Engine, pin: Option<&CheckpointPin>) -> Result<Reply> {
        let sequence = self.decisions.sequence(engine, pin)?;
        Ok(Reply::Rebase(Box::new(sequence)))
    }

    pub(super) fn welcome(
        &mut self,
        engine: &Engine,
        connection: ConnectionId,
        id: RequestId,
        hello: SubscriptionRequest,
    ) -> Result<Reply> {
        let &node = self.sessions.get(&connection).ok_or(Error::Denied)?;
        if self.streams.contains_key(&node) {
            return Err(Error::Request("invalid member greeting"));
        }
        let opening = if engine::hosting::standalone(node) {
            datamodel::wire::WriteStreamOpening {
                node_status_version: 0,
                status_watermarks: vec![],
            }
        } else {
            engine.member_opening(node)?
        };
        let mode = self.select(engine, node, hello.entities)?;
        let at = engine.control().unwrap();
        if hello.delegated {
            if mode != SubscriptionMode::Projection
                || at.state.distributor_assignments.is_empty()
                || self
                    .greeted
                    .get(&connection)
                    .is_none_or(|(seq, _)| *seq != at.control_seq)
            {
                return Err(Error::Denied);
            }
        } else if mode == SubscriptionMode::Projection
            && !at.state.verification.value.leader_projections
        {
            return Err(Error::Denied);
        }
        let through = match mode {
            SubscriptionMode::Core | SubscriptionMode::Entities => match &hello.core_through {
                None => 0,
                Some(c) if self.decisions.head_at(c.block_seq.0) == Some(&c.control_head) => {
                    c.block_seq.0
                }
                Some(_) => return self.rebase(engine, hello.checkpoint.as_ref()),
            },
            SubscriptionMode::Full => match &hello.full_through {
                None => 0,
                Some(c)
                    if c.block_seq > 0
                        && (c.block_seq != self.seq
                            || engine.block_reference().as_ref() == Some(c)) =>
                {
                    c.block_seq
                }
                Some(_) => return self.rebase(engine, hello.checkpoint.as_ref()),
            },
            SubscriptionMode::Projection => self.seq,
        };
        if through > self.seq {
            return self.rebase(engine, hello.checkpoint.as_ref());
        }
        let mut stream = Subscription::new(connection, id, mode, through, self.seq);
        stream.requested_entities = hello.entities;
        stream.delegated = hello.delegated;
        let connectivity = engine.connectivity()?;
        let greeting = self.greeted.remove(&connection);
        if greeting
            .as_ref()
            .is_some_and(|(_, routes)| routes != &connectivity)
        {
            return Err(Error::Request("routes changed during admission, reconnect"));
        }
        stream.routes = connectivity;
        if mode == SubscriptionMode::Projection && !stream.delegated {
            stream.control = Some(match greeting {
                Some((seq, _)) => datamodel::wire::ControlSequence {
                    first: datamodel::control::EntityVersion(
                        seq.checked_add(1).ok_or(Error::Denied)?,
                    ),
                    checkpoint: None,
                    writes: engine.control_sequence(seq)?,
                },
                None => self.decisions.sequence(engine, hello.checkpoint.as_ref())?,
            });
        }
        if mode == SubscriptionMode::Entities {
            let mut scope = EntityScope::default();
            scope.distributor = Self::distributor(engine, node);
            if scope.distributor {
                for id in engine.live(NODE) {
                    match engine.require_member(id) {
                        Ok(()) => history(engine, &mut scope, id)?,
                        Err(Error::Denied) => continue,
                        Err(e) => return Err(e),
                    }
                }
            } else {
                history(engine, &mut scope, node)?;
            }
            self.entities.insert(node, scope);
        }
        self.streams.insert(node, stream);
        Ok(Reply::Welcome(Box::new(
            datamodel::protocols::SubscriptionOpening {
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
        let stream = self
            .streams
            .get_mut(&node)
            .filter(|s| s.connection == connection)?;
        let mode = stream.mode;
        if (mode == SubscriptionMode::Full || stream.delegated)
            && !engine::hosting::standalone(node)
        {
            // A full replica projects locally but still owes route withdrawals.
            self.projection
                .get_or_insert_with(|| NodeForest::build(forest));
        }
        stream.advance(
            tenant,
            self.seq,
            |control| {
                // All live workers participate in route withdrawals, even
                // when they derive their own projections from entities.
                if !engine::hosting::standalone(node) {
                    self.projection
                        .get_or_insert_with(|| NodeForest::build(forest));
                }
                if mode == SubscriptionMode::Entities {
                    let scope = self.entities.get_mut(&node).unwrap();
                    return Data::EntitySnapshot(scope.snapshot(forest, node, self.seq));
                }
                let mut frame = self
                    .projection
                    .as_ref()
                    .unwrap()
                    .snapshot(node, self.seq)
                    .unwrap();
                frame.control = control;
                Data::Projection(frame)
            },
            out,
        )
    }

    pub(super) fn report(&mut self, connection: ConnectionId, progress: NetworkProgress) {
        if !progress.reconciliation_error {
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
    ) -> Result<Vec<(u64, ConnectionId)>> {
        let seq = block.block_seq.0;
        self.seq = seq;
        let drains = &engine.indexes().drains;
        // A timeout or eviction can finish a drain while a report is queued.
        self.tracker.retain(engine);
        let new = drains
            .iter()
            .filter_map(|(&id, d)| (d.block_seq == seq).then_some(id));
        let withdrawing = new.clone().next().is_some();
        let mut publication = if let Some(projection) = &mut self.projection {
            projection.publish(
                forest,
                delta,
                self.streams.iter().filter_map(|(&n, s)| {
                    (s.projecting() || (s.live() && withdrawing && !engine::hosting::standalone(n)))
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
        let decides = block
            .writes
            .first()
            .is_some_and(|e| e.header.operation_id == engine::control::APPLY_CONTROL);
        let decision = decides.then(|| self.decisions.delta(engine)).transpose()?;
        let has_core = block.writes.iter().any(|w| w.touches_core());
        for m in block.writes.iter().flat_map(|w| &w.mutations) {
            if m.header.entity_type != NODE {
                continue;
            }
            let id = m.header.entity_id;
            for (&subscriber, scope) in &mut self.entities {
                if scope.distributor && forest.is_member(id) && !scope.includes(id) {
                    // Newly admitted members need evidence from before admission.
                    history(engine, scope, id)?;
                } else if (subscriber == id || scope.distributor)
                    && let Some(body) = &m.body.payload
                {
                    scope.record(id, m.header.version, body.clone());
                }
            }
        }
        let published = Publication::new(block, bytes);
        let routes = (decides
            || block.writes.iter().flat_map(|w| &w.mutations).any(|m| {
                matches!(
                    m.header.entity_type,
                    NODE | engine::series::SYSTEM_CONFIG | engine::series::PARTICIPANT_CONNECTIVITY
                )
            }))
        .then(|| engine.connectivity())
        .transpose()?;
        let mut slow = vec![];
        for (&node, stream) in &mut self.streams {
            let mut frame = publication.frames.remove(&node);
            if stream.mode == SubscriptionMode::Projection
                && let Some(f) = &mut frame
            {
                f.control = decision.clone();
            }
            let entities = || {
                // Only core can change this scope. Reported-only blocks
                // still advance every member's cursor with an empty delta.
                if !has_core {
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
            if !stream.published(&published, frame, entities, out)
                || routes
                    .as_ref()
                    .is_some_and(|r| !stream.update_routes(r, out))
            {
                slow.push((node, stream.connection));
            }
        }
        Ok(slow)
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
        nodes.report(b, progress(110, false));
        nodes.report(a, progress(110, true));
        nodes.report(a, progress(99, false));
        assert!(!nodes.ready());
        nodes.report(a, progress(100, false));
        assert_eq!(nodes.take_releases(), [42]);
        nodes.connect(1, next);
        assert_eq!(nodes.take_releases(), [43]);
        nodes.streams.insert(
            1,
            Subscription::new(next, RequestId(3), SubscriptionMode::Projection, 0, 0),
        );
        nodes.tracker.start(44, 108, BTreeSet::from([next, b]));
        assert!(!nodes.disconnect(1, a));
        nodes.report(a, progress(110, false));
        assert!(nodes.disconnect(2, b));
        assert!(!nodes.ready());
        assert!(nodes.disconnect(1, next));
        assert_eq!(nodes.take_releases(), [44]);
    }
}
