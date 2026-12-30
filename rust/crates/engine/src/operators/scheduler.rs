//! The primary reconciles each accepted operation before the next one can
//! observe the block. Replay consumes the recorded decisions directly.
use crate::operations::system;
use crate::{
    Engine, Error, Mutation, Result, WriteContext, deployments::scheduled_node, series::INSTANCE,
};
use datamodel::{
    entities::{
        core::*,
        reported::{InstanceStatus, RunningStatus},
    },
    materialised::Acceptance,
    views::{
        core::ContainerSpecUpgradeStrategyView,
        unredacted::{ContainerSpecView, NodeView},
    },
};
use std::collections::BTreeSet;

pub(crate) mod resources;

const DRAIN_TIMEOUT_MS: i64 = 30_000;

#[derive(Debug)]
pub(crate) struct Scheduler {
    pub(crate) leader: u64,
    pub(crate) epoch: u64,
    pub(crate) boot_seq: u64,
    pub(crate) released: BTreeSet<u64>,
}

impl Scheduler {
    fn deadline(&self, id: u64, drain: &Acceptance) -> i64 {
        // No projection session survives a primary restart.
        if drain.block_seq <= self.boot_seq || self.released.contains(&id) {
            i64::MIN
        } else {
            drain.time.saturating_add(DRAIN_TIMEOUT_MS)
        }
    }

    // Staging excludes completed drains. The committed index excludes
    // instances that entered draining in the still unpublished block.
    fn deadlines<'a>(&'a self, engine: &'a Engine) -> impl Iterator<Item = (u64, i64)> + 'a {
        let indexes = engine.indexes();
        indexes
            .laws
            .deployments
            .draining()
            .filter_map(|(deployment, id)| {
                let drain = indexes.drains.get(&id)?;
                Some((deployment, self.deadline(id, drain)))
            })
    }

    pub(crate) fn next_wakeup(&self, engine: &Engine) -> Option<i64> {
        self.deadlines(engine).map(|(_, at)| at).min()
    }

    fn drain_complete(&self, id: u64, drain: &Acceptance, seq: u64, now: i64) -> bool {
        drain.block_seq < seq && self.deadline(id, drain) <= now
    }
}

impl Engine {
    /// Enter the live writer role after log catch-up. Times are Unix milliseconds.
    pub fn start_primary(&mut self, node_id: u64, epoch: u64, time: i64) -> Result<()> {
        assert!(
            !self.has_pending_writes(),
            "start the primary between blocks"
        );
        if let Some(control) = self.control()
            && (self.participant_route(::control::leader(&control.state).id) != node_id
                || u64::from(::control::leadership_epoch(&control.state)) != epoch)
        {
            return Err(Error::Denied);
        }
        if self.head().is_some_and(|h| epoch < h.epoch) {
            return Err(Error::Chain("epoch went backwards"));
        }
        let boot_seq = self.head().map_or(0, |h| h.block_seq.0);
        self.scheduler = Some(Scheduler {
            leader: node_id,
            epoch,
            boot_seq,
            released: BTreeSet::new(),
        });
        self.recheck = Some(time);
        self.write(time, |_| Ok(()))
    }
}

impl WriteContext<'_> {
    /// Startup also visits deleted deployments with surviving instances.
    pub(crate) fn schedule_all(&mut self) -> Result<()> {
        let view = self.view();
        let index = &view.laws().deployments;
        let ids = self
            .live_ids(crate::series::DEPLOYMENT)
            .chain(index.pins().map(|(id, _, _)| id))
            .collect();
        self.reconcile(ids, BTreeSet::new())
    }

    pub(crate) fn sweep_draining(&mut self) -> Result<()> {
        let ids = self
            .engine
            .scheduler
            .as_ref()
            .unwrap()
            .deadlines(self.engine)
            .filter_map(|(deployment, at)| (at <= self.now).then_some(deployment))
            .collect();
        self.reconcile(ids, BTreeSet::new())
    }

    // Deployment writes and instance observations have the same effect:
    // reconcile the latest desired version and all its non-final instances.
    pub(crate) fn reconcile(&mut self, ids: BTreeSet<u64>, nodes: BTreeSet<u64>) -> Result<()> {
        if ids.is_empty() && nodes.is_empty() {
            return Ok(());
        }
        let header = self.leader_header(system::SCHEDULE_INSTANCES);
        self.begin_schedule(header);
        let mut pass = Pass {
            block: self,
            freed: nodes,
        };
        if let Err(e) = pass.run(ids) {
            // The triggering operation was already accepted. Publishing a
            // partial reconciliation would make the next operation invalid.
            pass.block.abort_on_error = true;
            return Err(e);
        }
        pass.block.finish_schedule();
        Ok(())
    }
}

struct Pass<'a, 'engine> {
    block: &'a mut WriteContext<'engine>,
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
            // Freed capacity can admit a dynamic deployment waiting on
            // another worker or blocked by an existing listener.
            ids.extend(self.block.view().laws().deployments.dynamic());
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
                .latest_view::<InstanceStatus>(id)?
                .and_then(|s| s.unredacted().runner().map(|r| r.status()));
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
            .ok_or(Error::Exhausted("instance version exhausted"))?;
        self.block.schedule_instance(Mutation::Update {
            entity: entry.instance.clone().into(),
            version: entry.version,
        })
    }

    fn finalize(&mut self, entry: &mut Placement, ending: InstanceEnding) -> Result<()> {
        if entry.instance.state != InstanceTarget::Pending {
            self.freed.insert(entry.instance.node_id);
        }
        entry.instance.ending = Some(ending);
        self.update(entry, InstanceTarget::Finalized, None)
    }

    // Prefer the current placement, then the first eligible worker with
    // capacity in ID order. A full worker can still hold a Pending request.
    fn dynamic_host(
        &self,
        d: &datamodel::views::unredacted::DeploymentView<&[u8]>,
        entries: &[Placement],
        version: PositiveU32,
    ) -> Result<Option<u64>> {
        let view = self.block.view();
        let spec = d.spec().as_container();
        let mut pending = None;
        let preferred = entries
            .iter()
            .filter(|e| crate::resources::wants_running(e.instance.state))
            .map(|e| e.instance.node_id);
        for id in preferred.chain(self.block.live_ids(crate::series::NODE)) {
            let member = view.require_view::<Node>(id)?;
            let host = member.unredacted();
            if host.status() != NodeLifecycleStatus::MemberActive
                || !view.can_host(id, d)?
                || !view.listener_available(id, d)?
            {
                continue;
            }
            if entries.iter().any(|e| {
                e.instance.node_id == id
                    && e.instance.deployment.version == version
                    && crate::resources::wants_running(e.instance.state)
            }) || resources::shortage(self.block, &host, &spec)?.is_none()
            {
                return Ok(Some(id));
            }
            pending.get_or_insert(id);
        }
        Ok(pending)
    }

    fn reconcile_deployment(&mut self, id: u64) -> Result<()> {
        use InstanceTarget::*;
        let current = self.block.latest_view::<Deployment>(id)?.unwrap();
        let version = current.metadata.authorship.version;
        let mut entries = self.placements(id)?;
        // Eviction applies to the affected instance only. Other replica
        // incarnations may already have moved to another worker.
        for entry in &mut entries {
            let node = self
                .block
                .view()
                .require_view::<Node>(entry.instance.node_id)?;
            if node.unredacted().status() == NodeLifecycleStatus::MemberEvicted {
                let ending = if entry.instance.state == Pending {
                    InstanceEnding::NeverPlaced
                } else {
                    InstanceEnding::NodeEvicted
                };
                self.finalize(entry, ending)?;
            }
        }
        entries.retain(|e| e.instance.state != Finalized);
        let public = current.value.as_ref().map(|d| d.unredacted());
        let desired = public
            .as_ref()
            .filter(|d| d.scheduling().running())
            .map(|d| d.spec().as_container());
        let mut selected = None;
        let mut available = false;
        if let (Some(d), Some(spec)) = (&public, &desired) {
            let source = self
                .block
                .view()
                .latest::<Source>(spec.source_ref().source_id())?;
            available = source.is_some_and(|s| crate::sources::available(&s, d.space_id()));
            selected = match scheduled_node(&d.scheduling()) {
                Some(id) => Some(id),
                None => self.dynamic_host(d, &entries, version)?,
            };
        }
        let node = selected
            .map(|n| self.block.view().require_view::<Node>(n))
            .transpose()?;
        let recreate = desired.as_ref().is_some_and(|c| {
            matches!(
                c.upgrade_strategy(),
                ContainerSpecUpgradeStrategyView::Recreate(_)
            )
        });
        loop {
            let before = self.block.schedule_len();
            for entry in &mut entries {
                let i = &entry.instance;
                let obsolete = i.instance_ordinal == 0 && i.deployment.version != version;
                if i.state == Pending {
                    if desired.is_none() || obsolete || selected != Some(i.node_id) {
                        self.finalize(entry, InstanceEnding::NeverPlaced)?;
                    }
                    continue;
                }
                let displaced = selected != Some(i.node_id) && !obsolete;
                let retire = desired.is_none()
                    || displaced
                    || obsolete && (recreate || i.state == RunStandby);
                let scheduler = self.block.engine.scheduler.as_ref().unwrap();
                let drained = i.state == RunDraining
                    && scheduler.drain_complete(
                        i.id,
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
            let (Some(spec), Some(node)) = (&desired, &node) else {
                break;
            };
            if !available {
                break;
            }
            let host = node.unredacted();
            let pin = DeploymentRef {
                deployment_id: id,
                version,
            };
            self.place(spec, &host, pin, recreate, &mut entries)?;
            if self.block.schedule_len() == before {
                break;
            }
            entries = self.placements(id)?;
        }
        Ok(())
    }

    fn place(
        &mut self,
        spec: &ContainerSpecView<&[u8]>,
        host: &NodeView<&[u8]>,
        pin: DeploymentRef,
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
            if i.deployment.version == pin.version && !matches!(i.state, Terminate | Finalized) {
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
        let pending = resources::shortage(self.block, host, spec)?;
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
                node_id: host.id(),
                instance_ordinal: 0,
                deployment: pin,
                state: target,
                pending_resource: pending,
                ending: None,
            };
            self.block
                .schedule_instance(Mutation::Create(instance.into()))?;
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
