//! Node observations are primary-authored. Connections and clocks are supplied
//! by the embedding runtime, including connection loss on primary restart.
use crate::{Engine, Entity, EntityType, Mutation, OpenBlock, Result, series::*};
use datamodel::entities::{core::*, reported::*};
use std::collections::BTreeSet;

impl Engine {
    pub fn node_connected(&mut self, now: i64, id: u64, address: String) -> Result<()> {
        self.write(now, |w| {
            w.observe(id, |s| {
                s.is_connected = true;
                s.last_connected_at = Some(now);
                s.remote_address = address;
            })
        })
    }

    pub fn node_requested(&mut self, now: i64, id: u64, address: String) -> Result<()> {
        self.write(now, |w| w.observe(id, |s| s.remote_address = address))
    }

    pub fn node_disconnected(&mut self, now: i64, id: u64) -> Result<()> {
        self.write(now, |w| {
            w.observe(id, |s| s.is_connected = false)?;
            w.forget_node(id)
        })
    }

    /// Clear the restored node's observations without evicting it.
    pub fn invalidate_node_runtime(&mut self, now: i64, id: u64) -> Result<()> {
        self.write(now, |w| {
            let changes = w.close_observations(id, false)?;
            w.operate(w.primary_header(), |_| Ok(changes))?;
            w.forget_node(id)
        })
    }
}

fn observation(node_id: u64, now: i64) -> NodeObservedStatus {
    NodeObservedStatus {
        node_id,
        updated_at: now,
        is_connected: false,
        last_connected_at: None,
        remote_address: String::new(),
    }
}

impl OpenBlock<'_> {
    pub(crate) fn disconnect_previous_sessions(&mut self) -> Result<()> {
        let connected = self.engine.certificates.connected.clone();
        for id in connected {
            self.observe(id, |s| s.is_connected = false)?;
        }
        Ok(())
    }

    fn observe(&mut self, id: u64, update: impl FnOnce(&mut NodeObservedStatus)) -> Result<()> {
        let mut status = match self.view().latest::<NodeObservedStatus>(id)? {
            Some(mut previous) => {
                previous.updated_at = self.now.max(previous.updated_at.saturating_add(1));
                previous
            }
            None => observation(id, self.now),
        };
        update(&mut status);
        let change = self.put(status)?;
        self.operate(self.primary_header(), |_| Ok(vec![change]))?;
        Ok(())
    }

    fn close_observations(&self, id: u64, evicted: bool) -> Result<Vec<Mutation>> {
        let mut changes = Vec::new();
        let mut closing = observation(id, self.now);
        if let Some(old) = self.view().latest::<NodeObservedStatus>(id)? {
            closing.updated_at = self.now.max(old.updated_at.saturating_add(1));
        }
        changes.push(self.put(closing)?);
        let refs: BTreeSet<_> = self.view().referring_to(NODE, id).collect();
        for (series, subject) in refs {
            match series {
                INSTANCE => {
                    let instance = self.view().require::<Instance>(subject)?;
                    if instance.state != InstanceTarget::Finalized
                        && let Some(old) = self.view().latest::<InstanceStatus>(subject)?
                    {
                        changes.push(self.put(InstanceStatus {
                            instance_id: subject,
                            updated_at: self.now.max(old.updated_at.saturating_add(1)),
                            runner: None,
                            preparer: None,
                        })?);
                    }
                }
                SECRET_KEYSLOT if evicted => {
                    changes.push(self.delete(EntityType::SecretKeyslot, subject)?)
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
                        Entity::LogChunk(c) => &mut c.location,
                        Entity::NodeMetricsChunk(c) => &mut c.location,
                        Entity::DeploymentMetricsChunk(c) => &mut c.location,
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
        Ok(changes)
    }

    pub(crate) fn evict_node(&mut self, id: u64) -> Result<()> {
        self.apply_primary(self.close_observations(id, true)?)?;
        self.connection_changed(id, false)?;
        self.forget_node(id)
    }
}
