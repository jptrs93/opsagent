//! Node observations are primary-authored. Connections and clocks are supplied
//! by the embedding runtime, including connection loss on primary restart.
use crate::operations::system;
use crate::{Engine, Entity, Result, WriteContext, series::*};
use datamodel::entities::{core::*, reported::*};
use std::collections::BTreeSet;

impl Engine {
    pub fn node_connected(&mut self, now: i64, id: u64, address: String) -> Result<()> {
        self.write(now, |w| {
            w.observe_member(id, |s| {
                s.unredacted.is_connected = true;
                s.unredacted.last_connected_at = Some(now);
                s.redacted.remote_address = address;
            })
        })
    }

    pub fn node_requested(&mut self, now: i64, id: u64, address: String) -> Result<()> {
        self.write(now, |w| {
            w.observe(id, |s| s.redacted.remote_address = address)
        })
    }

    pub fn node_disconnected(&mut self, now: i64, id: u64) -> Result<()> {
        self.write(now, |w| {
            w.observe_member(id, |s| s.unredacted.is_connected = false)
        })
    }

    /// Clear the restored node's observations without evicting it.
    pub fn invalidate_node_runtime(&mut self, now: i64, id: u64) -> Result<()> {
        self.write(now, |w| {
            let mut deployments = BTreeSet::new();
            w.close_observations(id, false, &mut deployments)?;
            w.reconcile(deployments, BTreeSet::new())
        })
    }
}

fn observation(node_id: u64, now: i64) -> NodeObservedStatus {
    NodeObservedStatus::from(datamodel::entities::reported::LogicalNodeObservedStatus {
        node_id,
        updated_at: now,
        is_connected: false,
        last_connected_at: None,
        remote_address: String::new(),
    })
}

impl WriteContext<'_> {
    pub(crate) fn disconnect_previous_sessions(&mut self) -> Result<()> {
        let connected = self.engine.certificates.connected.clone();
        for id in connected {
            self.observe(id, |s| s.unredacted.is_connected = false)?;
        }
        Ok(())
    }

    // A queued connection notice may follow eviction in this same block.
    fn observe_member(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut NodeObservedStatus),
    ) -> Result<()> {
        if self
            .view()
            .latest_view::<Node>(id)?
            .is_some_and(|n| crate::resources::member_status(n.unredacted().status()).is_ok())
        {
            self.observe(id, update)?;
        }
        Ok(())
    }

    fn observe(&mut self, id: u64, update: impl FnOnce(&mut NodeObservedStatus)) -> Result<()> {
        let mut status = match self.view().latest::<NodeObservedStatus>(id)? {
            Some(mut previous) => {
                previous.unredacted.updated_at = self
                    .now
                    .max(previous.unredacted.updated_at.saturating_add(1));
                previous
            }
            None => observation(id, self.now),
        };
        let was_connected = status.unredacted.is_connected;
        update(&mut status);
        let connected = status.unredacted.is_connected;
        let delta = self.prepare_changes([self.put(status)?])?;
        self.apply(self.leader_header(system::OBSERVE_NODE), None, delta)?;
        if was_connected != connected {
            self.connection_changed(id, connected)?;
        }
        Ok(())
    }

    pub(crate) fn evict_node(&mut self, id: u64, deployments: &mut BTreeSet<u64>) -> Result<()> {
        self.close_observations(id, true, deployments)
    }

    fn close_observations(
        &mut self,
        id: u64,
        evicted: bool,
        deployments: &mut BTreeSet<u64>,
    ) -> Result<()> {
        let mut changes = Vec::new();
        let mut closing = observation(id, self.now);
        let previous = self.view().latest_view::<NodeObservedStatus>(id)?;
        if let Some(old) = &previous {
            closing.unredacted.updated_at = self
                .now
                .max(old.unredacted().updated_at().saturating_add(1));
        }
        changes.push(self.put(closing)?);
        let refs: BTreeSet<_> = self.view().referring_to(NODE, id).collect();
        for (series, subject) in refs {
            match series {
                INSTANCE => {
                    let instance = self.view().require_view::<Instance>(subject)?;
                    if instance.state() == InstanceTarget::Finalized {
                        continue;
                    }
                    let status = self.view().latest_view::<InstanceStatus>(subject)?;
                    if evicted || status.is_some() {
                        deployments.insert(instance.deployment().deployment_id());
                    }
                    if let Some(old) = status {
                        changes.push(
                            self.put(InstanceStatus::from(
                                datamodel::entities::reported::LogicalInstanceStatus {
                                    instance_id: subject,
                                    updated_at: self
                                        .now
                                        .max(old.unredacted().updated_at().saturating_add(1)),
                                    runner: None,
                                    preparer: None,
                                },
                            ))?,
                        );
                    }
                }
                LOG_CHUNK | NODE_METRICS | DEPLOYMENT_METRICS if evicted => {
                    let mut entity: Entity = match series {
                        LOG_CHUNK => self.view().require::<LogChunk>(subject)?.into(),
                        NODE_METRICS => self.view().require::<NodeMetricsChunk>(subject)?.into(),
                        _ => self
                            .view()
                            .require::<DeploymentMetricsChunk>(subject)?
                            .into(),
                    };
                    let location = match &mut entity {
                        Entity::LogChunk(c) => &mut c.redacted.location,
                        Entity::NodeMetricsChunk(c) => &mut c.redacted.location,
                        Entity::DeploymentMetricsChunk(c) => &mut c.redacted.location,
                        _ => unreachable!(),
                    };
                    if location.archive.is_none() {
                        changes.push(self.delete(entity.entity_type(), subject)?);
                    } else if location.local {
                        location.local = false;
                        changes.push(self.put(entity)?);
                    }
                }
                _ => {}
            }
        }
        let delta = self.prepare_changes(changes)?;
        self.apply(self.leader_header(system::OBSERVE_NODE), None, delta)?;
        if evicted || previous.is_some_and(|s| s.unredacted().is_connected()) {
            self.connection_changed(id, false)?;
        }
        Ok(())
    }
}

impl WriteContext<'_> {
    pub(crate) fn node_invite_used(&mut self, mut invite: NodeInvite) -> Result<()> {
        invite.unredacted.uses += 1;
        let delta = self.prepare_changes([self.put(invite)?])?;
        self.apply(self.leader_header(system::CONSUME_NODE_INVITE), None, delta)?;
        Ok(())
    }
}
