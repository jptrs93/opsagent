//! Operations select their required permissions from the saved and requested
//! entities. All reads here precede the staging of this proposal.
use super::{Permissions, granted};
use crate::{
    Entity, Error, Mutation, Operation, Result, View, WriteContext, deployments, series::*,
    submission::*,
};
use datamodel::entities::core::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Write {
    Create,
    Update,
    Delete,
}

impl Permissions {
    pub(super) fn authorize(&self, w: &WriteContext<'_>, op: &Operation) -> Result<()> {
        match op.header.operation_id {
            USER_APPROVAL | DEPLOYMENT_MOVE | ASSET_MOVE | PLAIN_VALUE_MOVE => self.admin(),
            SECRET_MOVE => {
                self.admin()?;
                let Some(Mutation::Clone {
                    entity: Entity::Secret(secret),
                    ..
                }) = op.changes.first()
                else {
                    return Err(Error::Denied);
                };
                for m in &op.changes {
                    if let Mutation::Update {
                        entity: Entity::Ingress(i),
                        ..
                    } = m
                    {
                        // A move may only substitute a pin. Its destination
                        // has no ID yet, so check the clone's space directly.
                        let saved = w.view().require::<Ingress>(i.id)?;
                        self.manage_ingress(&w.view(), &saved)?;
                        granted(self.secret(
                            AuthzSecretPermission::View,
                            secret.unredacted.space_id.map(|s| s.0),
                        ))?;
                    }
                }
                Ok(())
            }
            VIEWED_UPDATES => {
                for m in &op.changes {
                    let Mutation::Update { entity, .. } = m else {
                        unreachable!()
                    };
                    match entity {
                        Entity::UserInvite(_) | Entity::UserRecovery(_) => self.admin()?,
                        Entity::NodeInvite(_) => granted(
                            self.node(AuthzNodePermission::View)
                                && self.node(AuthzNodePermission::Enrol),
                        )?,
                        // Ownership and transition rules live in viewed_updates.
                        Entity::User(_)
                        | Entity::AgentSession(_)
                        | Entity::UserSession(_)
                        | Entity::AgentSessionInvite(_) => {}
                        _ => return Err(Error::Denied),
                    }
                }
                Ok(())
            }
            datamodel::operation_id::client::CREATE_INVITE
            | datamodel::operation_id::client::CREATE_RECOVERY
            | ENTITY_WRITES
            | SECRET_PLACEMENT
            | SECRET_VALUE => {
                for m in &op.changes {
                    self.change(&w.view(), m)?;
                }
                Ok(())
            }
            _ => Err(Error::Denied),
        }
    }

    fn admin(&self) -> Result<()> {
        granted(self.is_cluster_admin())
    }

    fn change(&self, view: &View<'_>, mutation: &Mutation) -> Result<()> {
        let (write, after, series, id) = match mutation {
            Mutation::Create(e) => (Write::Create, Some(e), e.series(), 0),
            Mutation::Update { entity: e, .. } => (Write::Update, Some(e), e.series(), e.id()),
            Mutation::Delete {
                entity_type, id, ..
            } => (Write::Delete, None, *entity_type as u32, *id),
            Mutation::Clone { .. } => return Err(Error::Denied),
        };
        // Resolve the previous owner before looking at any caller-supplied scope.
        let before = if write == Write::Create {
            None
        } else {
            Some(view.open.current_entity(series, id)?.ok_or(Error::Denied)?)
        };
        self.entity(view, write, before.as_ref(), after)
    }

    fn entity(
        &self,
        view: &View<'_>,
        write: Write,
        before: Option<&Entity>,
        after: Option<&Entity>,
    ) -> Result<()> {
        use Write::*;
        let target = before.or(after).unwrap();
        let id = target.id();
        match target {
            Entity::Space(_) => granted(self.space(AuthzSpacePermission::Manage)),
            Entity::Ingress(_) => {
                for value in before.into_iter().chain(after) {
                    let Entity::Ingress(i) = value else {
                        return Err(Error::Denied);
                    };
                    self.manage_ingress(view, i)?;
                }
                if let Some(Entity::Ingress(i)) = after
                    && let Some(pin) = i.certificate_secret()
                {
                    let secret = view.latest::<Secret>(pin.secret_id)?.ok_or(Error::Denied)?;
                    granted(self.secret(
                        AuthzSecretPermission::View,
                        secret.unredacted.space_id.map(|s| s.0),
                    ))?;
                }
                Ok(())
            }
            Entity::Deployment(d) => {
                use AuthzDeploymentPermission as P;
                let space = d.unredacted.space_id.0;
                granted(match write {
                    Create => self.deployment(P::Write, space, None),
                    Update => [P::View, P::Write]
                        .into_iter()
                        .all(|p| self.deployment(p, space, Some(id))),
                    Delete => [P::View, P::Delete]
                        .into_iter()
                        .all(|p| self.deployment(p, space, Some(id))),
                })?;
                if let Some(Entity::Deployment(new)) = after {
                    self.deployment_features(view, before.map(|_| &**d), new)?;
                }
                Ok(())
            }
            Entity::Asset(a) => granted(self.asset_write(write, a.unredacted.space_id.0)),
            Entity::AssetDirectory(d) => granted(self.asset_write(write, d.unredacted.space_id.0)),
            Entity::PlainValue(p) => {
                granted(self.plain_value_write(write, p.unredacted.space_id.0))
            }
            Entity::Secret(s) => {
                granted(self.secret_write(write, s.unredacted.space_id.map(|s| s.0)))
            }
            Entity::VaultDirectory(d) => granted(
                self.secret_write(write, Some(d.unredacted.space_id.0))
                    || self.plain_value_write(write, d.unredacted.space_id.0),
            ),
            Entity::AuthzGrant(g) => {
                if g.builtin != AuthzGrantBuiltin::None
                    || matches!(after, Some(Entity::AuthzGrant(g)) if g.builtin != AuthzGrantBuiltin::None)
                {
                    return Err(Error::Denied);
                }
                use AuthzAccessPermission as P;
                granted((write == Create || self.access(P::View)) && self.access(P::Write))
            }
            Entity::AuthzGrantTemplate(t) => {
                if t.builtin || matches!(after, Some(Entity::AuthzGrantTemplate(t)) if t.builtin) {
                    return Err(Error::Denied);
                }
                granted(self.access(AuthzAccessPermission::Write))
            }
            Entity::ServiceAccount(_) => {
                use AuthzServiceAccountPermission as P;
                granted(match write {
                    Create => self.service_account(P::Manage, None),
                    Update | Delete => [P::View, P::Manage]
                        .into_iter()
                        .all(|p| self.service_account(p, Some(id))),
                })
            }
            Entity::NodeAccessPolicy(_) => {
                use AuthzNodeAccessPolicyPermission as P;
                granted(
                    (write == Create || self.node_access_policy(P::View))
                        && self.node_access_policy(P::Manage),
                )
            }
            Entity::SpaceDomainPolicy(_) => {
                use AuthzSpaceDomainPolicyPermission as P;
                granted(
                    (write == Create || self.space_domain_policy(P::View))
                        && self.space_domain_policy(P::Manage),
                )
            }
            Entity::NodeProfile(_) => {
                use AuthzClusterPermission as P;
                granted((write == Create || self.cluster(P::View)) && self.cluster(P::Configure))
            }
            Entity::SystemConfig(_) => {
                use AuthzClusterPermission as P;
                granted(self.cluster(P::View) && self.cluster(P::Configure))
            }
            Entity::NodeInvite(_) => granted(self.node(AuthzNodePermission::Enrol)),
            Entity::UserInvite(_) | Entity::UserRecovery(_) => self.admin(),
            Entity::AgentSessionInvite(_) => Ok(()), // validate_create checks human ownership.
            Entity::Node(old) => {
                use AuthzNodePermission as P;
                use NodeLifecycleStatus::*;
                let Some(Entity::Node(new)) = after else {
                    return Err(Error::Denied);
                };
                granted(self.node_visible(view, id)?)?;
                granted(
                    self.node(match (old.unredacted.status, new.unredacted.status) {
                        (EnrollmentRequested, to) if to != EnrollmentRequested => P::Enrol,
                        (from, MemberEvicted) if from != MemberEvicted => P::Evict,
                        _ => P::Update,
                    }),
                )?;
                if old.unredacted.release != new.unredacted.release
                    || old.unredacted.proxy() != new.unredacted.proxy()
                {
                    granted(self.node(P::Upgrade))?;
                }
                if old.unredacted.profile != new.unredacted.profile {
                    granted(self.cluster(AuthzClusterPermission::Configure))?;
                }
                Ok(())
            }
            Entity::NetworkPolicy(_) => {
                use AuthzNetworkPolicyPermission as P;
                granted(
                    (write == Create || self.network_policy(P::View))
                        && self.network_policy(P::Manage),
                )
            }
            _ => Err(Error::Denied),
        }
    }

    pub(crate) fn asset_write(&self, write: Write, space: u64) -> bool {
        use AuthzAssetPermission as P;
        match write {
            Write::Create => self.asset(P::Write, space),
            Write::Update => self.asset(P::View, space) && self.asset(P::Write, space),
            Write::Delete => self.asset(P::View, space) && self.asset(P::Delete, space),
        }
    }

    pub(crate) fn plain_value_write(&self, write: Write, space: u64) -> bool {
        use AuthzPlainValuePermission as P;
        match write {
            Write::Create => self.plain_value(P::Write, space),
            Write::Update => self.plain_value(P::View, space) && self.plain_value(P::Write, space),
            Write::Delete => self.plain_value(P::View, space) && self.plain_value(P::Delete, space),
        }
    }

    pub(crate) fn secret_write(&self, write: Write, space: Option<u64>) -> bool {
        use AuthzSecretPermission as P;
        match write {
            Write::Create => self.secret(P::Write, space),
            Write::Update => self.secret(P::View, space) && self.secret(P::Write, space),
            Write::Delete => self.secret(P::View, space) && self.secret(P::Delete, space),
        }
    }

    fn manage_ingress(&self, view: &View<'_>, i: &Ingress) -> Result<()> {
        let target = i.deployment_id().ok_or(Error::Denied)?;
        let d = view.latest::<Deployment>(target)?.ok_or(Error::Denied)?;
        self.ingress_in(i, d.unredacted.space_id, target)
    }

    pub(crate) fn ingress_in(&self, i: &Ingress, space: SpaceNumber, target: u64) -> Result<()> {
        use AuthzDeploymentPermission as P;
        let require = |p| granted(self.deployment(p, space.0, Some(target)));
        require(P::View)?;
        require(P::ManageIngress)?;
        if let IngressConfig::TlsPassthroughConfig(t) = &i.config
            && t.host_port.is_some_and(|p| p.0 < 1024 && p.0 != 443)
        {
            require(P::UsePrivilegedPorts)?;
        }
        Ok(())
    }

    fn deployment_features(
        &self,
        view: &View<'_>,
        saved: Option<&Deployment>,
        new: &Deployment,
    ) -> Result<()> {
        self.visible_features(saved.map(|d| &d.unredacted), &new.unredacted)?;
        let mut refs = BTreeSet::new();
        deployments::pins(&new.unredacted.dependencies, |s, id, _| {
            refs.insert((s, id));
        });
        for (s, id) in refs {
            let space = |space: Option<SpaceNumber>| space.ok_or(Error::Denied).map(|s| s.0);
            granted(match s {
                SECRET => self.secret(
                    AuthzSecretPermission::View,
                    view.latest::<Secret>(id)?
                        .ok_or(Error::Denied)?
                        .unredacted
                        .space_id
                        .map(|s| s.0),
                ),
                ASSET => self.asset(
                    AuthzAssetPermission::View,
                    space(view.latest::<Asset>(id)?.map(|v| v.unredacted.space_id))?,
                ),
                PLAIN_VALUE => self.plain_value(
                    AuthzPlainValuePermission::View,
                    space(
                        view.latest::<PlainValue>(id)?
                            .map(|v| v.unredacted.space_id),
                    )?,
                ),
                _ => unreachable!(),
            })?;
        }
        Ok(())
    }

    pub(crate) fn visible_features(
        &self,
        saved: Option<&datamodel::partitions::unredacted::Deployment>,
        new: &datamodel::partitions::unredacted::Deployment,
    ) -> Result<()> {
        use AuthzDeploymentPermission as P;
        for d in saved.into_iter().chain([new]) {
            let target = saved.map(|d| d.id);
            let require = |p| granted(self.deployment(p, d.space_id.0, target));
            if d.spec.as_container().uses_host_mounts {
                require(P::UseHostMounts)?;
            }
            let network = &d.spec.as_container().networking;
            if network.mode == NetworkingMode::Host {
                require(P::UseHostNetwork)?;
            } else if network.port_forwarding.iter().any(|p| p.host_port.0 < 1024) {
                require(P::UsePrivilegedPorts)?;
            }
            if let Some(account) = d.spec.as_container().service_account {
                granted(self.service_account(AuthzServiceAccountPermission::RunAs, Some(account)))?;
            }
        }
        Ok(())
    }
}
