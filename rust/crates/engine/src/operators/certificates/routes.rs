use super::*;
use crate::{Entity, delta::Delta, placement_node, publishes};

impl WriteContext<'_> {
    pub(super) fn current_publisher(
        &self,
        name: &Hostname,
    ) -> Result<Option<(AcmeChallenge, u64)>> {
        let view = self.view();
        let Some(id) = view.laws().names.ingress(name) else {
            return Ok(None);
        };
        let i = view.require::<Ingress>(id)?;
        let (Some(method), Some(target)) = (i.acme_method(), i.deployment_id()) else {
            return Ok(None);
        };
        let d = view.require::<Deployment>(target)?;
        let node = view.require::<Node>(placement_node(&d))?;
        Ok(publishes(&i, &node.unredacted).then_some((method, node.unredacted.id)))
    }

    fn collect_publications(
        view: &crate::View<'_>,
        node: u64,
        names: &mut BTreeSet<Hostname>,
    ) -> Result<()> {
        for id in view.laws().ingresses_on(node) {
            let i = view.require::<Ingress>(id)?;
            if i.acme_method().is_some() {
                names.insert(i.hostname);
            }
        }
        Ok(())
    }

    pub(crate) fn changed_publications(&self, delta: &Delta) -> Result<BTreeSet<Hostname>> {
        let mut names = BTreeSet::new();
        for item in &delta.items {
            match (&item.before, &item.value) {
                (_, Some(Entity::Ingress(i))) | (Some(Entity::Ingress(i)), None) => {
                    names.insert(i.hostname.clone());
                }
                (Some(Entity::Node(old)), Some(Entity::Node(new)))
                    if old.unredacted.status != new.unredacted.status
                        || old.unredacted.reported.host_addresses
                            != new.unredacted.reported.host_addresses =>
                {
                    Self::collect_publications(
                        &self.view_of(delta),
                        new.unredacted.id,
                        &mut names,
                    )?;
                }
                _ => {}
            }
        }
        Ok(names)
    }

    pub(crate) fn refresh_publications(&mut self, names: BTreeSet<Hostname>) -> Result<()> {
        for name in names {
            self.engine
                .certificates
                .hosts
                .entry(name.clone())
                .or_default();
            self.reschedule(&name)?;
        }
        Ok(())
    }

    pub(super) fn refresh_node(&mut self, node: u64) -> Result<()> {
        let mut names = BTreeSet::new();
        Self::collect_publications(&self.view(), node, &mut names)?;
        self.refresh_publications(names)
    }
}

impl Engine {
    /// Authorize only the current publisher. A pending renewal leaves the
    /// last issued certificate usable until the replacement is issued.
    pub(crate) fn published_certificates(
        &self,
        node: u64,
        mut add: impl FnMut(SecretRef, Option<Vec<u8>>),
    ) -> Result<()> {
        let Some(member) = self.latest::<Node>(node)?.and_then(|row| row.value) else {
            return Ok(());
        };
        for id in self.indexes().laws.ingresses_on(node) {
            let Some(i) = self.latest::<Ingress>(id)?.and_then(|row| row.value) else {
                continue;
            };
            if !publishes(&i, &member.unredacted) {
                continue;
            }
            if let Some(pin) = i.certificate_secret() {
                add(pin.clone(), None);
                continue;
            }
            if i.acme_method().is_none() {
                continue;
            }
            let Some(host) = self.certificates.hosts.get(&i.hostname) else {
                continue;
            };
            for &id in host.attempts.iter().rev() {
                let a = self
                    .latest::<AcmeIssuanceAttempt>(id)?
                    .unwrap()
                    .value
                    .unwrap();
                if a.state == Issued {
                    let cert = a.certificate.unwrap();
                    add(cert.secret, Some(cert.certificate_chain));
                    break;
                }
            }
        }
        Ok(())
    }
}
