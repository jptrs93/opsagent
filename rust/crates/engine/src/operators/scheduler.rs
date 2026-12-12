//! The primary reconciles each accepted operation before the next one can
//! observe the block. Replay consumes the recorded decisions directly.
use crate::{Engine, Error, Mutation, OpenBlock, Result, deployments::node, series::INSTANCE};
use datamodel::{
    block::WriteEvent,
    entities::{
        core::*,
        reported::{InstanceStatus, RunningStatus},
    },
    materialised::Acceptance,
};
use std::collections::{BTreeMap, BTreeSet};

mod resources;

const DRAIN_TIMEOUT_MS: i64 = 30_000;

#[derive(Debug)]
pub(crate) struct Scheduler {
    pub(crate) primary: u64,
    pub(crate) epoch: u64,
    pub(crate) boot_seq: u64,
    boot_time: i64,
    routes_through: u64,
    route_changed: BTreeMap<u64, u64>,
    applied: BTreeMap<u64, u64>,
}

impl Scheduler {
    fn deadline(&self, drain: &Acceptance) -> i64 {
        if drain.block_seq <= self.boot_seq {
            return self.boot_time.saturating_add(DRAIN_TIMEOUT_MS);
        }
        let applied = self.routes_through >= drain.block_seq
            && self.route_changed.iter().all(|(node, &at)| {
                at < drain.block_seq || self.applied.get(node).is_none_or(|&applied| applied >= at)
            });
        if applied {
            drain.time
        } else {
            drain.time.saturating_add(DRAIN_TIMEOUT_MS)
        }
    }

    pub(crate) fn next_wakeup(&self, engine: &Engine) -> Option<i64> {
        let indexes = engine.indexes();
        if indexes.drains.is_empty() {
            return None;
        }
        // A drain created in the pending block cannot complete until published.
        indexes
            .laws
            .deployments
            .draining_instances()
            .filter_map(|id| indexes.drains.get(&id))
            .map(|drain| self.deadline(drain))
            .min()
    }

    fn drain_complete(&self, drain: &Acceptance, seq: u64, now: i64) -> bool {
        drain.block_seq < seq && self.deadline(drain) <= now
    }
}

impl Engine {
    /// Enter the live writer role after log catch-up. Times are Unix milliseconds.
    pub fn start_primary(&mut self, node_id: u64, epoch: u64, time: i64) -> Result<()> {
        if self.has_pending_writes() {
            return Err(Error::Invalid("cannot change primary during a block"));
        }
        if self.head().is_some_and(|h| epoch < h.epoch) {
            return Err(Error::Chain("epoch went backwards"));
        }
        let boot_seq = self.head().map_or(0, |h| h.block_seq.0);
        self.scheduler = Some(Scheduler {
            primary: node_id,
            epoch,
            boot_seq,
            boot_time: time,
            routes_through: boot_seq,
            route_changed: BTreeMap::new(),
            applied: BTreeMap::new(),
        });
        self.recheck = Some(time);
        self.write(time, |_| Ok(()))
    }

    /// Report the projection of the committed head, including blocks with
    /// no route changes. Read next_wakeup again after publishing.
    pub fn routes_published(&mut self, changed: &[u64], removed: &[u64]) {
        let seq = self.head().unwrap().block_seq.0;
        let scheduler = self.scheduler.as_mut().unwrap();
        for &id in changed {
            scheduler.route_changed.insert(id, seq);
        }
        for id in removed {
            scheduler.route_changed.remove(id);
            scheduler.applied.remove(id);
        }
        scheduler.routes_through = seq;
    }
}

impl OpenBlock<'_> {
    /// Startup also visits deleted deployments with surviving instances.
    pub fn schedule_all(&mut self) -> Result<()> {
        let view = self.view();
        let index = &view.laws().deployments;
        let ids = index
            .placements()
            .map(|(_, _, id)| id)
            .chain(index.pins().map(|(id, _, _)| id))
            .collect();
        self.reconcile(ids, BTreeSet::new())
    }

    /// Called after publication and on the primary's drain timer.
    pub fn sweep_draining(&mut self) -> Result<()> {
        let ids = self
            .view()
            .laws()
            .deployments
            .draining_deployments()
            .collect();
        self.reconcile(ids, BTreeSet::new())
    }

    /// Session progress survives a discarded block. No event is written
    /// unless the new progress lets an instance leave draining.
    pub fn record_applied(&mut self, node: u64, seq: u64) -> Result<()> {
        let scheduler = self.engine.scheduler.as_mut().unwrap();
        if scheduler.applied.get(&node).is_some_and(|&old| old >= seq) {
            return Ok(());
        }
        scheduler.applied.insert(node, seq);
        self.sweep_draining()
    }

    pub fn forget_node(&mut self, node: u64) -> Result<()> {
        let scheduler = self.engine.scheduler.as_mut().unwrap();
        if scheduler.applied.remove(&node).is_some() {
            self.sweep_draining()?;
        }
        Ok(())
    }

    // Deployment writes and instance observations have the same effect:
    // reconcile the latest desired version and all its non-final instances.
    pub(crate) fn reconcile(&mut self, ids: BTreeSet<u64>, nodes: BTreeSet<u64>) -> Result<()> {
        if ids.is_empty() && nodes.is_empty() {
            return Ok(());
        }
        let header = self.primary_header();
        let mut pass = Pass {
            block: self,
            event: WriteEvent {
                header,
                signature: None,
                mutations: vec![],
            },
            freed: nodes,
        };
        if let Err(e) = pass.run(ids) {
            // The triggering operation was already accepted. Publishing a
            // partial reconciliation would make the next operation invalid.
            pass.block.aborted = true;
            return Err(e);
        }
        pass.block.finish_schedule(pass.event);
        Ok(())
    }
}

struct Pass<'a, 'engine> {
    block: &'a mut OpenBlock<'engine>,
    event: WriteEvent,
    freed: BTreeSet<u64>,
}

struct Placement {
    instance: Instance,
    version: u32,
    accepted: Acceptance,
    runner: Option<RunningStatus>,
}

impl Placement {
    fn stopped(&self) -> bool {
        matches!(
            self.runner,
            Some(RunningStatus::Stopped | RunningStatus::NoDeployment)
        )
    }
}

impl Pass<'_, '_> {
    fn run(&mut self, mut ids: BTreeSet<u64>) -> Result<()> {
        loop {
            for &id in &ids {
                self.reconcile_deployment(id)?;
            }
            if self.freed.is_empty() {
                return Ok(());
            }
            ids.clear();
            for &node in &self.freed {
                ids.extend(self.block.view().laws().deployments.pending_on(node));
            }
            self.freed.clear();
        }
    }

    fn placements(&self, deployment: u64) -> Result<Vec<Placement>> {
        let mut entries = Vec::new();
        let view = self.block.view();
        for id in view.laws().deployments.active_instances(deployment) {
            let v = self.block.latest::<Instance>(id)?.unwrap();
            let runner = view
                .latest::<InstanceStatus>(id)?
                .and_then(|s| s.runner)
                .map(|r| r.status);
            entries.push(Placement {
                instance: v.value.unwrap(),
                version: v.metadata.authorship.version.0,
                accepted: v.metadata.acceptance,
                runner,
            });
        }
        entries.sort_unstable_by_key(|p| p.instance.id);
        Ok(entries)
    }

    fn update(
        &mut self,
        entry: &mut Placement,
        target: InstanceTarget,
        pending: Option<PendingResource>,
    ) -> Result<()> {
        entry.instance.state = target;
        entry.instance.pending_resource = pending;
        entry.version = entry
            .version
            .checked_add(1)
            .ok_or(Error::Invalid("instance version exhausted"))?;
        self.block.schedule_instance(
            &mut self.event,
            Mutation::Update {
                entity: entry.instance.clone().into(),
                version: entry.version,
            },
        )
    }

    fn finalize(&mut self, entry: &mut Placement, ending: InstanceEnding) -> Result<()> {
        if entry.instance.state != InstanceTarget::Pending {
            self.freed.insert(entry.instance.node_id);
        }
        entry.instance.ending = Some(ending);
        self.update(entry, InstanceTarget::Finalized, None)
    }

    fn reconcile_deployment(&mut self, id: u64) -> Result<()> {
        use InstanceTarget::*;
        let current = self.block.latest::<Deployment>(id)?.unwrap();
        let version = current.metadata.authorship.version;
        let mut entries = self.placements(id)?;
        // Placement is immutable. After a delete, the surviving instances
        // still identify the node whose reservations they hold.
        let host_id = match &current.value {
            Some(d) => node(d),
            None if entries.is_empty() => return self.block.clear_routes(id),
            None => entries[0].instance.node_id,
        };
        let host = self.block.view().require::<Node>(host_id)?;
        if host.status == NodeLifecycleStatus::MemberEvicted {
            for entry in &mut entries {
                let ending = if entry.instance.state == Pending {
                    InstanceEnding::NeverPlaced
                } else {
                    InstanceEnding::NodeEvicted
                };
                self.finalize(entry, ending)?;
            }
            return self.block.clear_routes(id);
        }
        let desired = current.value.as_ref().filter(|d| d.scheduling.running);
        let recreate = desired.as_ref().is_some_and(|d| {
            let DeploymentSpecWorkload::ContainerSpec(c) = &d.spec.workload;
            c.upgrade_strategy == ContainerUpgradeStrategy::Recreate
        });
        loop {
            let before = self.event.mutations.len();
            for entry in &mut entries {
                let i = &entry.instance;
                let obsolete = i.instance_ordinal == 0 && i.deployment.version != version;
                if i.state == Pending {
                    if desired.is_none() || obsolete {
                        self.finalize(entry, InstanceEnding::NeverPlaced)?;
                    }
                    continue;
                }
                let retire = desired.is_none() || obsolete && (recreate || i.state == RunStandby);
                let scheduler = self.block.engine.scheduler.as_ref().unwrap();
                let drained = i.state == RunDraining
                    && scheduler.drain_complete(
                        &entry.accepted,
                        self.block.block_seq(),
                        self.block.now,
                    );
                if (retire || drained) && i.state != Terminate {
                    self.update(entry, Terminate, None)?;
                }
                if entry.instance.state == Terminate && entry.stopped() {
                    self.finalize(entry, InstanceEnding::Confirmed)?;
                }
            }
            let Some(d) = desired else { break };
            self.place(d, &host, version, recreate, &mut entries)?;
            if self.event.mutations.len() == before {
                break;
            }
            entries = self.placements(id)?;
        }
        let pins = entries.iter()
            .filter(|p| !matches!(p.instance.state, Pending | Finalized))
            .map(|p| p.instance.deployment.version)
            .collect();
        self.block.refresh_routes(id, current.value.as_ref(), version, &host, pins)
    }

    fn place(
        &mut self,
        d: &Deployment,
        host: &Node,
        version: PositiveU32,
        recreate: bool,
        entries: &mut [Placement],
    ) -> Result<()> {
        use InstanceTarget::*;
        let mut exact = None;
        let mut serving = false;
        let mut blocked = false;
        for (pos, entry) in entries.iter().enumerate() {
            let i = &entry.instance;
            if i.instance_ordinal != 0 {
                continue;
            }
            serving |= i.state == RunServing;
            blocked |= recreate && i.state == Terminate;
            if i.deployment.version == version && !matches!(i.state, Terminate | Finalized) {
                exact = Some(pos);
            }
        }
        if let Some(pos) = exact
            && entries[pos].instance.state != Pending
        {
            return self.promote(entries, pos);
        }
        if blocked {
            return Ok(());
        }
        let pending = resources::shortage(self.block, host, d)?;
        let target = if pending.is_some() {
            Pending
        } else if serving {
            RunStandby
        } else {
            RunServing
        };
        if let Some(pos) = exact {
            let entry = &mut entries[pos];
            if entry.instance.pending_resource != pending {
                self.update(entry, target, pending)?;
            }
        } else {
            let instance = Instance {
                id: self.block.next_id(INSTANCE),
                node_id: host.id,
                instance_ordinal: 0,
                deployment: DeploymentRef {
                    deployment_id: d.id,
                    version,
                },
                state: target,
                pending_resource: pending,
                ending: None,
            };
            self.block
                .schedule_instance(&mut self.event, Mutation::Create(instance.into()))?;
        }

        Ok(())
    }

    fn promote(&mut self, entries: &mut [Placement], pos: usize) -> Result<()> {
        use InstanceTarget::*;
        let (older, rest) = entries.split_at_mut(pos);
        let current = &mut rest[0];
        if current.instance.state != RunStandby {
            return Ok(());
        }
        let serving = older
            .iter_mut()
            .find(|p| p.instance.instance_ordinal == 0 && p.instance.state == RunServing);
        let ready = current.runner == Some(RunningStatus::Running);
        if ready || serving.as_ref().is_some_and(|p| p.stopped()) {
            if let Some(old) = serving {
                self.update(old, RunDraining, None)?;
            }
            self.update(current, RunServing, None)?;
        }
        Ok(())
    }
}
