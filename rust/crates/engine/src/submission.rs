//! Operations own shape checks and select their laws explicitly.
use crate::Form;
use crate::Rule;
use crate::{Change, EntityView, Error, Operation, Result, WriteContext, series::*, validation};
use crate::{hold, law};
use datamodel::{
    block::{AuthorKind, MutationHeader},
    entities::core::*,
    views::core::*,
};
use std::collections::{BTreeMap, BTreeSet};

mod invites;
pub(crate) mod moves;
mod users;

pub(crate) use invites::{agent_invite_open, valid_new_invite};
pub(crate) use users::{approval_grant, approval_transition};

pub use datamodel::operation_id::{
    client::{
        ACCEPT_INVITE, ASSET_MOVE, DEPLOYMENT_MOVE, ENROLLMENT_REQUEST, ENTITY_WRITES,
        PLAIN_VALUE_MOVE, REQUEST_AGENT_SESSION, REVOKE_AGENT_SESSION, REVOKE_LINK, REVOKE_SESSION,
        REVOKE_USER_KEY, ROTATE_CUSTODIAL_KEYS, ROTATE_GUARD_KEY, SECRET_MOVE, SECRET_VALUE,
        USER_APPROVAL,
    },
    cluster::{
        ACME_ATTEMPT_CERTIFICATE, ACME_ATTEMPT_FAILURE, ACME_ATTEMPT_REPORT,
        INSTANCE_SESSION as CREATE_INSTANCE_SESSION, INSTANCE_STATUSES, NODE_REPORT, NODE_STATUS,
    },
};

impl WriteContext<'_> {
    pub(crate) fn submit_as(
        &mut self,
        caller: crate::Caller,
        op: Operation,
    ) -> Result<Vec<MutationHeader>> {
        self.submit_with(Some(caller), op, |w, op| w.authorize(caller, op))
    }

    #[cfg(test)]
    pub(crate) fn submit(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        // Historical, unkeyed accounts are useful for tests of invite
        // counters and approval rules. Live redemption requires a signed copy.
        if op.header.operation_id == ACCEPT_INVITE {
            return self.accept_user_invite(op, authorize);
        }
        self.submit_with(None, op, authorize)
    }

    /// Each operation checks its shape before authorizing the original request.
    fn submit_with(
        &mut self,
        caller: Option<crate::Caller>,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        if op.changes.is_empty() {
            return Err(Error::Form(Form::NoMutations));
        }
        match op.header.operation_id {
            ENROLLMENT_REQUEST => self.request_enrollment(op, authorize),
            REQUEST_AGENT_SESSION => self.request_agent_session(op, authorize),
            USER_APPROVAL => self.user_approval(op, authorize),
            _ if link_author(op.header.author_kind) => Err(Error::Denied),
            DEPLOYMENT_MOVE | PLAIN_VALUE_MOVE | ASSET_MOVE => {
                self.move_entity(op, authorize, |_, _, _| unreachable!())
            }
            REVOKE_LINK | REVOKE_SESSION | REVOKE_AGENT_SESSION => self.revoke(op, authorize),
            // A signed credential change goes through credential_write.
            REVOKE_USER_KEY => Err(Error::Denied),
            datamodel::operation_id::client::CREATE_INVITE
            | datamodel::operation_id::client::CREATE_RECOVERY => {
                let valid = matches!(
                    (op.header.operation_id, op.changes.as_slice()),
                    (
                        datamodel::operation_id::client::CREATE_INVITE,
                        [Change::Create(EntityView::UserInvite(_))]
                    ) | (
                        datamodel::operation_id::client::CREATE_RECOVERY,
                        [Change::Create(EntityView::UserRecovery(_))]
                    )
                );
                if !valid {
                    return Err(Error::Invalid("expected link creation"));
                }
                entities(&op)?;
                authorize(self, &op)?;
                self.entity_writes(caller, op)
            }
            ENTITY_WRITES => {
                entities(&op)?;
                authorize(self, &op)?;
                self.entity_writes(caller, op)
            }
            ROTATE_CUSTODIAL_KEYS => {
                let [Change::Create(EntityView::CustodialKey(k))] = op.changes.as_slice() else {
                    return Err(Error::Invalid("expected one custodial key reservation"));
                };
                if k.id() != 0 {
                    return Err(Error::Form(Form::Header));
                }
                authorize(self, &op)?;
                self.check_custodial_rotation(k.as_ref())?;
                let mut changes = op.changes;
                self.assign_ids(&mut changes)?;
                let delta = self.prepare_changes(changes)?;
                self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)
            }
            ROTATE_GUARD_KEY => {
                let [Change::Create(EntityView::GuardKey(k))] = op.changes.as_slice() else {
                    return Err(Error::Form(Form::Header));
                };
                if k.id() != 0 {
                    return Err(Error::Form(Form::Header));
                }
                authorize(self, &op)?;
                self.check_guard_rotation()?;
                let mut changes = op.changes;
                self.assign_ids(&mut changes)?;
                let delta = self.prepare_changes(changes)?;
                self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)
            }
            ACME_ATTEMPT_FAILURE | ACME_ATTEMPT_REPORT => self.attempt_report(op, authorize),
            CREATE_INSTANCE_SESSION => self.create_instance_session(op, authorize),
            INSTANCE_STATUSES => self.instance_statuses(op, authorize),
            datamodel::operation_id::cluster::PUBLISH_CONNECTIVITY => {
                let [
                    Change::Create(EntityView::ParticipantConnectivity(v))
                    | Change::Update {
                        entity: EntityView::ParticipantConnectivity(v),
                        ..
                    },
                ] = op.changes.as_slice()
                else {
                    return Err(Error::Denied);
                };
                if op.header.author_kind != AuthorKind::ControlPrincipal
                    || op.header.author != u64::from(v.principal_id())
                    || !crate::hosting::publisher(&self.verified().state, v.principal_id())
                {
                    return Err(Error::Denied);
                }
                authorize(self, &op)?;
                if let Change::Create(v) = &mut op.changes[0] {
                    if v.id() != 0 {
                        return Err(Error::Form(Form::Header));
                    }
                    v.assign(self.next_id(PARTICIPANT_CONNECTIVITY))?;
                }
                let delta = self.prepare_changes(op.changes)?;
                self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)
            }
            datamodel::operation_id::cluster::REPORT_INVENTORY => {
                authorize(self, &op)?;
                let [
                    Change::Create(EntityView::PrincipalInventory(v))
                    | Change::Update {
                        entity: EntityView::PrincipalInventory(v),
                        ..
                    },
                ] = op.changes.as_slice()
                else {
                    return Err(Error::Denied);
                };
                let record = v.unredacted();
                let p = ::control::principal(&self.verified().state, record.principal_id())
                    .ok_or(Error::Denied)?;
                if op.header.author != u64::from(p.id)
                    || op.header.author_kind != AuthorKind::ControlPrincipal
                    || record.signing_key().to_owned_record()? != p.keys.signing_key
                {
                    return Err(Error::Denied);
                }
                if record.id() != 0
                    && self
                        .view()
                        .require::<PrincipalInventory>(record.id())?
                        .unredacted
                        .principal_id
                        != p.id
                {
                    return Err(Error::Law(&law::PRINCIPAL_INVENTORY_IDENTITY));
                }
                if let Change::Create(v) = &mut op.changes[0] {
                    if v.id() != 0 {
                        return Err(Error::Form(Form::Header));
                    }
                    v.assign(self.next_id(PRINCIPAL_INVENTORY))?;
                }
                let delta = self.prepare_changes(op.changes)?;
                self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)
            }
            NODE_REPORT | NODE_STATUS => self.node_report(op, authorize),
            _ => Err(Error::Form(Form::OperationUnknown)),
        }
    }

    fn create_instance_session(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [Change::Create(EntityView::InstanceSession(s))] = op.changes.as_slice() else {
            return Err(Error::Rule(Rule::InstanceSessionShape));
        };
        if s.unredacted().id() != 0 {
            return Err(Error::Form(Form::Header));
        }
        if s.unredacted()
            .signing_public_key()
            .as_ref()
            .is_none_or(|key| !crate::verifier::proof::valid_public(key))
        {
            return Err(Error::Denied);
        }
        let account = s.unredacted().service_account();
        let (kind, id) = account.entity_key();
        if s.unredacted().instance_id() == 0 || s.unredacted().node_id() == 0 || id == 0 {
            return Err(Error::Rule(Rule::InstanceSessionAccount));
        }
        authorize(self, &op)?;
        let view = self.view();
        let instance = view.require_view::<Instance>(s.unredacted().instance_id())?;
        if op.header.author_kind != AuthorKind::Node
            || op.header.author != s.unredacted().node_id()
            || instance.node_id() != s.unredacted().node_id()
            || !crate::resources::wants_running(instance.state())
            || !view.exists(kind, id)
        {
            return Err(Error::Denied);
        }
        let pin = instance.deployment();
        let deployment = view.pinned_view::<Deployment>(pin.deployment_id(), pin.version().0)?;
        let public = deployment.unredacted();
        let datamodel::views::unredacted::DeploymentSpecView::ContainerSpec(spec) = public.spec();
        if spec.service_account() != Some(account) {
            return Err(Error::Denied);
        }
        self.assign_ids(&mut op.changes)?;
        let delta = self.prepare_changes(op.changes)?;
        self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)
    }

    fn instance_statuses(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let mut versions = BTreeMap::new();
        for m in &op.changes {
            let (status, version) = match m {
                Change::Create(EntityView::InstanceStatus(v)) => (v, 1),
                Change::Update {
                    entity: EntityView::InstanceStatus(v),
                    version,
                } if *version > 1 => (v, *version),
                _ => return Err(Error::Invalid("expected an instance status")),
            };
            let id = status.unredacted().instance_id();
            let Some((prev, before)) = versions.insert(id, (version, status)) else {
                continue;
            };
            if prev.checked_add(1) != Some(version) {
                return Err(Error::Version {
                    series: INSTANCE_STATUS,
                    id,
                    current: Some(prev),
                    proposed: version,
                });
            }
            // The engine compares a change with the stored version alone,
            // so a later status of a write is compared here.
            if before == status {
                return Err(Error::Rule(Rule::Unchanged));
            }
        }
        authorize(self, &op)?;
        if op.header.author_kind != AuthorKind::Node {
            return Err(Error::Denied);
        }
        let mut deployments = BTreeSet::new();
        for id in versions.into_keys() {
            let i = self
                .view()
                .latest_view::<Instance>(id)?
                .ok_or(Error::Denied)?;
            if i.node_id() != op.header.author
                || matches!(
                    i.state(),
                    InstanceTarget::Finalized | InstanceTarget::Pending
                )
            {
                return Err(Error::Denied);
            }
            deployments.insert(i.deployment().deployment_id());
        }
        let delta = self.prepare_changes(op.changes)?;
        let accepted =
            self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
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
                    Change::Update {
                        entity: EntityView::Node(v),
                        ..
                    },
                ],
            ) => v.unredacted().id(),
            (
                NODE_STATUS,
                [
                    Change::Create(EntityView::NodeReportedStatus(v))
                    | Change::Update {
                        entity: EntityView::NodeReportedStatus(v),
                        ..
                    },
                ],
            ) => {
                hold(
                    v.unredacted().node_version().0 != 0,
                    &law::POSITIVE_U32_POSITIVE,
                )?;
                v.unredacted().node_id()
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
        let (held, capacity_changed, addresses_changed) = if let Some(EntityView::Node(old)) =
            &item.before
        {
            let Some(EntityView::Node(new)) = &item.value else {
                unreachable!()
            };
            hold(
                old.redacted().profile() == new.redacted().profile(),
                &law::NODE_PROFILE_FROM_ENTITY_WRITE,
            )?;
            if !validation::report_update(&old.unredacted(), &new.unredacted()) {
                return Err(Error::Denied);
            }
            (
                old.unredacted().status(),
                old.unredacted().reported().capacity() != new.unredacted().reported().capacity(),
                old.unredacted().reported().host_addresses()
                    != new.unredacted().reported().host_addresses(),
            )
        } else {
            (
                self.view()
                    .require_view::<Node>(node)?
                    .unredacted()
                    .status(),
                false,
                false,
            )
        };
        use NodeLifecycleStatus::*;
        if !matches!(held, MemberActive | MemberDraining) {
            return Err(Error::Denied);
        }
        if let Some(EntityView::Node(new)) = &item.value
            && !validation::reported_form(&new.unredacted().reported())
        {
            return Err(Error::Rule(Rule::NodeReportForm));
        }
        let accepted =
            self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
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

    pub(crate) fn submit_value(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
        seal: impl FnOnce(u64, &mut Secret) -> Result<CustodialSealed>,
    ) -> Result<Vec<MutationHeader>> {
        if link_author(op.header.author_kind) {
            return Err(Error::Denied);
        }
        let (secret, id) = match op.changes.as_slice() {
            [
                Change::Create(EntityView::Secret(v)),
                Change::Create(EntityView::SecretPlacement(p)),
            ] if v.unredacted().id() == 0 && p.unredacted().secret_id() == 0 => {
                (v, self.next_id(SECRET))
            }
            [
                Change::Update {
                    entity: EntityView::Secret(v),
                    ..
                },
                rest @ ..,
            ] if v.unredacted().id() != 0
                && rest.iter().all(|c| {
                    matches!(
                        c,
                        Change::Update {
                            entity: EntityView::Deployment(_) | EntityView::Ingress(_),
                            ..
                        }
                    )
                }) =>
            {
                (v, v.unredacted().id())
            }
            _ => return Err(Error::Rule(Rule::SecretValueShape)),
        };
        if secret.redacted().sealed().is_some() {
            return Err(Error::Rule(Rule::SecretValueShape));
        }
        distinct(&op.changes)?;
        authorize(self, &op)?;
        let mut secret = secret.owned();
        if let Some(Change::Create(placement)) = op.changes.get_mut(1) {
            placement.assign(id)?;
        }
        secret.redacted.sealed = Some(seal(id, &mut secret)?);
        secret.unredacted.id = id;
        let secret = EntityView::Secret(datamodel::views::of(&secret));
        match &mut op.changes[0] {
            Change::Create(v) | Change::Update { entity: v, .. } => *v = secret,
            _ => unreachable!(),
        }
        let delta = self.prepare_changes(op.changes)?;
        check_user_secret(&delta.items[0])?;
        // Only repinned workloads need scheduling. Ingress changes publish independently.
        let deployments: BTreeSet<_> = delta.items[1..]
            .iter()
            .filter(|item| item.header.entity_type == DEPLOYMENT)
            .map(|item| item.header.entity_id)
            .collect();
        let accepted =
            self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
        if !deployments.is_empty() {
            self.reconcile(deployments, BTreeSet::new())?;
        }
        Ok(accepted)
    }

    pub(crate) fn assign_ids(&self, changes: &mut [Change]) -> Result<()> {
        let mut next = BTreeMap::new();
        let mut pair = None;
        for change in changes {
            let previous = pair.take();
            if let Change::Create(v) = change {
                if is_placement(v.series()) || v.series() == USER_PROFILE {
                    let Some((series, id)) = previous else {
                        return Err(Error::Rule(Rule::NotWritable));
                    };
                    if series != v.series() {
                        return Err(Error::Rule(Rule::NotWritable));
                    }
                    v.assign(id)?;
                    continue;
                }
                let id = next
                    .entry(v.series())
                    .or_insert_with(|| self.next_id(v.series()));
                v.assign(*id)?;
                pair = if v.series() == USER {
                    Some((USER_PROFILE, *id))
                } else {
                    placement(v.series()).map(|s| (s, *id))
                };
                *id = id
                    .checked_add(1)
                    .ok_or(Error::Exhausted("ID space exhausted"))?;
            }
        }
        Ok(())
    }

    fn entity_writes(
        &mut self,
        caller: Option<crate::Caller>,
        mut op: Operation,
    ) -> Result<Vec<MutationHeader>> {
        self.assign_ids(&mut op.changes)?;
        let mut delta = self.prepare_changes(op.changes)?;
        if delta.items.len() != delta.last.len() {
            return Err(Error::Form(Form::EntityTwice));
        }
        validation::validate_entity_write_references(&delta)?;

        // Validate all claims before accepting the user write. Apply the
        // primary's consequences only if the complete proposal succeeds.
        let mut deployments = BTreeSet::new();
        let mut custody = crate::custody::Changes::default();
        let mut origin_changed = false;
        let mut claims = BTreeMap::new();
        let mut evicted = BTreeSet::new();
        for item in &mut delta.items {
            match (&item.before, &item.value) {
                (Some(EntityView::UserProfile(old)), Some(EntityView::UserProfile(new))) => {
                    self.check_rename(&op.header, old, new)?
                }
                (Some(EntityView::SystemConfig(old)), Some(EntityView::SystemConfig(new))) => {
                    origin_changed = old.unredacted().settings().auth().public_origin()
                        != new.unredacted().settings().auth().public_origin();
                }
                (Some(EntityView::Asset(old)), Some(EntityView::Asset(v)))
                    if old.content_id() == v.content_id() => {}
                (_, Some(EntityView::Asset(v))) => {
                    let claim = self.claim_asset(v.content_id(), caller.ok_or(Error::Denied)?)?;
                    if claims.insert(v.content_id(), claim).is_some() {
                        return Err(Error::Denied);
                    }
                }
                (_, Some(EntityView::Deployment(d))) | (Some(EntityView::Deployment(d)), None) => {
                    deployments.insert(d.unredacted().id());
                }
                (Some(EntityView::Node(old)), Some(EntityView::Node(new))) => {
                    validation::validate_operator_update(old, new, self.now)?;
                    if new.unredacted().status() == NodeLifecycleStatus::MemberEvicted
                        && old.unredacted().status() != new.unredacted().status()
                    {
                        evicted.insert(new.unredacted().id());
                    }
                }
                (None, Some(value @ EntityView::Space(space))) => {
                    self.validate_create(&op.header, value)?;
                    custody.created.push(space.id());
                }
                (Some(EntityView::Space(space)), None) => custody.deleted.push(space.id()),
                (None, Some(value)) => self.validate_create(&op.header, value)?,
                (Some(EntityView::Secret(_)), None) => check_user_secret(item)?,
                _ => {}
            }
        }
        let recheck = delta.affects(&[NODE, NODE_ACCESS_POLICY, INGRESS, SYSTEM_CONFIG]);
        let sources: Vec<_> = delta
            .items
            .iter()
            .filter(|item| item.header.entity_type == SOURCE)
            .map(|item| item.header.entity_id)
            .collect();
        let accepted =
            self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
        if recheck {
            deployments.extend(self.view().laws().deployments.dynamic());
        }
        for id in sources {
            deployments.extend(
                self.view()
                    .referring_to(SOURCE, id)
                    .filter_map(|(s, target)| (s == DEPLOYMENT).then_some(target)),
            );
        }
        if origin_changed {
            self.revoke_passkeys()?;
        }
        if !claims.is_empty() {
            let delta = self.prepare_changes(claims.into_values())?;
            self.apply(
                self.leader_header(crate::operations::system::ATTACH_ASSET_CONTENT),
                None,
                delta,
            )?;
        }
        for node in evicted {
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

    /// Revocation survives changing the origin back. Existing session keys
    /// also lose their authority through their now-revoked parent.
    fn revoke_passkeys(&mut self) -> Result<()> {
        let mut changes = vec![];
        for id in self.live_ids(USER_KEY) {
            let mut key = self.view().require::<UserKey>(id)?;
            if key.status == UserKeyStatus::Active
                && matches!(key.material, UserKeyMaterial::WebAuthnKey(_))
            {
                key.status = UserKeyStatus::Revoked;
                changes.push(self.put(key)?);
            }
        }
        if !changes.is_empty() {
            let delta = self.prepare_changes(changes)?;
            self.apply(
                self.leader_header(crate::operations::system::REVOKE_PASSKEYS),
                None,
                delta,
            )?;
        }
        Ok(())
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
        if let Some(EntityView::Secret(secret)) = value
            && secret
                .unredacted()
                .purpose()
                .is_some_and(SystemSecretPurpose::is_internal)
        {
            return Err(Error::Denied);
        }
    }
    Ok(())
}

fn distinct(changes: &[Change]) -> Result<()> {
    let mut keys = BTreeSet::new();
    for m in changes {
        let key = match m {
            Change::Update { entity, .. } => (entity.series(), entity.id()),
            Change::Delete {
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
        if let Change::Create(entity) = m {
            check_builtin(entity)?;
        }
        use datamodel::block::MutationKind::*;
        let (s, kind) = match m {
            Change::Create(v) if v.id() == 0 => (v.series(), Create),
            Change::Update { entity, .. } => (entity.series(), Update),
            Change::Delete { entity_type, .. } => (*entity_type as u32, Delete),
            Change::Create(_) => return Err(Error::Form(Form::Header)),
            Change::Clone { .. } => return Err(Error::Rule(Rule::NotWritable)),
        };
        if !writable(s, kind) {
            return Err(Error::Rule(Rule::NotWritable));
        }
    }
    distinct(&op.changes)
}

pub(crate) fn check_builtin(entity: &EntityView) -> Result<()> {
    match entity {
        EntityView::ClusterGrant(g) => hold(
            g.builtin() == ClusterGrantBuiltin::None,
            &law::CLUSTER_GRANT_BUILTIN_RESERVED,
        ),
        EntityView::ClusterGrantTemplate(t) => hold(
            t.builtin() == ClusterTemplateBuiltin::None,
            &law::CLUSTER_GRANT_TEMPLATE_BUILTIN_RESERVED,
        ),
        EntityView::SpaceGrantTemplate(t) => hold(
            t.builtin() == SpaceTemplateBuiltin::None,
            &law::SPACE_GRANT_TEMPLATE_BUILTIN_RESERVED,
        ),
        EntityView::NodeAccessPolicy(p) => hold(
            p.builtin() == NodeAccessBuiltin::None,
            &law::NODE_ACCESS_POLICY_BUILTIN_RESERVED,
        ),
        _ => Ok(()),
    }
}

pub(crate) fn writable(s: u32, kind: datamodel::block::MutationKind) -> bool {
    use datamodel::block::MutationKind::*;
    match s {
        INGRESS
        | SOURCE
        | DEPLOYMENT
        | SPACE
        | VAULT_DIRECTORY
        | ASSET_DIRECTORY
        | NETWORK_POLICY
        | DOMAIN_ALLOCATION
        | NODE_ACCESS_POLICY
        | CLUSTER_GRANT
        | CLUSTER_GRANT_TEMPLATE
        | SPACE_GRANT
        | SPACE_GRANT_TEMPLATE
        | SECRET_PLACEMENT
        | PLAIN_VALUE_PLACEMENT
        | ASSET_PLACEMENT
        | PLAIN_VALUE
        | ASSET
        | NODE_PROFILE
        | SPACE_SERVICE_ACCOUNT
        | CLUSTER_SERVICE_ACCOUNT => kind != Clone,
        USER_INVITE | NODE_INVITE | AGENT_INVITE | USER_RECOVERY => kind == Create,
        NODE | SYSTEM_CONFIG | USER_PROFILE => kind == Update,
        SECRET => kind == Delete,
        _ => false,
    }
}
