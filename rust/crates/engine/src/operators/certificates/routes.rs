use super::*;
use crate::{EntityView, delta::Delta, ingress::publishes};

impl WriteContext<'_> {
    pub(super) fn current_publisher(
        &self,
        name: &Hostname,
    ) -> Result<Option<(AcmeChallenge, u64)>> {
        let view = self.view();
        let Some(id) = view.laws().names.ingress(name) else {
            return Ok(None);
        };
        let i = view.require_view::<Ingress>(id)?;
        let i = i.as_ref();
        let (Some(method), Some(target)) = (i.acme_method(), i.deployment_id()) else {
            return Ok(None);
        };
        let d = view.require_view::<Deployment>(target)?;
        for id in view.listener_nodes(&d.unredacted())? {
            if publishes(&i, &view.require_view::<Node>(id)?.unredacted()) {
                return Ok(Some((method, id)));
            }
        }
        Ok(None)
    }

    fn collect_publications(
        view: &crate::View<'_>,
        node: u64,
        names: &mut BTreeSet<Hostname>,
    ) -> Result<()> {
        for id in view.laws().ingresses_on(node) {
            let i = view.require_view::<Ingress>(id)?;
            if i.as_ref().acme_method().is_some() {
                names.insert(Hostname(i.hostname().to_owned()));
            }
        }
        Ok(())
    }

    pub(crate) fn changed_publications(&self, delta: &Delta) -> Result<BTreeSet<Hostname>> {
        let mut names = BTreeSet::new();
        for item in &delta.items {
            match (&item.before, &item.value) {
                (_, Some(EntityView::Ingress(i))) | (Some(EntityView::Ingress(i)), None) => {
                    names.insert(Hostname(i.hostname().to_owned()));
                }
                (_, Some(EntityView::Instance(i)))
                    if (i.state() == InstanceTarget::RunServing)
                        != matches!(&item.before, Some(EntityView::Instance(old)) if old.state() == InstanceTarget::RunServing) =>
                {
                    let view = self.view_of(delta);
                    for id in view.laws().ingresses_for(i.deployment().deployment_id()) {
                        names.insert(Hostname(
                            view.require_view::<Ingress>(id)?.hostname().to_owned(),
                        ));
                    }
                }
                (Some(EntityView::Node(old)), Some(EntityView::Node(new)))
                    if old.unredacted().status() != new.unredacted().status()
                        || old.unredacted().reported().host_addresses()
                            != new.unredacted().reported().host_addresses() =>
                {
                    Self::collect_publications(
                        &self.view_of(delta),
                        new.unredacted().id(),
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
        let Some(member) = self.latest_view::<Node>(node)?.and_then(|row| row.value) else {
            return Ok(());
        };
        let public = member.unredacted();
        for id in self.indexes().laws.ingresses_on(node) {
            let Some(i) = self.latest_view::<Ingress>(id)?.and_then(|row| row.value) else {
                continue;
            };
            let i = i.as_ref();
            if !publishes(&i, &public) {
                continue;
            }
            if let Some(pin) = i.certificate_secret() {
                add(pin.owned(), None);
                continue;
            }
            if i.acme_method().is_none() {
                continue;
            }
            let name = Hostname(i.hostname().to_owned());
            let Some(host) = self.certificates.hosts.get(&name) else {
                continue;
            };
            for &id in host.attempts.iter().rev() {
                let a = self
                    .latest_view::<AcmeIssuanceAttempt>(id)?
                    .unwrap()
                    .value
                    .unwrap();
                if a.state() == Issued {
                    let cert = a.certificate().unwrap();
                    add(
                        cert.secret().to_owned_record()?,
                        Some(cert.certificate_chain().to_vec()),
                    );
                    break;
                }
            }
        }
        Ok(())
    }
}
