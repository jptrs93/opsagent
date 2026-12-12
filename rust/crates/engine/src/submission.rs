//! Operation groups own shape checks and select their laws explicitly.
use crate::{
    Entity, Error, Mutation, OpenBlock, Operation, Result, delta::Delta, series::*, validation,
};
use datamodel::{
    block::{AuthorKind, EventHeader, MutationHeader},
    entities::core::*,
};
use std::collections::{BTreeMap, BTreeSet};

pub const ENTITY_WRITES: u32 = 1;
pub const INSTANCE_STATUSES: u32 = 5;
pub const ACME_ATTEMPT_FAILURE: u32 = 6;
pub const ACME_ATTEMPT_REPORT: u32 = 7;
pub const ACME_ATTEMPT_CERTIFICATE: u32 = 8;
pub const SECRET_VALUE: u32 = 10;
pub const SECRET_PLACEMENT: u32 = 11;
pub const NODE_REPORT: u32 = 15;
pub const NODE_STATUS: u32 = 16;

impl OpenBlock<'_> {
    /// The caller authorizes the original request against the pre-operation state.
    pub fn submit(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        if op.changes.is_empty() {
            return Err(Error::Invalid("empty operation"));
        }
        match op.header.operation_group_id {
            ENTITY_WRITES => {
                entities(&op)?;
                authorize(self, &op)?;
                self.entity_writes(op)
            }
            SECRET_PLACEMENT => {
                for m in &op.changes {
                    if !matches!(m, Mutation::Update { entity: Entity::Secret(v), .. }
                            if v.value.is_none() && v.sealed.is_none())
                    {
                        return Err(Error::Invalid("expected secret placement without a value"));
                    }
                }
                distinct(&op.changes)?;
                authorize(self, &op)?;
                self.entity_writes(op)
            }
            ACME_ATTEMPT_FAILURE | ACME_ATTEMPT_REPORT => self.attempt_report(op, authorize),
            INSTANCE_STATUSES => self.instance_statuses(op, authorize),
            NODE_REPORT | NODE_STATUS => self.node_report(op, authorize),
            _ => Err(Error::Invalid("unsupported operation group")),
        }
    }

    fn instance_statuses(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let mut versions = BTreeMap::new();
        for m in &op.changes {
            let (id, version) = match m {
                Mutation::Create(Entity::InstanceStatus(v)) => (v.instance_id, 1),
                Mutation::Update {
                    entity: Entity::InstanceStatus(v),
                    version,
                } if *version > 1 => (v.instance_id, *version),
                _ => return Err(Error::Invalid("expected an instance status")),
            };
            if let Some(prev) = versions.insert(id, version)
                && prev.checked_add(1) != Some(version)
            {
                return Err(Error::Version {
                    series: INSTANCE_STATUS,
                    id,
                    current: Some(prev),
                    proposed: version,
                });
            }
        }
        authorize(self, &op)?;
        if op.header.author_kind != AuthorKind::Node {
            return Err(Error::Denied);
        }
        let mut deployments = BTreeSet::new();
        for id in versions.into_keys() {
            let i = self.view().latest::<Instance>(id)?.ok_or(Error::Denied)?;
            if i.node_id != op.header.author
                || matches!(i.state, InstanceTarget::Finalized | InstanceTarget::Pending)
            {
                return Err(Error::Denied);
            }
            deployments.insert(i.deployment.deployment_id);
        }
        let delta = self.prepare_changes(op.changes)?;
        let accepted = self.stage(op.header, op.signature, delta, |_| Ok(()))?;
        self.reconcile(deployments, BTreeSet::new())?;
        Ok(accepted)
    }

    fn node_report(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let node = match (op.header.operation_group_id, op.changes.as_slice()) {
            (
                NODE_REPORT,
                [
                    Mutation::Update {
                        entity: Entity::Node(v),
                        ..
                    },
                ],
            ) => v.id,
            (
                NODE_STATUS,
                [
                    Mutation::Create(Entity::NodeReportedStatus(v))
                    | Mutation::Update {
                        entity: Entity::NodeReportedStatus(v),
                        ..
                    },
                ],
            ) => {
                if v.node_version.0 == 0
                    || !v.failures.windows(2).all(|p| p[0].part < p[1].part)
                    || v.profile
                        .as_ref()
                        .is_some_and(|v| !v.missing_accounts.windows(2).all(|p| p[0] < p[1]))
                {
                    return Err(Error::Invalid("invalid node status or ordering"));
                }
                v.node_id
            }
            _ => return Err(Error::Invalid("expected one node report or status")),
        };
        authorize(self, &op)?;
        if op.header.author_kind != AuthorKind::Node || op.header.author != node {
            return Err(Error::Denied);
        }
        let delta = self.prepare_changes(op.changes)?;
        let item = &delta.items[0];
        if item.before == item.value {
            return Err(Error::Invalid("unchanged entity"));
        }
        let (held, capacity_changed, addresses_changed) = if let Some(Entity::Node(old)) = &item.before {
            let Some(Entity::Node(new)) = &item.value else {
                unreachable!()
            };
            if old.reported.identifier != new.reported.identifier
                || old.operator != new.operator
                || old.status != new.status
                || old.invite != new.invite
                || old.software != new.software
                || old.profile != new.profile
            {
                return Err(Error::Denied);
            }
            (old.status, old.reported.capacity != new.reported.capacity, old.reported.host_addresses != new.reported.host_addresses)
        } else {
            (self.view().require::<Node>(node)?.status, false, false)
        };
        use NodeLifecycleStatus::*;
        if !matches!(
            held,
            MemberNormal | MemberMissing | MemberUnhealthy | MemberDraining
        ) {
            return Err(Error::Denied);
        }
        let accepted = self.stage(op.header, op.signature, delta, |_| Ok(()))?;
        let mut deployments = BTreeSet::new();
        if addresses_changed {
            deployments.extend(self.view().laws().deployments.deployments_on(node));
        }
        let nodes = capacity_changed.then_some(node).into_iter().collect();
        self.reconcile(deployments, nodes)?;
        Ok(accepted)
    }

    /// The sealer receives the assigned ID. Plaintext never enters a delta.
    pub fn submit_secret(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
        seal: impl FnOnce(u64, &[u8]) -> Result<SealedSecret>,
    ) -> Result<Vec<MutationHeader>> {
        if op.header.operation_group_id != SECRET_VALUE {
            return Err(Error::Invalid("expected a secret value write"));
        }
        let (secret, id) = match op.changes.as_slice() {
            [Mutation::Create(Entity::Secret(v))] if v.id == 0 => (v, self.next_id(SECRET)),
            [
                Mutation::Update {
                    entity: Entity::Secret(v),
                    ..
                },
                rest @ ..,
            ] if v.id != 0
                && rest.iter().all(|c| {
                    matches!(
                        c,
                        Mutation::Update {
                            entity: Entity::Deployment(_),
                            ..
                        }
                    )
                }) =>
            {
                (v, v.id)
            }
            _ => return Err(Error::Invalid("invalid secret value write")),
        };
        if secret.sealed.is_some() || secret.value.as_ref().is_none_or(|v| v.0.is_empty()) {
            return Err(Error::Invalid("expected plaintext secret"));
        }
        distinct(&op.changes)?;
        authorize(self, &op)?;
        let (Mutation::Create(Entity::Secret(v))
        | Mutation::Update {
            entity: Entity::Secret(v),
            ..
        }) = &mut op.changes[0]
        else {
            unreachable!()
        };
        let mut bytes = v.value.take().unwrap().0;
        let sealed = seal(id, &bytes);
        bytes.fill(0);
        v.sealed = Some(sealed?);
        self.entity_writes(op)
    }

    fn entity_writes(&mut self, mut op: Operation) -> Result<Vec<MutationHeader>> {
        let mut next = BTreeMap::new();
        for change in &mut op.changes {
            if let Mutation::Create(v) = change {
                let id = next
                    .entry(v.series())
                    .or_insert_with(|| self.next_id(v.series()));
                v.assign(*id)?;
                *id = id
                    .checked_add(1)
                    .ok_or(Error::Invalid("ID space exhausted"))?;
            }
        }
        let mut delta = self.prepare_changes(op.changes)?;
        for item in &mut delta.items {
            for value in [&item.before, &item.value] {
                if let Some(Entity::Secret(secret)) = value
                    && secret.space_id == SpaceNumber(0) && secret.fs.key.0.starts_with("internal.") {
                    return Err(Error::Denied);
                }
            }
            if op.header.operation_group_id == SECRET_PLACEMENT {
                let (Some(Entity::Secret(old)), Some(Entity::Secret(new))) =
                    (&item.before, &mut item.value)
                else {
                    unreachable!()
                };
                new.sealed = old.sealed.clone();
            }
            if let (Some(Entity::Node(held)), Some(Entity::Node(n))) = (&item.before, &item.value) {
                validation::validate_operator_update(held, n)?;
            }
        }
        self.accept_entities(op.header, op.signature, delta)
    }

    pub(crate) fn accept_entities(
        &mut self,
        header: EventHeader,
        signature: Option<NonEmptyBytes>,
        delta: Delta,
    ) -> Result<Vec<MutationHeader>> {
        if delta.items.len() != delta.last.len() {
            return Err(Error::Invalid("entity named twice"));
        }
        let mut deployments = BTreeSet::new();
        let mut nodes = BTreeSet::new();
        let mut evicted = Vec::new();
        let mut observations = Vec::new();
        let mut attempts = Vec::new();
        let view = self.view_of(&delta);
        for item in &delta.items {
            validation::validate_change(item)?;
            match &item.value {
                Some(Entity::Deployment(d)) => {
                    deployments.insert(d.id);
                }
                None if item.header.entity_type == DEPLOYMENT => {
                    deployments.insert(item.header.entity_id);
                }
                Some(Entity::Instance(i)) => {
                    deployments.insert(i.deployment.deployment_id);
                    if i.state == InstanceTarget::Finalized {
                        nodes.insert(i.node_id);
                    }
                }
                Some(Entity::InstanceStatus(s)) => {
                    let i = view.require::<Instance>(s.instance_id)?;
                    deployments.insert(i.deployment.deployment_id);
                }
                Some(Entity::NodeObservedStatus(s)) => {
                    let connected = matches!(&item.before, Some(Entity::NodeObservedStatus(old)) if old.is_connected);
                    if s.is_connected != connected {
                        observations.push((s.node_id, s.is_connected));
                    }
                }
                Some(Entity::AcmeIssuanceAttempt(a)) => {
                    attempts.push((a.hostname.clone(), a.id, true))
                }
                None if let Some(Entity::AcmeIssuanceAttempt(a)) = &item.before => {
                    attempts.push((a.hostname.clone(), a.id, false))
                }
                Some(Entity::Node(n)) if let Some(Entity::Node(old)) = &item.before => {
                    if n.reported.capacity != old.reported.capacity {
                        nodes.insert(n.id);
                    }
                    if n.reported.host_addresses != old.reported.host_addresses {
                        deployments.extend(view.laws().deployments.deployments_on(n.id));
                    }
                    if n.status == NodeLifecycleStatus::MemberEvicted && old.status != n.status {
                        evicted.push(n.id);
                        let index = &view.laws().deployments;
                        deployments.extend(index.deployments_on(n.id));
                        deployments.extend(index.reservations(n.id).map(|(id, _)| id));
                    }
                }
                _ => {}
            }
        }
        let accepted = self.stage(header, signature, delta, validation::validate_proposal)?;
        let consequences = (|| {
            for id in evicted {
                self.evict_node(id)?;
            }
            for (node, connected) in observations {
                self.connection_changed(node, connected)?;
            }
            for (name, id, live) in attempts {
                self.attempt_changed(name, id, live)?;
            }
            self.reconcile(deployments, nodes)
        })();
        if let Err(error) = consequences {
            self.aborted = true;
            return Err(error);
        }
        Ok(accepted)
    }
}

fn distinct(changes: &[Mutation]) -> Result<()> {
    let mut keys = BTreeSet::new();
    for m in changes {
        let key = match m {
            Mutation::Update { entity, .. } => (entity.series(), entity.id()),
            Mutation::Delete {
                entity_type, id, ..
            } => (*entity_type as u32, *id),
            _ => continue,
        };
        if !keys.insert(key) {
            return Err(Error::Invalid("entity named twice"));
        }
    }
    Ok(())
}

fn entities(op: &Operation) -> Result<()> {
    for m in &op.changes {
        let s = match m {
            Mutation::Create(v) if v.id() == 0 => v.series(),
            Mutation::Update { entity, .. } => entity.series(),
            Mutation::Delete { entity_type, .. } => *entity_type as u32,
            _ => return Err(Error::Invalid("unsupported entity mutation")),
        };
        match s {
            DEPLOYMENT | SPACE | VAULT_DIRECTORY | ASSET_DIRECTORY | NETWORK_POLICY
            | SPACE_DOMAIN_POLICY | NODE_ACCESS_POLICY | GRANT | GRANT_TEMPLATE | PLAIN_VALUE
            | ASSET | NODE_PROFILE | SERVICE_ACCOUNT => {}
            NODE | SYSTEM_CONFIG if matches!(m, Mutation::Update { .. }) => {}
            SECRET if matches!(m, Mutation::Delete { .. }) => {}
            _ => return Err(Error::Invalid("entity is not writable through this group")),
        }
    }
    distinct(&op.changes)
}
