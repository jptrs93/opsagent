//! Operations select their required permissions from the saved and requested
//! entities. All reads here precede the staging of this proposal.
use super::{Permissions, granted};
use crate::{
    Change, EntityView, Error, Operation, Result, View, WriteContext, deployments, series::*,
    submission::*,
};
use datamodel::entities::core::*;
use datamodel::views::{core::*, unredacted as visible};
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
            ROTATE_CUSTODIAL_KEYS => {
                let [Change::Create(EntityView::CustodialKey(k))] = op.changes.as_slice() else {
                    return Err(Error::Denied);
                };
                granted(self.custody(AuthzCustodyPermission::Rotate, k.as_ref().scope().into()))
            }
            ROTATE_GUARD_KEY => granted(self.custody(
                AuthzCustodyPermission::Rotate,
                datamodel::custody::Scope::Leader,
            )),
            SECRET_MOVE => {
                self.admin()?;
                let Some(Change::Clone {
                    entity: EntityView::Secret(secret),
                    ..
                }) = op.changes.first()
                else {
                    return Err(Error::Denied);
                };
                for m in &op.changes {
                    if let Change::Update {
                        entity: EntityView::Ingress(i),
                        ..
                    } = m
                    {
                        // A move may only substitute a pin. Its destination
                        // has no ID yet, so check the clone's space directly.
                        let saved = w.view().require_view::<Ingress>(i.id())?;
                        self.manage_ingress(&w.view(), &saved.as_ref())?;
                        granted(self.secret(
                            AuthzSecretPermission::View,
                            secret.unredacted().space_id().map(|s| s.0),
                        ))?;
                    }
                }
                Ok(())
            }
            REVOKE_SESSION | REVOKE_AGENT_SESSION | REVOKE_USER_KEY => Ok(()), // Owner checked on the saved record.
            REVOKE_LINK => match op.changes.as_slice() {
                [
                    Change::Update {
                        entity: EntityView::UserInvite(_) | EntityView::UserRecovery(_),
                        ..
                    },
                ] => self.admin(),
                [
                    Change::Update {
                        entity: EntityView::NodeInvite(_),
                        ..
                    },
                ] => granted(
                    self.node(AuthzNodePermission::View) && self.node(AuthzNodePermission::Enrol),
                ),
                [
                    Change::Update {
                        entity: EntityView::AgentSessionInvite(_),
                        ..
                    },
                ] => Ok(()),
                _ => Err(Error::Denied),
            },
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

    fn change(&self, view: &View<'_>, mutation: &Change) -> Result<()> {
        let (write, after, series, id) = match mutation {
            Change::Create(e) => (Write::Create, Some(e), e.series(), 0),
            Change::Update { entity: e, .. } => (Write::Update, Some(e), e.series(), e.id()),
            Change::Delete {
                entity_type, id, ..
            } => (Write::Delete, None, *entity_type as u32, *id),
            Change::Clone { .. } => return Err(Error::Denied),
        };
        // Resolve the previous owner before looking at any caller-supplied scope.
        use Write::*;
        let existing = write != Create;
        if existing && !view.exists(series, id) {
            return Err(Error::Denied);
        }
        match series {
            SPACE => granted(self.space(AuthzSpacePermission::Manage)),
            INGRESS => {
                if existing {
                    self.manage_ingress(view, &view.require_view::<Ingress>(id)?.as_ref())?;
                }
                if let Some(EntityView::Ingress(i)) = after {
                    let i = &i.as_ref();
                    self.manage_ingress(view, i)?;
                    if let Some(pin) = i.certificate_secret() {
                        let secret = view
                            .latest_view::<Secret>(pin.secret_id())?
                            .ok_or(Error::Denied)?;
                        granted(self.secret(
                            AuthzSecretPermission::View,
                            secret.unredacted().space_id().map(|s| s.0),
                        ))?;
                    }
                }
                Ok(())
            }
            DEPLOYMENT => {
                use AuthzDeploymentPermission as P;
                let prior = existing
                    .then(|| view.require_view::<Deployment>(id))
                    .transpose()?;
                let visible = prior.as_ref().map(|d| d.unredacted());
                let space = match (&visible, after) {
                    (Some(d), _) => d.space_id().0,
                    (None, Some(EntityView::Deployment(d))) => d.unredacted().space_id().0,
                    _ => unreachable!(),
                };
                granted(match write {
                    Create => self.deployment(P::Write, space, None),
                    Update => [P::View, P::Write]
                        .into_iter()
                        .all(|p| self.deployment(p, space, Some(id))),
                    Delete => [P::View, P::Delete]
                        .into_iter()
                        .all(|p| self.deployment(p, space, Some(id))),
                })?;
                if let Some(EntityView::Deployment(new)) = after {
                    self.deployment_features(view, visible.as_ref(), &new.unredacted())?;
                }
                Ok(())
            }
            ASSET | ASSET_DIRECTORY => {
                let space = match (write, after) {
                    (Create, Some(EntityView::Asset(a))) => a.unredacted().space_id(),
                    (Create, Some(EntityView::AssetDirectory(d))) => d.unredacted().space_id(),
                    _ if series == ASSET => view.require_view::<Asset>(id)?.unredacted().space_id(),
                    _ => view
                        .require_view::<AssetDirectory>(id)?
                        .unredacted()
                        .space_id(),
                };
                granted(self.asset_write(write, space.0))
            }
            PLAIN_VALUE => {
                let space = match (write, after) {
                    (Create, Some(EntityView::PlainValue(v))) => v.unredacted().space_id(),
                    _ => view.require_view::<PlainValue>(id)?.unredacted().space_id(),
                };
                granted(self.plain_value_write(write, space.0))
            }
            SECRET => {
                let space = match (write, after) {
                    (Create, Some(EntityView::Secret(s))) => s.unredacted().space_id(),
                    _ => view.require_view::<Secret>(id)?.unredacted().space_id(),
                };
                granted(self.secret_write(write, space.map(|s| s.0)))
            }
            VAULT_DIRECTORY => {
                let space = match (write, after) {
                    (Create, Some(EntityView::VaultDirectory(d))) => d.unredacted().space_id(),
                    _ => view
                        .require_view::<VaultDirectory>(id)?
                        .unredacted()
                        .space_id(),
                };
                granted(
                    self.secret_write(write, Some(space.0))
                        || self.plain_value_write(write, space.0),
                )
            }
            GRANT => {
                if existing
                    && view.require_view::<AuthzGrant>(id)?.builtin() != AuthzGrantBuiltin::None
                    || matches!(after, Some(EntityView::AuthzGrant(g)) if g.builtin() != AuthzGrantBuiltin::None)
                {
                    return Err(Error::Denied);
                }
                use AuthzAccessPermission as P;
                granted((write == Create || self.access(P::View)) && self.access(P::Write))
            }
            GRANT_TEMPLATE => {
                if existing && view.require_view::<AuthzGrantTemplate>(id)?.builtin()
                    || matches!(after, Some(EntityView::AuthzGrantTemplate(t)) if t.builtin())
                {
                    return Err(Error::Denied);
                }
                granted(self.access(AuthzAccessPermission::Write))
            }
            SERVICE_ACCOUNT => {
                use AuthzServiceAccountPermission as P;
                granted(match write {
                    Create => self.service_account(P::Manage, None),
                    Update | Delete => [P::View, P::Manage]
                        .into_iter()
                        .all(|p| self.service_account(p, Some(id))),
                })
            }
            NODE_ACCESS_POLICY => {
                use AuthzNodeAccessPolicyPermission as P;
                granted(
                    (write == Create || self.node_access_policy(P::View))
                        && self.node_access_policy(P::Manage),
                )
            }
            SPACE_DOMAIN_POLICY => {
                use AuthzSpaceDomainPolicyPermission as P;
                granted(
                    (write == Create || self.space_domain_policy(P::View))
                        && self.space_domain_policy(P::Manage),
                )
            }
            NODE_PROFILE => {
                use AuthzClusterPermission as P;
                granted((write == Create || self.cluster(P::View)) && self.cluster(P::Configure))
            }
            SYSTEM_CONFIG => {
                use AuthzClusterPermission as P;
                granted(self.cluster(P::View) && self.cluster(P::Configure))
            }
            NODE_INVITE => granted(self.node(AuthzNodePermission::Enrol)),
            USER_INVITE | USER_RECOVERY => self.admin(),
            USER => Ok(()), // check_rename verifies the owner and complete profile.
            AGENT_INVITE => Ok(()), // validate_create checks human ownership.
            NODE => {
                use AuthzNodePermission as P;
                use NodeLifecycleStatus::*;
                let Some(EntityView::Node(new)) = after else {
                    return Err(Error::Denied);
                };
                let saved = existing
                    .then(|| view.require_view::<Node>(id))
                    .transpose()?;
                let old = saved.as_ref().unwrap_or(new);
                let (was, is) = (old.unredacted(), new.unredacted());
                granted(self.node_visible(view, was.id())?)?;
                granted(self.node(match (was.status(), is.status()) {
                    (EnrollmentRequested, to) if to != EnrollmentRequested => P::Enrol,
                    (from, MemberEvicted) if from != MemberEvicted => P::Evict,
                    _ => P::Update,
                }))?;
                if was.release() != is.release() || was.proxy() != is.proxy() {
                    granted(self.node(P::Upgrade))?;
                }
                if was.profile() != is.profile()
                    || old.redacted().profile() != new.redacted().profile()
                {
                    granted(self.cluster(AuthzClusterPermission::Configure))?;
                }
                Ok(())
            }
            NETWORK_POLICY => {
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

    fn manage_ingress(&self, view: &View<'_>, i: &IngressView<&[u8]>) -> Result<()> {
        let target = i.deployment_id().ok_or(Error::Denied)?;
        let d = view
            .latest_view::<Deployment>(target)?
            .ok_or(Error::Denied)?;
        self.ingress_in(i, d.unredacted().space_id(), target)
    }

    pub(crate) fn ingress_in(
        &self,
        i: &IngressView<&[u8]>,
        space: SpaceNumber,
        target: u64,
    ) -> Result<()> {
        use AuthzDeploymentPermission as P;
        let require = |p| granted(self.deployment(p, space.0, Some(target)));
        require(P::View)?;
        require(P::ManageIngress)?;
        if let IngressConfigView::TlsPassthroughConfig(t) = i.config()
            && t.host_port().is_some_and(|p| p.0 < 1024 && p.0 != 443)
        {
            require(P::UsePrivilegedPorts)?;
        }
        Ok(())
    }

    fn deployment_features(
        &self,
        view: &View<'_>,
        saved: Option<&visible::DeploymentView<&[u8]>>,
        new: &visible::DeploymentView<&[u8]>,
    ) -> Result<()> {
        self.visible_features(saved, new)?;
        let mut refs = BTreeSet::new();
        deployments::pins_view(new.dependencies(), |s, id, _| {
            refs.insert((s, id));
        });
        for (s, id) in refs {
            let space = |space: Option<SpaceNumber>| space.ok_or(Error::Denied).map(|s| s.0);
            granted(match s {
                SECRET => self.secret(
                    AuthzSecretPermission::View,
                    view.latest_view::<Secret>(id)?
                        .ok_or(Error::Denied)?
                        .unredacted()
                        .space_id()
                        .map(|s| s.0),
                ),
                ASSET => self.asset(
                    AuthzAssetPermission::View,
                    space(
                        view.latest_view::<Asset>(id)?
                            .map(|v| v.unredacted().space_id()),
                    )?,
                ),
                PLAIN_VALUE => self.plain_value(
                    AuthzPlainValuePermission::View,
                    space(
                        view.latest_view::<PlainValue>(id)?
                            .map(|v| v.unredacted().space_id()),
                    )?,
                ),
                _ => unreachable!(),
            })?;
        }
        let sources: BTreeSet<u64> = new
            .dependencies()
            .volumes()
            .map(|m| m.deployment_id())
            .collect();
        for id in sources {
            let source = view.latest_view::<Deployment>(id)?.ok_or(Error::Denied)?;
            granted(self.deployment(
                AuthzDeploymentPermission::Write,
                source.unredacted().space_id().0,
                Some(id),
            ))?;
        }
        Ok(())
    }

    pub(crate) fn visible_features(
        &self,
        saved: Option<&visible::DeploymentView<&[u8]>>,
        new: &visible::DeploymentView<&[u8]>,
    ) -> Result<()> {
        use AuthzDeploymentPermission as P;
        for d in saved.into_iter().chain([new]) {
            let target = saved.map(|d| d.id());
            let require = |p| granted(self.deployment(p, d.space_id().0, target));
            let spec = d.spec().as_container();
            if spec.uses_host_mounts() {
                require(P::UseHostMounts)?;
            }
            let network = spec.networking();
            if network.mode() == NetworkingMode::Host {
                require(P::UseHostNetwork)?;
            } else if network.port_forwarding().any(|p| p.host_port().0 < 1024) {
                require(P::UsePrivilegedPorts)?;
            }
            if let Some(account) = spec.service_account() {
                granted(self.service_account(AuthzServiceAccountPermission::RunAs, Some(account)))?;
            }
        }
        Ok(())
    }
}

impl Permissions {
    // During replay the live grant index does not include earlier writes
    // in the block. Resolve the same selectors against the replay state.
    pub(crate) fn grant_rules(
        subject: super::Subject,
        g: &AuthzGrant,
        rules: &mut Vec<AuthzRule>,
        expand: impl FnOnce(&AuthzTemplateGrant) -> Result<Vec<AuthzRule>>,
    ) -> Result<()> {
        use super::Subject;
        let applies = match (subject, &g.users) {
            (Subject::User(id), AuthzGrantUsers::AuthzAllUsers(a)) => !a.excluding.contains(&id),
            (Subject::User(id), AuthzGrantUsers::AuthzExactUsers(a)) => a.users.contains(&id),
            (Subject::ServiceAccount(id), AuthzGrantUsers::AuthzExactServiceAccounts(a)) => {
                a.service_accounts.contains(&id)
            }
            _ => false,
        };
        if applies && !g.disabled {
            match &g.grant {
                AuthzGrantGrant::AuthzRules(r) => rules.extend_from_slice(&r.rules),
                AuthzGrantGrant::AuthzTemplateGrant(t) => rules.extend(expand(t)?),
            }
        }
        Ok(())
    }
}

impl WriteContext<'_> {
    pub(crate) fn check_rotation_access(
        &self,
        h: &datamodel::block::EventHeader,
        scope: datamodel::custody::Scope,
    ) -> Result<()> {
        use super::{Caller, State, Subject};
        use datamodel::block::{AuthorKind, EventHeaderSession};
        let subject = match (h.author_kind, &h.session) {
            (AuthorKind::User | AuthorKind::Agent, None) => Subject::User(h.author),
            (AuthorKind::ServiceAccount, Some(EventHeaderSession::InstanceSessionId(id))) => {
                State::Writer(self)
                    .session(Caller::InstanceSession(*id), self.time())?
                    .0
            }
            _ => return Err(Error::Denied),
        };
        let view = self.view();
        let mut rules = vec![];
        for id in self.live_ids(GRANT) {
            Permissions::grant_rules(subject, &view.require(id)?, &mut rules, |t| {
                super::grants::expand(&view.require(t.template_id)?, t)
            })?;
        }
        let p = Permissions::resolved(subject, h.author_kind == AuthorKind::Agent, rules, |id| {
            Ok(view
                .require_view::<Deployment>(id)?
                .unredacted()
                .space_id()
                .0)
        })?;
        granted(p.custody(AuthzCustodyPermission::Rotate, scope))
    }
}
