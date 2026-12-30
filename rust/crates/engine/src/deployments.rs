use crate::{Error, law};
use crate::{
    Result,
    series::*,
    staging::{Staged, Staging},
};
use datamodel::entities::core::*;
use datamodel::views::{
    core::{DeploymentView, InstanceView},
    unredacted as visible,
};
use std::collections::{BTreeSet, HashMap};

/// A dedicated node is fixed at creation. A dynamic node belongs to an instance.
pub(crate) fn node(d: &visible::DeploymentView<&[u8]>) -> Option<u64> {
    scheduled_node(&d.scheduling())
}

pub(crate) fn scheduled_node(
    scheduling: &datamodel::views::core::SchedulingView<&[u8]>,
) -> Option<u64> {
    use datamodel::views::core::SchedulingPlacementView;
    match scheduling.placement() {
        SchedulingPlacementView::DedicatedNodesScheduling(p) => p.nodes().next(),
        SchedulingPlacementView::DynamicScheduling(_) => None,
    }
}

pub fn pins(
    deps: datamodel::views::core::DeploymentDependenciesView<&[u8]>,
    mut add: impl FnMut(u32, u64, PositiveU32),
) {
    for s in deps.secrets() {
        add(SECRET, s.secret_id(), s.version());
    }
    for p in deps.plain_values() {
        add(PLAIN_VALUE, p.plain_value_id(), p.version());
    }
    for a in deps.assets() {
        add(ASSET, a.asset_id(), a.version());
    }
}

type NameKey = (SpaceNumber, String);
type Forward = (u64, PortForwardProtocol, Port);
type Placement = (u64, SpaceNumber, u64);
type Pin = (u64, PositiveU32, u64);
type Reservation = (u64, u64, PositiveU32, u64); // node, deployment, version, instance
type Pending = (u64, u64, u64); // node, deployment, instance

#[derive(Debug, Default, Eq, PartialEq)]
pub struct DeploymentNames {
    pub committed: HashMap<NameKey, u64>,
    staged: Staged<(NameKey, Option<u64>)>,
}

impl DeploymentNames {
    fn stage_mutation(&mut self, d: &visible::DeploymentView<&[u8]>, add: bool) {
        self.staged.entries.push((
            (
                d.space_id(),
                DeploymentName(d.name().to_owned()).dns_label(),
            ),
            add.then_some(d.id()),
        ));
    }

    pub fn owner(&self, space: SpaceNumber, name: &DeploymentName) -> Option<u64> {
        let key = (space, name.dns_label());
        self.staged.get(&key, || self.committed.get(&key).copied())
    }

    pub(crate) fn check_unique(&self) -> Result<()> {
        self.staged.check_unique(
            |k| self.committed.get(k).copied(),
            |_, _, _| Error::Law(&law::DEPLOYMENT_DEPLOYMENT_IDENTITY),
        )
    }
    fn apply(&mut self) {
        self.staged.apply_map(&mut self.committed);
    }
}

/// Deployment identity, scheduling, and the listeners a placement claims.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct Deployments {
    pub names: DeploymentNames,
    pub volumes: HashMap<u64, u64>,
    pub placements: BTreeSet<Placement>,
    pub forwards: HashMap<Forward, u64>,
    pub serving: HashMap<(u64, u32), u64>,
    pub pins: BTreeSet<Pin>,
    pub placed: BTreeSet<Reservation>,
    pub pending: BTreeSet<Pending>,
    pub draining: BTreeSet<(u64, u64)>,
    dynamic: BTreeSet<u64>,
    dynamic_changes: Staged<(u64, bool)>,
    serving_hosts: BTreeSet<(u64, u64, u64)>,
    serving_host_changes: Staged<((u64, u64, u64), bool)>,
    placed_changes: Staged<(Reservation, bool)>,
    pending_changes: Staged<(Pending, bool)>,
    draining_changes: Staged<((u64, u64), bool)>,
    volume_changes: Staged<(u64, Option<u64>)>,
    placement_changes: Staged<(Placement, bool)>,
    forward_changes: Staged<(Forward, Option<u64>)>,
    serving_changes: Staged<((u64, u32), Option<u64>)>,
    pin_changes: Staged<(Pin, bool)>,
}

impl Deployments {
    pub(crate) fn stages(&mut self) -> [&mut dyn Staging; 11] {
        [
            &mut self.dynamic_changes,
            &mut self.names.staged,
            &mut self.volume_changes,
            &mut self.placement_changes,
            &mut self.forward_changes,
            &mut self.serving_changes,
            &mut self.pin_changes,
            &mut self.placed_changes,
            &mut self.serving_host_changes,
            &mut self.pending_changes,
            &mut self.draining_changes,
        ]
    }

    pub fn name_taken(&self, d: &DeploymentView) -> bool {
        let d = d.unredacted();
        self.names
            .owner(d.space_id(), &DeploymentName(d.name().to_owned()))
            .is_some_and(|owner| owner != d.id())
    }

    pub fn placements(&self) -> impl Iterator<Item = Placement> + '_ {
        self.placement_changes.range(&self.placements, ..)
    }
    pub(crate) fn dynamic(&self) -> impl Iterator<Item = u64> + '_ {
        self.dynamic_changes.range(&self.dynamic, ..)
    }
    pub(crate) fn deployments_on(&self, node: u64) -> impl Iterator<Item = u64> + '_ {
        self.placement_changes
            .range(
                &self.placements,
                (node, SpaceNumber(0), 0)..=(node, SpaceNumber(u64::MAX), u64::MAX),
            )
            .map(|(_, _, id)| id)
    }
    pub fn pins(&self) -> impl Iterator<Item = Pin> + '_ {
        self.pin_changes.range(&self.pins, ..)
    }
    pub(crate) fn active_instances(&self, deployment: u64) -> impl Iterator<Item = u64> + '_ {
        self.pin_changes
            .range(
                &self.pins,
                (deployment, PositiveU32(1), 0)..=(deployment, PositiveU32(u32::MAX), u64::MAX),
            )
            .map(|(_, _, instance)| instance)
    }
    pub(crate) fn serving_on(&self, node: u64) -> impl Iterator<Item = u64> + '_ {
        self.serving_host_changes
            .range(
                &self.serving_hosts,
                (node, 0, 0)..=(node, u64::MAX, u64::MAX),
            )
            .map(|(_, d, _)| d)
    }

    pub(crate) fn assigned(&self, node: u64) -> impl Iterator<Item = u64> + '_ {
        self.placed_changes
            .range(
                &self.placed,
                (node, 0, PositiveU32(1), 0)..=(node, u64::MAX, PositiveU32(u32::MAX), u64::MAX),
            )
            .map(|(_, _, _, instance)| instance)
    }
    pub(crate) fn reservations(&self, node: u64) -> impl Iterator<Item = (u64, PositiveU32)> + '_ {
        self.placed_changes
            .range(
                &self.placed,
                (node, 0, PositiveU32(1), 0)..=(node, u64::MAX, PositiveU32(u32::MAX), u64::MAX),
            )
            .map(|(_, deployment, version, _)| (deployment, version))
    }
    pub(crate) fn pending_on(&self, node: u64) -> impl Iterator<Item = u64> + '_ {
        self.pending_changes
            .range(&self.pending, (node, 0, 0)..=(node, u64::MAX, u64::MAX))
            .map(|(_, deployment, _)| deployment)
    }
    pub(crate) fn draining(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.draining_changes.range(&self.draining, ..)
    }
    pub fn forward_owner(&self, key: &Forward) -> Option<u64> {
        self.forward_changes
            .get(key, || self.forwards.get(key).copied())
    }
    pub(crate) fn stage_mutation(&mut self, v: &crate::EntityView, add: bool) {
        match v {
            crate::EntityView::Deployment(d) => self.stage_deployment(&d.unredacted(), add),
            crate::EntityView::Instance(i) => self.stage_instance(i, add),
            _ => {}
        }
    }

    pub(crate) fn stage_deployment(&mut self, d: &visible::DeploymentView<&[u8]>, add: bool) {
        let n = scheduled_node(&d.scheduling());
        let id = d.id();
        let owner = add.then_some(id);
        self.names.stage_mutation(d, add);
        self.volume_changes
            .entries
            .push((d.volume_id().unwrap_or(id), owner));
        let Some(n) = n else {
            if d.scheduling().running() {
                self.dynamic_changes.entries.push((id, add));
            }
            return;
        };
        self.placement_changes
            .entries
            .push(((n, d.space_id(), id), add));
        for f in d.spec().as_container().networking().port_forwarding() {
            self.forward_changes
                .entries
                .push(((n, f.protocol(), f.host_port()), owner));
        }
    }
    fn stage_instance(&mut self, i: &InstanceView, add: bool) {
        let d = i.deployment();
        if i.state() == InstanceTarget::RunServing {
            self.serving_host_changes
                .entries
                .push(((i.node_id(), d.deployment_id(), i.id()), add));
            self.serving_changes.entries.push((
                (d.deployment_id(), i.instance_ordinal()),
                add.then_some(i.id()),
            ));
        }
        if i.state() == InstanceTarget::RunDraining {
            self.draining_changes
                .entries
                .push(((d.deployment_id(), i.id()), add));
        }
        if i.state() != InstanceTarget::Finalized {
            if i.state() == InstanceTarget::Pending {
                self.pending_changes
                    .entries
                    .push(((i.node_id(), d.deployment_id(), i.id()), add));
            } else {
                self.placed_changes
                    .entries
                    .push(((i.node_id(), d.deployment_id(), d.version(), i.id()), add));
            }
            self.pin_changes
                .entries
                .push(((d.deployment_id(), d.version(), i.id()), add));
        }
    }

    pub(crate) fn check_volumes(&self) -> Result<()> {
        self.volume_changes.check_unique(
            |k| self.volumes.get(k).copied(),
            |_, _, _| Error::Law(&law::DEPLOYMENT_VOLUME_HELD_ONCE),
        )
    }
    pub(crate) fn check_forwards(&self) -> Result<()> {
        self.forward_changes.check_unique(
            |k| self.forwards.get(k).copied(),
            |_, claim, holder| {
                Error::Law(if claim == holder {
                    &law::NETWORKING_CONFIG_PORT_FORWARDS_DISTINCT
                } else {
                    &law::DEPLOYMENT_HOST_PORT_FORWARDED_ONCE
                })
            },
        )
    }
    pub(crate) fn check_serving_ordinals(&self) -> Result<()> {
        self.serving_changes.check_unique(
            |k| self.serving.get(k).copied(),
            |_, _, _| Error::Law(&law::INSTANCE_SERVING_SLOT),
        )
    }
    pub(crate) fn apply(&mut self) {
        self.names.apply();
        self.dynamic_changes.apply_set(&mut self.dynamic);
        self.volume_changes.apply_map(&mut self.volumes);
        self.forward_changes.apply_map(&mut self.forwards);
        self.serving_changes.apply_map(&mut self.serving);
        self.placement_changes.apply_set(&mut self.placements);
        self.pin_changes.apply_set(&mut self.pins);
        self.placed_changes.apply_set(&mut self.placed);
        self.serving_host_changes.apply_set(&mut self.serving_hosts);
        self.pending_changes.apply_set(&mut self.pending);
        self.draining_changes.apply_set(&mut self.draining);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deployment_names_use_the_dns_label_for_staging_and_release() {
        let mut d = crate::tests::deployment(42, 2, 1);
        d.unredacted.name = DeploymentName("Reports__API".into());
        assert_eq!(d.unredacted.name.dns_label(), "reports-api");
        assert!(d.unredacted.name.is_valid());
        let name = DeploymentName("reports-api".into());
        let mut index = DeploymentNames::default();
        index.stage_mutation(&datamodel::views::of(&d.unredacted).as_ref(), true);
        assert_eq!(index.owner(d.unredacted.space_id, &name), Some(42));
        index.apply();
        assert_eq!(index.owner(d.unredacted.space_id, &name), Some(42));
        let mut other = d.clone();
        other.unredacted.id = 43;
        other.unredacted.name = DeploymentName("reports-_API".into());
        let mut collision = DeploymentNames {
            committed: index.committed.clone(),
            ..DeploymentNames::default()
        };
        collision.stage_mutation(&datamodel::views::of(&other.unredacted).as_ref(), true);
        assert!(collision.check_unique().is_err());
        other.unredacted.space_id = SpaceNumber(d.unredacted.space_id.0 + 1);
        index.stage_mutation(&datamodel::views::of(&other.unredacted).as_ref(), true);
        index.check_unique().unwrap();
        index.apply();
        index.stage_mutation(&datamodel::views::of(&other.unredacted).as_ref(), false);
        index.stage_mutation(&datamodel::views::of(&d.unredacted).as_ref(), false);
        assert_eq!(index.owner(d.unredacted.space_id, &name), None);
        index.apply();
        assert!(index.committed.is_empty());
    }
}
