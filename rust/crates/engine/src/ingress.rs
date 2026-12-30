use crate::{LawIndexes, series::*};
use datamodel::entities::core::*;
use datamodel::views::{
    core::{
        IngressListenAddressesView, IngressListenNodeView, IngressListenView, IngressView,
        NodeReportedHostAddressesView,
    },
    unredacted::NodeView,
};
use std::{collections::BTreeSet, net::IpAddr};

pub fn ingress_pins(i: &IngressView<&[u8]>, mut add: impl FnMut(u32, u64, PositiveU32)) {
    if let Some(pin) = i.certificate_secret() {
        add(SECRET, pin.secret_id(), pin.version());
    }
}

pub(crate) fn listens_on(listen: &IngressListenView<&[u8]>, address: IpAddr) -> bool {
    listen.addresses().is_empty()
        || listen.addresses().any(|prefix| match (prefix, address) {
            (IngressListenAddressesView::IPv4Prefix(p), IpAddr::V4(a)) => {
                (u32::from_be_bytes(p.address().octets()) ^ u32::from(a)).leading_zeros()
                    >= p.prefix_length().into()
            }
            (IngressListenAddressesView::IPv6Prefix(p), IpAddr::V6(a)) => {
                (u128::from_be_bytes(p.address().octets()) ^ u128::from(a)).leading_zeros()
                    >= p.prefix_length().into()
            }
            _ => false,
        })
}

/// Resolve selectors on the target placement. An absent address means a
/// wildcard. A prefix with no matching reported address publishes nothing.
pub fn publish_addresses(i: &IngressView<&[u8]>, host: &NodeView<&[u8]>) -> Vec<Option<IpAddr>> {
    if !matches!(
        host.status(),
        NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
    ) {
        return vec![];
    }
    if i.listen().is_empty() {
        return vec![None];
    }
    let mut addresses = BTreeSet::new();
    for listen in i.listen() {
        if let Some(selector) = listen.node()
            && !matches!(selector, IngressListenNodeView::SpecificNode(n) if n.node_id() == host.id())
        {
            continue;
        }
        if listen.addresses().is_empty() {
            return vec![None];
        }
        for addr in host.reported().host_addresses() {
            let ip = match addr {
                NodeReportedHostAddressesView::IPv4Address(a) => IpAddr::from(a.octets()),
                NodeReportedHostAddressesView::IPv6Address(a) => IpAddr::from(a.octets()),
            };
            if listens_on(&listen, ip) {
                addresses.insert(Some(ip));
            }
        }
    }
    addresses.into_iter().collect()
}

pub fn publishes(i: &IngressView<&[u8]>, host: &NodeView<&[u8]>) -> bool {
    !publish_addresses(i, host).is_empty()
}

impl LawIndexes {
    pub(crate) fn ingresses_for(&self, deployment: u64) -> impl Iterator<Item = u64> + '_ {
        self.referring_to(DEPLOYMENT, deployment)
            .filter_map(|(s, id)| (s == INGRESS).then_some(id))
    }

    pub(crate) fn ingresses_on(&self, node: u64) -> impl Iterator<Item = u64> + '_ {
        self.deployments
            .deployments_on(node)
            .chain(self.deployments.serving_on(node))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .flat_map(move |id| self.ingresses_for(id))
    }
}
