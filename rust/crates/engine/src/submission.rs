//! Operations own shape checks and select their laws explicitly.
use crate::Form;
use crate::Rule;
use crate::{Entity, Error, Mutation, Operation, Result, WriteContext, series::*, validation};
use crate::{hold, law};
use datamodel::{
    block::{AuthorKind, MutationHeader},
    entities::core::*,
};
use std::collections::{BTreeMap, BTreeSet};

mod invites;
pub(crate) mod moves;
mod users;

pub(crate) use invites::valid_new_invite;
pub(crate) use users::{approval_grant, approval_transition};

pub use datamodel::operation_id::{
    client::{
        ACCEPT_INVITE, ASSET_MOVE, DEPLOYMENT_MOVE, ENROLLMENT_REQUEST, ENTITY_WRITES,
        PLAIN_VALUE_MOVE, REQUEST_AGENT_SESSION, SECRET_MOVE, SECRET_PLACEMENT, SECRET_VALUE,
        USER_APPROVAL, VIEWED_UPDATES,
    },
    cluster::{
        ACME_ATTEMPT_CERTIFICATE, ACME_ATTEMPT_FAILURE, ACME_ATTEMPT_REPORT,
        INSTANCE_SESSION as CREATE_INSTANCE_SESSION, INSTANCE_STATUSES, NODE_REPORT, NODE_STATUS,
    },
};

impl WriteContext<'_> {
    /// Each operation checks its shape before authorizing the original request.
    pub(crate) fn submit(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        if op.changes.is_empty() {
            return Err(Error::Form(Form::NoMutations));
        }
        match op.header.operation_id {
            ACCEPT_INVITE => self.accept_user_invite(op, authorize),
            ENROLLMENT_REQUEST => self.request_enrollment(op, authorize),
            REQUEST_AGENT_SESSION => self.request_agent_session(op, authorize),
            USER_APPROVAL => self.user_approval(op, authorize),
            _ if link_author(op.header.author_kind) => Err(Error::Denied),
            DEPLOYMENT_MOVE | PLAIN_VALUE_MOVE | ASSET_MOVE => {
                self.move_entity(op, authorize, |_, _, _| unreachable!())
            }
            VIEWED_UPDATES => self.viewed_updates(op, authorize),
            datamodel::operation_id::client::CREATE_INVITE
            | datamodel::operation_id::client::CREATE_RECOVERY => {
                let valid = matches!(
                    (op.header.operation_id, op.changes.as_slice()),
                    (
                        datamodel::operation_id::client::CREATE_INVITE,
                        [Mutation::Create(Entity::UserInvite(_))]
                    ) | (
                        datamodel::operation_id::client::CREATE_RECOVERY,
                        [Mutation::Create(Entity::UserRecovery(_))]
                    )
                );
                if !valid {
                    return Err(Error::Invalid("expected link creation"));
                }
                entities(&op)?;
                authorize(self, &op)?;
                self.entity_writes(op)
            }
            ENTITY_WRITES => {
                entities(&op)?;
                authorize(self, &op)?;
                self.entity_writes(op)
            }
            SECRET_PLACEMENT => {
                for m in &op.changes {
                    if !matches!(m, Mutation::Update { entity: Entity::Secret(v), .. }
                            if v.redacted.value.is_none() && v.redacted.sealed.is_none())
                    {
                        return Err(Error::Rule(Rule::SecretPlacementShape));
                    }
                }
                distinct(&op.changes)?;
                authorize(self, &op)?;
                self.secret_placement(op)
            }
            ACME_ATTEMPT_FAILURE | ACME_ATTEMPT_REPORT => self.attempt_report(op, authorize),
            CREATE_INSTANCE_SESSION => self.create_instance_session(op, authorize),
            INSTANCE_STATUSES => self.instance_statuses(op, authorize),
            NODE_REPORT | NODE_STATUS => self.node_report(op, authorize),
            _ => Err(Error::Form(Form::OperationUnknown)),
        }
    }

    fn create_instance_session(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [Mutation::Create(Entity::InstanceSession(s))] = op.changes.as_slice() else {
            return Err(Error::Rule(Rule::InstanceSessionShape));
        };
        if s.unredacted.id != 0 {
            return Err(Error::Form(Form::Header));
        }
        if s.unredacted
            .signing_public_key
            .as_ref()
            .is_some_and(|key| !crate::verifier::proof::valid_public(key))
        {
            return Err(Error::Denied);
        }
        if s.unredacted.instance_id == 0
            || s.unredacted.node_id == 0
            || s.unredacted.service_account_id == 0
        {
            return Err(Error::Rule(Rule::InstanceSessionAccount));
        }
        authorize(self, &op)?;
        let view = self.view();
        let instance = view.require::<Instance>(s.unredacted.instance_id)?;
        if op.header.author_kind != AuthorKind::Node
            || op.header.author != s.unredacted.node_id
            || instance.node_id != s.unredacted.node_id
            || !crate::resources::wants_running(instance.state)
            || !view.exists(SERVICE_ACCOUNT, s.unredacted.service_account_id)
        {
            return Err(Error::Denied);
        }
        let pin = instance.deployment;
        let deployment = view.pinned::<Deployment>(pin.deployment_id, pin.version.0)?;
        if deployment.unredacted.spec.as_container().service_account
            != Some(s.unredacted.service_account_id)
        {
            return Err(Error::Denied);
        }
        self.assign_ids(&mut op.changes)?;
        let delta = self.prepare_changes(op.changes)?;
        self.apply(op.header, op.signature, delta)
    }

    fn instance_statuses(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let mut versions = BTreeMap::new();
        for m in &op.changes {
            let (id, version) = match m {
                Mutation::Create(Entity::InstanceStatus(v)) => (v.unredacted.instance_id, 1),
                Mutation::Update {
                    entity: Entity::InstanceStatus(v),
                    version,
                } if *version > 1 => (v.unredacted.instance_id, *version),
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
        let accepted = self.apply(op.header, op.signature, delta)?;
        self.reconcile(deployments, BTreeSet::new())?;
        Ok(accepted)
    }

    fn node_report(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let node = match (op.header.operation_id, op.changes.as_slice()) {
            (
                NODE_REPORT,
                [
                    Mutation::Update {
                        entity: Entity::Node(v),
                        ..
                    },
                ],
            ) => v.unredacted.id,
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
                hold(
                    v.unredacted.node_version.0 != 0,
                    &law::POSITIVE_U32_POSITIVE,
                )?;
                if !v
                    .redacted
                    .failures
                    .windows(2)
                    .all(|p| p[0].part < p[1].part)
                    || !v.redacted.missing_accounts.windows(2).all(|p| p[0] < p[1])
                {
                    return Err(Error::Rule(Rule::NodeStatusForm));
                }
                v.unredacted.node_id
            }
            (NODE_REPORT, _) => return Err(Error::Rule(Rule::NodeReportShape)),
            _ => return Err(Error::Rule(Rule::NodeStatusShape)),
        };
        authorize(self, &op)?;
        if op.header.author_kind != AuthorKind::Node || op.header.author != node {
            return Err(Error::Denied);
        }
        let delta = self.prepare_changes(op.changes)?;
        let item = &delta.items[0];
        let (held, capacity_changed, addresses_changed) = if let Some(Entity::Node(old)) =
            &item.before
        {
            let Some(Entity::Node(new)) = &item.value else {
                unreachable!()
            };
            // The colocated worker reports machine facts. Only the
            // primary vault and its local custodian own this inventory.
            if !validation::report_update(&old.unredacted, &new.unredacted)
                || (self.engine.scheduler.as_ref().unwrap().primary == node
                    && old.redacted.reported.key_material != new.redacted.reported.key_material)
            {
                return Err(Error::Denied);
            }
            (
                old.unredacted.status,
                old.unredacted.reported.capacity != new.unredacted.reported.capacity,
                old.unredacted.reported.host_addresses != new.unredacted.reported.host_addresses,
            )
        } else {
            (
                self.view().require::<Node>(node)?.unredacted.status,
                false,
                false,
            )
        };
        use NodeLifecycleStatus::*;
        if !matches!(held, MemberActive | MemberDraining) {
            return Err(Error::Denied);
        }
        let accepted = self.apply(op.header, op.signature, delta)?;
        if capacity_changed || addresses_changed {
            let mut deployments = BTreeSet::new();
            if addresses_changed {
                deployments.extend(self.view().laws().deployments.deployments_on(node));
            }
            let nodes = capacity_changed.then_some(node).into_iter().collect();
            self.reconcile(deployments, nodes)?;
        }
        Ok(accepted)
    }

    /// The sealer receives the assigned ID. Plaintext never enters a delta.
    pub(crate) fn submit_secret(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
        seal: impl FnOnce(u64, &[u8]) -> Result<SecretSealed>,
    ) -> Result<Vec<MutationHeader>> {
        self.submit_value(op, authorize, |id, v| {
            let mut bytes = v
                .redacted
                .value
                .take()
                .ok_or(Error::Rule(Rule::SecretValueShape))?
                .0;
            hold(!bytes.is_empty(), &law::NON_EMPTY_BYTES_NOT_EMPTY)?;
            let sealed = seal(id, &bytes);
            bytes.fill(0);
            sealed
        })
    }

    pub(crate) fn submit_value(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
        seal: impl FnOnce(u64, &mut Secret) -> Result<SecretSealed>,
    ) -> Result<Vec<MutationHeader>> {
        if link_author(op.header.author_kind) {
            return Err(Error::Denied);
        }
        let (secret, id) = match op.changes.as_slice() {
            [Mutation::Create(Entity::Secret(v))] if v.unredacted.id == 0 => {
                (v, self.next_id(SECRET))
            }
            [
                Mutation::Update {
                    entity: Entity::Secret(v),
                    ..
                },
                rest @ ..,
            ] if v.unredacted.id != 0
                && rest.iter().all(|c| {
                    matches!(
                        c,
                        Mutation::Update {
                            entity: Entity::Deployment(_) | Entity::Ingress(_),
                            ..
                        }
                    )
                }) =>
            {
                (v, v.unredacted.id)
            }
            _ => return Err(Error::Rule(Rule::SecretValueShape)),
        };
        if secret.redacted.sealed.is_some() {
            return Err(Error::Rule(Rule::SecretValueShape));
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
        v.redacted.sealed = Some(seal(id, v)?);
        v.unredacted.id = id;
        let delta = self.prepare_changes(op.changes)?;
        check_user_secret(&delta.items[0])?;
        // Only repinned workloads need scheduling. Ingress changes publish independently.
        let deployments: BTreeSet<_> = delta.items[1..]
            .iter()
            .filter(|item| item.header.entity_type == DEPLOYMENT)
            .map(|item| item.header.entity_id)
            .collect();
        let accepted = self.apply(op.header, op.signature, delta)?;
        if !deployments.is_empty() {
            self.reconcile(deployments, BTreeSet::new())?;
        }
        Ok(accepted)
    }

    fn secret_placement(&mut self, op: Operation) -> Result<Vec<MutationHeader>> {
        let mut delta = self.prepare_changes(op.changes)?;
        for item in &mut delta.items {
            check_user_secret(item)?;
            let (Some(Entity::Secret(old)), Some(Entity::Secret(new))) =
                (&item.before, &mut item.value)
            else {
                unreachable!()
            };
            new.redacted.sealed = old.redacted.sealed.clone();
        }
        self.apply(op.header, op.signature, delta)
    }

    fn assign_ids(&self, changes: &mut [Mutation]) -> Result<()> {
        let mut next = BTreeMap::new();
        for change in changes {
            if let Mutation::Create(v) = change {
                let id = next
                    .entry(v.series())
                    .or_insert_with(|| self.next_id(v.series()));
                v.assign(*id)?;
                *id = id
                    .checked_add(1)
                    .ok_or(Error::Exhausted("ID space exhausted"))?;
            }
        }
        Ok(())
    }

    fn entity_writes(&mut self, mut op: Operation) -> Result<Vec<MutationHeader>> {
        self.assign_ids(&mut op.changes)?;
        // A node operator can lack cluster.view. The viewer then omits the
        // inventory. Only a node report can withdraw it.
        for change in &mut op.changes {
            if let Mutation::Update {
                entity: Entity::Node(node),
                ..
            } = change
            {
                let inventory = self
                    .view()
                    .require::<Node>(node.unredacted.id)?
                    .redacted
                    .reported
                    .key_material;
                if node.redacted.reported.key_material.is_some()
                    && node.redacted.reported.key_material != inventory
                {
                    return Err(Error::Denied);
                }
                node.redacted.reported.key_material = inventory;
            }
        }
        let delta = self.prepare_changes(op.changes)?;
        if delta.items.len() != delta.last.len() {
            return Err(Error::Form(Form::EntityTwice));
        }
        validation::validate_entity_write_references(&delta)?;

        // Validate all claims before accepting the user write. Apply the
        // primary's consequences only if the complete proposal succeeds.
        let mut deployments = BTreeSet::new();
        let mut custody = crate::custody::Changes::default();
        let mut claims = BTreeMap::new();
        for item in &delta.items {
            match (&item.before, &item.value) {
                (Some(Entity::Asset(old)), Some(Entity::Asset(v)))
                    if old.unredacted.content_id == v.unredacted.content_id => {}
                (_, Some(Entity::Asset(v))) => {
                    let claim =
                        self.claim_asset(v.unredacted.content_id, op.header.session.as_ref())?;
                    if claims.insert(v.unredacted.content_id, claim).is_some() {
                        return Err(Error::Denied);
                    }
                }
                (_, Some(Entity::Deployment(d))) | (Some(Entity::Deployment(d)), None) => {
                    deployments.insert(d.unredacted.id);
                }
                (Some(Entity::Node(old)), Some(Entity::Node(new))) => {
                    validation::validate_operator_update(old, new, self.now)?;
                    if new.unredacted.status == NodeLifecycleStatus::MemberEvicted
                        && old.unredacted.status != new.unredacted.status
                    {
                        custody.evicted.insert(new.unredacted.id);
                    } else if old.unredacted.status == NodeLifecycleStatus::EnrollmentRequested
                        && new.unredacted.status == NodeLifecycleStatus::MemberActive
                    {
                        custody.admitted.push(new.unredacted.id);
                    }
                }
                (None, Some(value @ Entity::Space(space))) => {
                    self.validate_create(&op.header, value)?;
                    custody.created.push(space.id);
                }
                (Some(Entity::Space(space)), None) => custody.deleted.push(space.id),
                (None, Some(value)) => self.validate_create(&op.header, value)?,
                (Some(Entity::Secret(_)), None) => check_user_secret(item)?,
                _ => {}
            }
        }
        let accepted = self.apply(op.header, op.signature, delta)?;
        if !claims.is_empty() {
            let delta = self.prepare_changes(claims.into_values())?;
            self.apply(
                self.primary_header(crate::operations::system::ATTACH_ASSET_CONTENT),
                None,
                delta,
            )?;
        }
        for &node in &custody.evicted {
            self.evict_node(node, &mut deployments)?;
        }
        if custody != crate::custody::Changes::default() {
            self.prepare_custody(custody)?;
        }
        if !deployments.is_empty() {
            self.reconcile(deployments, BTreeSet::new())?;
        }
        Ok(accepted)
    }
}

fn link_author(author: AuthorKind) -> bool {
    matches!(
        author,
        AuthorKind::UserInvite
            | AuthorKind::UserRecovery
            | AuthorKind::NodeInvite
            | AuthorKind::AgentSessionInvite
    )
}

fn check_user_secret(item: &crate::delta::Item) -> Result<()> {
    for value in [&item.before, &item.value] {
        if let Some(Entity::Secret(secret)) = value
            && crate::permissions::internal_secret(secret)
        {
            return Err(Error::Denied);
        }
    }
    Ok(())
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
            return Err(Error::Form(Form::EntityTwice));
        }
    }
    Ok(())
}

fn entities(op: &Operation) -> Result<()> {
    for m in &op.changes {
        if let Mutation::Create(entity) = m {
            check_builtin(entity)?;
        }
        use datamodel::block::MutationKind::*;
        let (s, kind) = match m {
            Mutation::Create(v) if v.id() == 0 => (v.series(), Create),
            Mutation::Update { entity, .. } => (entity.series(), Update),
            Mutation::Delete { entity_type, .. } => (*entity_type as u32, Delete),
            Mutation::Create(_) => return Err(Error::Form(Form::Header)),
            Mutation::Clone { .. } => return Err(Error::Rule(Rule::NotWritable)),
        };
        if !writable(s, kind) {
            return Err(Error::Rule(Rule::NotWritable));
        }
    }
    distinct(&op.changes)
}

pub(crate) fn check_builtin(entity: &Entity) -> Result<()> {
    match entity {
        Entity::AuthzGrant(g) => hold(
            g.builtin == AuthzGrantBuiltin::None,
            &law::AUTHZ_GRANT_BUILTIN_RESERVED,
        ),
        Entity::AuthzGrantTemplate(t) => {
            hold(!t.builtin, &law::AUTHZ_GRANT_TEMPLATE_BUILTIN_RESERVED)
        }
        Entity::NodeAccessPolicy(p) => hold(
            p.builtin == NodeAccessBuiltin::None,
            &law::NODE_ACCESS_POLICY_BUILTIN_RESERVED,
        ),
        _ => Ok(()),
    }
}

pub(crate) fn writable(s: u32, kind: datamodel::block::MutationKind) -> bool {
    use datamodel::block::MutationKind::*;
    match s {
        INGRESS | DEPLOYMENT | SPACE | VAULT_DIRECTORY | ASSET_DIRECTORY | NETWORK_POLICY
        | SPACE_DOMAIN_POLICY | NODE_ACCESS_POLICY | GRANT | GRANT_TEMPLATE | PLAIN_VALUE
        | ASSET | NODE_PROFILE | SERVICE_ACCOUNT => kind != Clone,
        USER_INVITE | NODE_INVITE | AGENT_INVITE | USER_RECOVERY => kind == Create,
        NODE | SYSTEM_CONFIG => kind == Update,
        SECRET => kind == Delete,
        _ => false,
    }
}
