//! The grants, templates, policies and deployment dependency declarations
//! are all public. Resolve them against the pre-write state, including denies.
use super::proof::require;
use super::*;
use crate::permissions::{Permissions, Subject};
use datamodel::block::MutationKind::*;

impl CoreVerifier {
    pub(super) fn has_admin(&self) -> Result<bool> {
        let approved = || {
            self.all::<User>().filter(|u| {
                matches!(
                    u.status(),
                    UserStatus::Active | UserStatus::RecoveringLocked
                )
            })
        };
        for g in self.all::<ClusterGrant>() {
            if !crate::permissions::grants::gives_administration(&g, |id| {
                Ok(self
                    .get::<ClusterGrantTemplate>(id)?
                    .spec()
                    .to_owned_record()?)
            })? {
                continue;
            }
            let selects = match g.subjects() {
                ClusterGrantSubjectsView::AuthzExactClusterServiceAccounts(_) => false,
                ClusterGrantSubjectsView::AuthzExactUsers(v) => {
                    approved().any(|u| v.users().contains(&u.id()))
                }
                ClusterGrantSubjectsView::AuthzAllUsers(v) => {
                    approved().any(|u| !v.excluding().contains(&u.id()))
                }
            };
            if selects {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn permissions(&self, subject: Subject, delegated: bool) -> Result<Permissions> {
        Permissions::from_grants(
            subject,
            delegated,
            self.all::<ClusterGrant>().map(Ok),
            self.all::<SpaceGrant>().map(Ok),
            |id| self.get::<ClusterGrantTemplate>(id),
            |id| self.get::<SpaceGrantTemplate>(id),
        )
    }

    fn can_run(&self, node: &visible::NodeView<&[u8]>, space: SpaceNumber) -> Result<bool> {
        crate::policies::can_run(node, space, self.all::<NodeAccessPolicy>().map(Ok))
    }

    pub(super) fn can_host(&self, node: u64, d: &visible::DeploymentView<&[u8]>) -> Result<()> {
        let privileged = self
            .all::<Ingress>()
            .any(|i| i.deployment_id() == Some(d.id()) && crate::policies::privileged(&i));
        require(crate::policies::can_host(
            &self.get::<Node>(node)?,
            d,
            privileged,
            || self.all::<NodeAccessPolicy>().map(Ok),
        )?)
    }

    pub(super) fn check_policy(&self, key: Key) -> Result<()> {
        let Some(value) = self.rows[&key].value.as_ref() else {
            return Ok(());
        };
        match value {
            CoreView::Deployment(d) => {
                if let Some(node) = deployments::node(&d.as_ref()) {
                    self.can_host(node, &d.as_ref())?;
                }
                Ok(())
            }
            CoreView::Whole(EntityView::Instance(i))
                if crate::resources::wants_running(i.state()) =>
            {
                let d = self.rows[&key]
                    .assignment
                    .as_ref()
                    .ok_or(Error::Malformed)?;
                self.can_host(i.node_id(), &d.as_ref())
            }
            CoreView::Whole(EntityView::Ingress(i)) => {
                let target = i.as_ref().deployment_id().ok_or(Error::Malformed)?;
                let d = self.get::<Deployment>(target)?;
                if let Some(node) = deployments::node(&d) {
                    self.can_host(node, &d)?;
                } else {
                    for instance in self.all::<Instance>().filter(|a| {
                        a.deployment().deployment_id() == target
                            && a.state() == InstanceTarget::RunServing
                    }) {
                        self.can_host(instance.node_id(), &d)?;
                    }
                }
                let space = d.space_id();
                require(crate::policies::can_publish(
                    space,
                    i.hostname(),
                    self.all::<DomainAllocation>().map(Ok),
                )?)
            }
            _ => Ok(()),
        }
    }

    pub(super) fn check_policies(&self, changes: &BTreeSet<Key>) -> Result<()> {
        let placement = changes.iter().any(|k| k.0 == NODE_ACCESS_POLICY);
        let domain = changes.iter().any(|k| k.0 == DOMAIN_ALLOCATION);
        if domain {
            crate::policies::exclusive(self.all::<DomainAllocation>().map(Ok))?;
        }
        for &k in changes {
            self.check_policy(k)?;
        }
        for (s, changed) in [
            (DEPLOYMENT, placement),
            (INSTANCE, placement),
            (INGRESS, domain),
        ] {
            if changed {
                for (&k, _) in self.rows.range((s, 0)..=(s, u64::MAX)) {
                    self.check_policy(k)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn authorized_change(&self, p: &Permissions, m: &CoreMutation) -> Result<()> {
        self.authorized_move(p, m, None)
    }

    pub(super) fn authorized_move(
        &self,
        p: &Permissions,
        m: &CoreMutation,
        moved: Option<(Key, &CoreView)>,
    ) -> Result<()> {
        let h = &m.header;
        let key = (h.entity_type, h.entity_id);
        let before = match h.kind {
            Create => None,
            Update | Delete => Some(self.live(key)?),
            Clone if moved.is_some() => None,
            Clone => return Err(Error::Denied),
        };
        let after = value(m)?;
        if moved.is_some()
            && matches!(before.or(after.as_ref()),Some(CoreView::Secret(s)) if s.space_id().is_none())
        {
            return Err(Error::Denied);
        }
        let changed = h.entity_type == NODE && self.rows[&key].parts != m.commitments;
        p.authorize_change(
            before,
            after.as_ref(),
            |s, id| match moved {
                Some((key, clone)) if key == (s, id) => Ok(clone),
                _ => self.live((s, id)),
            },
            |node| {
                p.node_visible(self.all::<Space>().map(|s| s.id()), |space| {
                    self.can_run(node, space)
                })
            },
            changed,
        )
    }
}
