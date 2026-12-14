use super::*;
use crate::deployments::{certificate, node};

pub fn addresses_match(listen: &IngressListen, host: &Node) -> bool {
    use IngressListenAddresses as Prefix;
    use NodeReportedHostAddresses as Address;
    if matches!(&listen.node, Some(IngressListenNode::SpecificNode(n)) if n.node_id != host.id) {
        return false;
    }
    let inventory = &host.reported.host_addresses;
    listen.addresses.is_empty()
        || listen.addresses.iter().any(|prefix| {
            if inventory.is_empty() {
                return match prefix {
                    Prefix::IPv4Prefix(p) => matches!(p.prefix_length, 0 | 32),
                    Prefix::IPv6Prefix(p) => matches!(p.prefix_length, 0 | 128),
                };
            }
            inventory.iter().any(|addr| match (prefix, addr) {
                (Prefix::IPv4Prefix(p), Address::IPv4Address(a)) => {
                    (u32::from_be_bytes(p.address.octets) ^ u32::from_be_bytes(a.octets))
                        .leading_zeros()
                        >= p.prefix_length.into()
                }
                (Prefix::IPv6Prefix(p), Address::IPv6Address(a)) => {
                    (u128::from_be_bytes(p.address.octets) ^ u128::from_be_bytes(a.octets))
                        .leading_zeros()
                        >= p.prefix_length.into()
                }
                _ => false,
            })
        })
}

impl CertificateManager {
    fn claim(&mut self, d: &Deployment, version: u32, current: bool, publishing: bool) {
        if d.spec.networking.mode != NetworkingMode::Virtual {
            return;
        }
        for route in &d.spec.networking.ingress {
            let IngressConfig::HttpsConfig(https) = &route.config else {
                continue;
            };
            let HttpsConfigCertSource::AcmeCertSource(acme) = certificate(https) else {
                continue;
            };
            self.deployments
                .entry(d.id)
                .or_default()
                .insert(route.hostname.clone());
            let host = self.hosts.entry(route.hostname.clone()).or_default();
            let (_, publishers) = host
                .claims
                .entry((current, version, d.id))
                .or_insert_with(|| (acme.challenge, BTreeSet::new()));
            if publishing {
                publishers.insert(node(d));
            }
        }
    }
}

impl WriteContext<'_> {
    fn take_routes(&mut self, id: u64) -> BTreeSet<Hostname> {
        let manager = &mut self.engine.certificates;
        let names = manager.deployments.remove(&id).unwrap_or_default();
        for name in &names {
            manager
                .hosts
                .get_mut(name)
                .unwrap()
                .claims
                .retain(|&(_, _, d), _| d != id);
        }
        names
    }

    pub(crate) fn clear_routes(&mut self, id: u64) -> Result<()> {
        for name in self.take_routes(id) {
            self.reschedule(&name)?;
        }
        Ok(())
    }

    /// Current routes select the method. Assigned instances also publish their
    /// pinned versions until they finish, including after deployment deletion.
    pub(crate) fn refresh_routes(
        &mut self,
        id: u64,
        current: Option<&Deployment>,
        version: PositiveU32,
        host: &Node,
        mut pins: BTreeSet<PositiveU32>,
    ) -> Result<()> {
        let mut names = self.take_routes(id);
        if let Some(d) = current {
            // As in the current projection, only the placement node is reachable.
            let publishes = pins.remove(&version)
                || d.spec.networking.ingress.iter().any(|route| {
                    route.listen.is_empty() || route.listen.iter().any(|l| addresses_match(l, host))
                });
            self.engine
                .certificates
                .claim(d, version.0, true, publishes);
        }
        for pin in pins {
            let d = self.view().pinned::<Deployment>(id, pin.0)?;
            self.engine.certificates.claim(&d, pin.0, false, true);
        }
        if let Some(current) = self.engine.certificates.deployments.get(&id) {
            names.extend(current.iter().cloned());
        }
        for name in names {
            self.reschedule(&name)?;
        }
        Ok(())
    }
}
