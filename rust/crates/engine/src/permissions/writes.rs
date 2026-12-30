//! Operations select their required permissions from the saved and requested
//! entities. All reads here precede the staging of this proposal.
use super::{Permissions, granted};
use crate::{
    Change, EntityView, Error, Operation, Result, WriteContext, deployments, series::*,
    submission::*,
};
use datamodel::entities::core::*;
use datamodel::operations::{CoreRecord, CoreView};
use datamodel::views::{core::*, unredacted as visible};
use std::{borrow::Borrow, collections::BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Write {
    Create,
    Update,
    Delete,
}

impl Permissions {
    pub(super) fn authorize(&self, w: &WriteContext<'_>, op: &Operation) -> Result<()> {
        match op.header.operation_id {
            USER_APPROVAL => {
                granted(self.is_cluster_admin())?;
                for m in &op.changes[1..] {
                    self.change(w, m, None)?;
                }
                Ok(())
            }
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
            DEPLOYMENT_MOVE | ASSET_MOVE | PLAIN_VALUE_MOVE | SECRET_MOVE => {
                let (position, clone) = op
                    .changes
                    .iter()
                    .enumerate()
                    .find_map(|(index, m)| match m {
                        Change::Clone { entity, .. } => Some((index, entity)),
                        _ => None,
                    })
                    .ok_or(Error::Denied)?;
                let placeholder = (1 << 52) + position as u64;
                for m in &op.changes {
                    self.change(w, m, Some((placeholder, clone)))?;
                }
                Ok(())
            }
            REVOKE_SESSION | REVOKE_AGENT_SESSION | REVOKE_USER_KEY => Ok(()), // Owner checked on the saved record.
            REVOKE_LINK => match op.changes.as_slice() {
                [Change::Update { entity, .. }] => granted(self.can_revoke_link(entity.series())),
                _ => Err(Error::Denied),
            },
            datamodel::operation_id::client::CREATE_INVITE
            | datamodel::operation_id::client::CREATE_RECOVERY
            | ENTITY_WRITES
            | SECRET_VALUE => {
                for m in &op.changes {
                    self.change(w, m, None)?;
                }
                Ok(())
            }
            _ => Err(Error::Denied),
        }
    }

    pub(crate) fn can_revoke_link(&self, series: u32) -> bool {
        match series {
            USER_INVITE | USER_RECOVERY => self.is_cluster_admin(),
            NODE_INVITE => {
                self.node(AuthzNodePermission::View) && self.node(AuthzNodePermission::Enrol)
            }
            AGENT_INVITE => true, // The owner is checked against the invite.
            _ => false,
        }
    }

    fn change(
        &self,
        w: &WriteContext<'_>,
        mutation: &Change,
        moved: Option<(u64, &EntityView)>,
    ) -> Result<()> {
        let saved = |series, id| w.current_view(series, id)?.ok_or(Error::Denied);
        let (before, after) = match mutation {
            Change::Create(e) => (None, Some(e)),
            Change::Update { entity: e, .. } => (Some(saved(e.series(), e.id())?), Some(e)),
            Change::Delete {
                entity_type, id, ..
            } => (Some(saved(*entity_type as u32, *id)?), None),
            Change::Clone { entity, .. } if moved.is_some() => (None, Some(entity)),
            Change::Clone { .. } => return Err(Error::Denied),
        };
        if moved.is_some()
            && matches!(before.as_ref().or(after),Some(EntityView::Secret(s)) if s.unredacted().space_id().is_none())
        {
            return Err(Error::Denied);
        }
        let changed = match (&before, after) {
            (Some(EntityView::Node(old)), Some(EntityView::Node(new))) => {
                old.redacted().profile() != new.redacted().profile()
            }
            _ => false,
        };
        let core = |e: &EntityView| e.core().ok_or(Error::Denied);
        self.authorize_change(
            before.as_ref().map(core).transpose()?.as_ref(),
            after.map(core).transpose()?.as_ref(),
            |s, id| match moved {
                Some((placeholder, value)) if value.series() == s && placeholder == id => {
                    core(value)
                }
                _ => w.access_record(s, id),
            },
            |node| {
                self.node_visible(w.space_ids().map(SpaceNumber), |space| {
                    w.view().can_run_on(node, space)
                })
            },
            changed,
        )
    }

    /// Both readers resolve the owner and dependencies against the saved state.
    /// Only a create takes its scope from the supplied value.
    pub(crate) fn authorize_change<V: Borrow<CoreView>>(
        &self,
        before: Option<&CoreView>,
        after: Option<&CoreView>,
        lookup: impl Fn(u32, u64) -> Result<V>,
        node_visible: impl FnOnce(&visible::NodeView<&[u8]>) -> Result<bool>,
        private_profile_changed: bool,
    ) -> Result<()> {
        let (write, target) = match (before, after) {
            (None, Some(new)) => (Write::Create, new),
            (Some(old), Some(_)) => (Write::Update, old),
            (Some(old), None) => (Write::Delete, old),
            (None, None) => return Err(Error::Malformed),
        };
        let existing = before.is_some();
        let id = target.id();
        granted(match target {
            CoreView::Whole(EntityView::Space(_)) => self.space(AuthzSpacePermission::Manage),
            CoreView::Whole(EntityView::ClusterGrant(g)) => {
                g.builtin() == ClusterGrantBuiltin::None && self.manages_access(None, existing)
            }
            CoreView::Whole(EntityView::ClusterGrantTemplate(t)) => {
                t.builtin() == ClusterTemplateBuiltin::None && self.manages_access(None, existing)
            }
            CoreView::Whole(EntityView::SpaceGrant(g)) => {
                self.manages_access(Some(g.space_id()), existing)
                    || !existing && self.recovers_space(g)
            }
            CoreView::Whole(EntityView::SpaceGrantTemplate(t)) => {
                t.builtin() == SpaceTemplateBuiltin::None
                    && self.manages_access(t.space_id(), existing)
            }
            CoreView::Whole(EntityView::Source(s)) => {
                let owner = s.space_id();
                if let Some(new) = after.map(Source::visible)
                    && new.credential().is_some()
                    && before
                        .is_none_or(|old| Source::visible(old).credential() != new.credential())
                {
                    granted(self.secret(AuthzSecretPermission::Reveal, owner.map(|s| s.0)))?;
                }
                match owner {
                    None => {
                        self.cluster_source(AuthzClusterSourcePermission::Manage)
                            && (!existing
                                || self.cluster_source(AuthzClusterSourcePermission::View))
                    }
                    Some(s) => {
                        self.space_source(AuthzSpaceSourcePermission::Manage, s.0)
                            && (!existing
                                || self.space_source(AuthzSpaceSourcePermission::View, s.0))
                    }
                }
            }
            CoreView::Whole(EntityView::SpaceServiceAccount(a)) => {
                use AuthzServiceAccountPermission as P;
                (!existing || self.service_account(P::View, a.space_id().0, Some(id)))
                    && self.service_account(P::Manage, a.space_id().0, existing.then_some(id))
            }
            CoreView::Whole(EntityView::ClusterServiceAccount(_)) => {
                use AuthzClusterServiceAccountPermission as P;
                (!existing || self.cluster_service_account(P::View, Some(id)))
                    && self.cluster_service_account(P::Manage, existing.then_some(id))
            }
            CoreView::Whole(EntityView::NodeAccessPolicy(_)) => {
                (!existing || self.node_access_policy(AuthzNodeAccessPolicyPermission::View))
                    && self.node_access_policy(AuthzNodeAccessPolicyPermission::Manage)
            }
            CoreView::Whole(EntityView::DomainAllocation(_)) => {
                (!existing || self.domain_allocation(AuthzDomainAllocationPermission::View))
                    && self.domain_allocation(AuthzDomainAllocationPermission::Manage)
            }
            CoreView::Whole(EntityView::NetworkPolicy(n)) => {
                (!existing
                    || self.network_policy(AuthzNetworkPolicyPermission::View, n.space_id().0))
                    && self.network_policy(AuthzNetworkPolicyPermission::Manage, n.space_id().0)
            }
            CoreView::NodeProfile(_) => {
                (!existing || self.cluster(AuthzClusterPermission::View))
                    && self.cluster(AuthzClusterPermission::Configure)
            }
            CoreView::NodeInvite(_) => self.node(AuthzNodePermission::Enrol),
            CoreView::UserInvite(_) | CoreView::Whole(EntityView::UserRecovery(_)) => {
                self.is_cluster_admin()
            }
            CoreView::SystemConfig(_) => {
                self.cluster(AuthzClusterPermission::View)
                    && self.cluster(AuthzClusterPermission::Configure)
            }
            // The owner checks for renames and agent invites run separately.
            CoreView::UserProfile(_) | CoreView::AgentSessionInvite(_) => true,
            CoreView::Node(n) => {
                let new = Node::visible(after.ok_or(Error::Denied)?);
                let old = n.as_ref();
                node_visible(&old)? && self.node_write(&old, &new, private_profile_changed)
            }
            CoreView::SecretPlacement(v) => self.secret_write(write, v.space_id().map(|s| s.0)),
            CoreView::PlainValuePlacement(v) => self.plain_value_write(write, v.space_id().0),
            CoreView::AssetPlacement(v) => self.asset_write(write, v.space_id().0),
            CoreView::PlainValue(v) => self.plain_value_write(write, v.space_id().0),
            CoreView::VaultDirectory(v) => {
                self.plain_value_write(write, v.space_id().0)
                    || self.secret_write(write, Some(v.space_id().0))
            }
            CoreView::Secret(v) => self.secret_write(write, v.space_id().map(|s| s.0)),
            CoreView::Whole(EntityView::Asset(v)) => self.asset_write(write, v.space_id().0),
            CoreView::AssetDirectory(v) => self.asset_write(write, v.space_id().0),
            CoreView::Deployment(d) => {
                use AuthzDeploymentPermission as P;
                let space = d.space_id().0;
                let permission = if write == Write::Delete {
                    P::Delete
                } else {
                    P::Write
                };
                granted(!existing || self.deployment(P::View, space, Some(id)))?;
                granted(self.deployment(permission, space, existing.then_some(id)))?;
                if let Some(new) = after.map(Deployment::visible) {
                    self.deployment_features(
                        before.map(Deployment::visible).as_ref(),
                        &new,
                        &lookup,
                    )?;
                } else if let Some(account) = d.spec().as_container().service_account()
                    && let ServiceAccountRefAccountView::ClusterServiceAccountId(id) =
                        account.account()
                {
                    granted(self.cluster_service_account(
                        AuthzClusterServiceAccountPermission::RunAs,
                        Some(id),
                    ))?;
                }
                true
            }
            CoreView::Whole(EntityView::Ingress(_)) => {
                for ingress in before.into_iter().chain(after).map(Ingress::visible) {
                    self.manage_ingress(&ingress, &lookup)?;
                }
                if let Some(pin) = after.and_then(|i| Ingress::visible(i).certificate_secret()) {
                    let secret = lookup(SECRET, pin.secret_id())?;
                    granted(self.secret(
                        AuthzSecretPermission::View,
                        Secret::visible(secret.borrow()).space_id().map(|s| s.0),
                    ))?;
                }
                true
            }
            _ => false,
        })
    }

    /// The writer compares the private profiles directly. The verifier
    /// compares the commitments that cover them.
    fn node_write(
        &self,
        before: &visible::NodeView<&[u8]>,
        after: &visible::NodeView<&[u8]>,
        private_profile_changed: bool,
    ) -> bool {
        use AuthzNodePermission as P;
        use NodeLifecycleStatus::*;
        self.node(match (before.status(), after.status()) {
            (EnrollmentRequested, to) if to != EnrollmentRequested => P::Enrol,
            (from, MemberEvicted) if from != MemberEvicted => P::Evict,
            _ => P::Update,
        }) && ((before.release() == after.release() && before.proxy() == after.proxy())
            || self.node(P::Upgrade))
            && ((!private_profile_changed && before.profile() == after.profile())
                || self.cluster(AuthzClusterPermission::Configure))
    }

    fn asset_write(&self, write: Write, space: u64) -> bool {
        use AuthzAssetPermission as P;
        match write {
            Write::Create => self.asset(P::Write, space),
            Write::Update => self.asset(P::View, space) && self.asset(P::Write, space),
            Write::Delete => self.asset(P::View, space) && self.asset(P::Delete, space),
        }
    }

    fn plain_value_write(&self, write: Write, space: u64) -> bool {
        use AuthzPlainValuePermission as P;
        match write {
            Write::Create => self.plain_value(P::Write, space),
            Write::Update => self.plain_value(P::View, space) && self.plain_value(P::Write, space),
            Write::Delete => self.plain_value(P::View, space) && self.plain_value(P::Delete, space),
        }
    }

    fn secret_write(&self, write: Write, space: Option<u64>) -> bool {
        use AuthzSecretPermission as P;
        match write {
            Write::Create => self.secret(P::Write, space),
            Write::Update => self.secret(P::View, space) && self.secret(P::Write, space),
            Write::Delete => self.secret(P::View, space) && self.secret(P::Delete, space),
        }
    }

    fn manage_ingress<V: Borrow<CoreView>>(
        &self,
        i: &IngressView<&[u8]>,
        lookup: &impl Fn(u32, u64) -> Result<V>,
    ) -> Result<()> {
        let target = i.deployment_id().ok_or(Error::Denied)?;
        let d = lookup(DEPLOYMENT, target)?;
        let space = Deployment::visible(d.borrow()).space_id();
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

    fn deployment_features<V: Borrow<CoreView>>(
        &self,
        saved: Option<&visible::DeploymentView<&[u8]>>,
        new: &visible::DeploymentView<&[u8]>,
        lookup: &impl Fn(u32, u64) -> Result<V>,
    ) -> Result<()> {
        self.visible_features(saved, new)?;
        let input = new.spec().as_container();
        if new.scheduling().running()
            || crate::sources::input_changed(input, saved.map(|d| d.spec().as_container()))
        {
            granted(self.source(
                AuthzSourcePermission::Use,
                new.space_id().0,
                input.source_ref().source_id(),
            ))?;
        }
        let mut refs = BTreeSet::new();
        deployments::pins(new.dependencies(), |s, id, _| {
            refs.insert((s, id));
        });
        for (s, id) in refs {
            let input = lookup(s, id)?;
            granted(match input.borrow() {
                CoreView::Secret(v) => {
                    self.secret(AuthzSecretPermission::View, v.space_id().map(|s| s.0))
                }
                CoreView::Whole(EntityView::Asset(v)) => {
                    self.asset(AuthzAssetPermission::View, v.space_id().0)
                }
                CoreView::PlainValue(v) => {
                    self.plain_value(AuthzPlainValuePermission::View, v.space_id().0)
                }
                _ => unreachable!(),
            })?;
        }
        let sources: BTreeSet<_> = new
            .dependencies()
            .volumes()
            .map(|m| m.deployment_id())
            .collect();
        for id in sources {
            let source = lookup(DEPLOYMENT, id)?;
            granted(self.deployment(
                AuthzDeploymentPermission::Write,
                Deployment::visible(source.borrow()).space_id().0,
                Some(id),
            ))?;
        }
        Ok(())
    }

    fn visible_features(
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
                granted(match account.account() {
                    ServiceAccountRefAccountView::SpaceServiceAccountId(id) => self
                        .service_account(
                            AuthzServiceAccountPermission::RunAs,
                            d.space_id().0,
                            Some(id),
                        ),
                    ServiceAccountRefAccountView::ClusterServiceAccountId(id) => self
                        .cluster_service_account(
                            AuthzClusterServiceAccountPermission::RunAs,
                            Some(id),
                        ),
                })?;
            }
        }
        Ok(())
    }
}

impl WriteContext<'_> {
    fn access_record(&self, series: u32, id: u64) -> Result<CoreView> {
        self.current_view(series, id)?
            .and_then(|e| e.core())
            .ok_or(Error::Denied)
    }

    pub(crate) fn check_rotation_access(
        &self,
        h: &datamodel::block::EventHeader,
        scope: datamodel::custody::Scope,
    ) -> Result<()> {
        use super::{Caller, State, Subject};
        use datamodel::block::{AuthorKind, EventHeaderSession};
        let subject = match (h.author_kind, &h.session) {
            (AuthorKind::User | AuthorKind::Agent, None) => Subject::User(h.author),
            (
                AuthorKind::SpaceServiceAccount | AuthorKind::ClusterServiceAccount,
                Some(EventHeaderSession::InstanceSessionId(id)),
            ) => {
                State::Writer(self)
                    .session(Caller::InstanceSession(*id), self.time())?
                    .0
            }
            _ => return Err(Error::Denied),
        };
        let p = Permissions::load(
            &State::Writer(self),
            subject,
            h.author_kind == AuthorKind::Agent,
        )?;
        granted(p.custody(AuthzCustodyPermission::Rotate, scope))
    }
}
