//! Operations select their required permissions from the saved and requested
//! entities. All reads here precede the staging of this proposal.
use super::Permissions;
use crate::{
    Entity, Error, Mutation, Operation, Result, View, WriteContext, deployments, series::*,
    submission::*,
};
use AuthzEntityKind as Kind;
use AuthzVerb as Verb;
use datamodel::entities::core::*;
use std::collections::BTreeSet;

impl Permissions {
    pub(super) fn authorize(&self, w: &WriteContext<'_>, op: &Operation) -> Result<()> {
        match op.header.operation_id {
            USER_APPROVAL | ASSET_MOVE | PLAIN_VALUE_MOVE | SECRET_MOVE => self.admin(),
            DEPLOYMENT_MOVE => {
                self.admin()?;
                // Leading grant edits retain their ordinary access and built-in checks.
                for change in op
                    .changes
                    .iter()
                    .take_while(|m| !matches!(m, Mutation::Clone { .. }))
                {
                    self.change(&w.view(), change)?;
                }
                Ok(())
            }
            datamodel::operation_id::client::GENERATE_SECRET => {
                let [Mutation::Create(Entity::Secret(s))] = op.changes.as_slice() else {
                    return Err(Error::Invalid("expected one generated secret"));
                };
                self.require(Verb::Create, Kind::Secret, s.space_id.0, 0)
            }
            VIEWED_UPDATES => {
                for m in &op.changes {
                    let Mutation::Update { entity, .. } = m else {
                        unreachable!()
                    };
                    match entity {
                        Entity::UserInvite(_) | Entity::UserRecovery(_) => self.admin()?,
                        Entity::NodeInvite(_) => {
                            self.require(Verb::View, Kind::Node, 0, 0)?;
                            self.require(Verb::Create, Kind::Node, 0, 0)?;
                        }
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
        if self.is_cluster_admin() {
            Ok(())
        } else {
            Err(Error::Denied)
        }
    }

    fn entity(&self, verb: Verb, kind: Kind, space: u64, id: u64) -> Result<()> {
        if verb != Verb::Create {
            self.require(Verb::View, kind, space, id)?;
        }
        self.require(verb, kind, space, id)
    }

    fn change(&self, view: &View<'_>, mutation: &Mutation) -> Result<()> {
        let (verb, after, series, id) = match mutation {
            Mutation::Create(e) => (Verb::Create, Some(e), e.series(), 0),
            Mutation::Update { entity: e, .. } => (Verb::Update, Some(e), e.series(), e.id()),
            Mutation::Delete {
                entity_type, id, ..
            } => (Verb::Delete, None, *entity_type as u32, *id),
            Mutation::Clone { .. } => return Err(Error::Denied),
        };
        // Resolve the previous owner before looking at any caller-supplied scope.
        let before = if verb == Verb::Create {
            None
        } else {
            Some(view.open.current_entity(series, id)?.ok_or(Error::Denied)?)
        };
        let value = before.as_ref().or(after).unwrap();
        match value {
            Entity::Space(_) => self.entity(verb, Kind::Space, id, id),
            Entity::Deployment(d) => {
                self.entity(verb, Kind::Deployment, d.space_id.0, id)?;
                if let Some(Entity::Deployment(new)) = after {
                    let saved = before.as_ref().map(|_| &**d);
                    self.deployment(view, saved, new)?;
                }
                Ok(())
            }
            Entity::Asset(a) => self.entity(verb, Kind::Asset, a.space_id.0, id),
            Entity::AssetDirectory(d) => self.entity(verb, Kind::Asset, d.space_id.0, 0),
            Entity::PlainValue(p) => self.entity(verb, Kind::PlainValue, p.space_id.0, id),
            Entity::Secret(s) => {
                self.entity(verb, Kind::Secret, s.space_id.0, id)?;
                if verb == Verb::Create {
                    self.require(Verb::Reveal, Kind::Secret, s.space_id.0, 0)?;
                }
                Ok(())
            }
            Entity::VaultDirectory(d) => {
                let allowed = |v| {
                    self.can(v, Kind::Secret, d.space_id.0, 0)
                        || self.can(v, Kind::PlainValue, d.space_id.0, 0)
                };
                if (verb == Verb::Create || allowed(Verb::View)) && allowed(verb) {
                    Ok(())
                } else {
                    Err(Error::Denied)
                }
            }
            Entity::AuthzGrant(g) => {
                if g.builtin != AuthzGrantBuiltin::None
                    || matches!(after, Some(Entity::AuthzGrant(g)) if g.builtin != AuthzGrantBuiltin::None)
                {
                    return Err(Error::Denied);
                }
                self.require(verb, Kind::Access, 0, id)
            }
            Entity::AuthzGrantTemplate(t) => {
                if t.builtin || matches!(after, Some(Entity::AuthzGrantTemplate(t)) if t.builtin) {
                    return Err(Error::Denied);
                }
                self.require(verb, Kind::Access, 0, id)
            }
            Entity::ServiceAccount(_) => self.entity(verb, Kind::ServiceAccount, 0, id),
            Entity::NodeAccessPolicy(_) => self.entity(verb, Kind::Access, 0, id),
            Entity::SpaceDomainPolicy(_) => self.entity(verb, Kind::DomainPolicy, 0, id),
            Entity::NodeProfile(_) => self.entity(verb, Kind::Cluster, 0, id),
            Entity::SystemConfig(_) => self.require(Verb::Update, Kind::Cluster, 0, 0),
            Entity::NodeInvite(_) => self.require(Verb::Create, Kind::Node, 0, 0),
            Entity::UserInvite(_) | Entity::UserRecovery(_) => self.admin(),
            Entity::AgentSessionInvite(_) => Ok(()), // validate_create checks human ownership.
            Entity::Node(old) => {
                use NodeLifecycleStatus::*;
                let Some(Entity::Node(new)) = after else {
                    return Err(Error::Denied);
                };
                if !self.node_visible(view, id)? {
                    return Err(Error::Denied);
                }
                let verb = match (old.status, new.status) {
                    (EnrollmentRequested, to) if to != EnrollmentRequested => Verb::Create,
                    (from, MemberEvicted) if from != MemberEvicted => Verb::Delete,
                    _ => Verb::Update,
                };
                self.require(verb, Kind::Node, 0, id)?;
                if old.software != new.software {
                    self.admin()?;
                }
                if old.profile != new.profile {
                    self.require(Verb::Update, Kind::Cluster, 0, 0)?;
                }
                Ok(())
            }
            Entity::NetworkPolicy(p) => {
                if before.is_some() {
                    self.network(view, p, false)?;
                }
                if let Some(Entity::NetworkPolicy(p)) = after {
                    self.network(view, p, true)?;
                }
                Ok(())
            }
            _ => Err(Error::Denied),
        }
    }

    fn network(&self, view: &View<'_>, p: &NetworkPolicy, proposed: bool) -> Result<()> {
        let space = |peer: &NetworkPolicyPeer| -> Result<u64> {
            match &peer.target {
                NetworkPolicyPeerTarget::SpacePeer(s) => Ok(s.space_id.0),
                NetworkPolicyPeerTarget::DeploymentPeer(d) => Ok(view
                    .latest::<Deployment>(d.deployment_id)?
                    .ok_or(Error::Denied)?
                    .space_id
                    .0),
            }
        };
        let destination = space(&p.destination)?;
        self.entity(Verb::Update, Kind::Space, destination, destination)?;
        if proposed && !self.space_visible(space(&p.source)?) {
            return Err(Error::Denied);
        }
        Ok(())
    }

    fn deployment(
        &self,
        view: &View<'_>,
        saved: Option<&Deployment>,
        new: &Deployment,
    ) -> Result<()> {
        for d in saved.into_iter().chain([new]) {
            let require = |verb| self.require(verb, Kind::Deployment, d.space_id.0, d.id);
            if !deployments::runtime(d).mounts.is_empty() {
                require(Verb::UseHostMounts)?;
            }
            let network = &d.spec.networking;
            if network.mode == NetworkingMode::Host {
                require(Verb::UseHostNetwork)?;
            } else if network.port_forwarding.iter().any(|p| p.host_port.0 < 1024)
                || network.ingress.iter().any(|route| {
                    matches!(&route.config, IngressConfig::TlsPassthroughConfig(t)
                        if t.host_port.is_some_and(|p| p.0 < 1024 && p.0 != 443))
                })
            {
                require(Verb::UsePrivilegedPorts)?;
            }
            if let Some(account) = d.spec.service_account {
                self.require(Verb::RunAs, Kind::ServiceAccount, 0, account)?;
            }
        }
        let mut refs = BTreeSet::new();
        deployments::pins(new, |s, id, _| {
            refs.insert((s, id));
        });
        if let Some(old) = saved {
            deployments::pins(old, |s, id, _| {
                refs.remove(&(s, id));
            });
        }
        for (s, id) in refs {
            let (kind, space) = match s {
                SECRET => (Kind::Secret, view.latest::<Secret>(id)?.map(|v| v.space_id)),
                ASSET => (Kind::Asset, view.latest::<Asset>(id)?.map(|v| v.space_id)),
                PLAIN_VALUE => (
                    Kind::PlainValue,
                    view.latest::<PlainValue>(id)?.map(|v| v.space_id),
                ),
                _ => unreachable!(),
            };
            self.require(Verb::View, kind, space.ok_or(Error::Denied)?.0, id)?;
        }
        Ok(())
    }
}
