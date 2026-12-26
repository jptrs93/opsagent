//! Publication is independent of instance lifetime and deployment versions.
use super::*;
use crate::ingress::listens_on_view;
use datamodel::views::{
    Items,
    core::{
        DeploymentView, IngressConfigView, IngressListenAddressesView, IngressListenNodeView,
        IngressListenView, IngressView, ListenAddressView,
    },
};

pub(crate) fn change(i: &IngressView, before: Option<&IngressView>) -> Result<()> {
    policies::hostname(i.hostname())?;
    hold(
        before.is_none_or(|old| old.hostname() == i.hostname()),
        &law::INGRESS_HOSTNAME_FIXED,
    )?;
    for listen in i.listen() {
        hold(
            distinct(&listen.addresses().collect::<Vec<_>>()),
            &law::INGRESS_LISTEN_ADDRESSES_DISTINCT,
        )?;
        for address in listen.addresses() {
            match address {
                IngressListenAddressesView::IPv4Prefix(p) => deployment::ipv4_prefix_view(&p)?,
                IngressListenAddressesView::IPv6Prefix(p) => deployment::ipv6_prefix_view(&p)?,
            }
        }
    }
    match i.config() {
        IngressConfigView::TlsPassthroughConfig(t) => {
            if let Some(host) = t.host_port() {
                port(host)?;
                hold(
                    !matches!(host.0, 53 | 80),
                    &law::TLS_PASSTHROUGH_CONFIG_HOST_PORT_NOT_RESERVED,
                )?;
            }
            port(t.target().container_port())?;
        }
        IngressConfigView::HttpsConfig(h) => {
            let id = i
                .as_ref()
                .deployment_id()
                .ok_or(Error::Law(&law::HTTPS_CONFIG_ROUTES_REQUIRED))?;
            let mut paths = HashSet::new();
            for r in h.routes() {
                hold(
                    r.target().deployment_id() == id,
                    &law::HTTPS_CONFIG_SINGLE_DEPLOYMENT,
                )?;
                port(r.target().container_port())?;
                hold(
                    deployment::path_prefix(r.path_prefix()),
                    &law::HTTPS_ROUTE_PATH_PREFIX_NORMAL,
                )?;
                hold(
                    paths.insert(r.path_prefix()),
                    &law::HTTPS_CONFIG_DISTINCT_PREFIXES,
                )?;
                if let Some(limit) = r.max_request_body_bytes() {
                    positive_u64(limit)?;
                }
                if let Some(interval) = r.flush_interval_ms() {
                    positive(interval)?;
                }
            }
        }
    }
    Ok(())
}

// The proxy sees the port after DNAT. It cannot recover the original
// destination address, so every name sharing a socket must bind alike.
pub(crate) fn selectors(i: &Ingress) -> HashSet<&IngressListenAddresses> {
    listen_selectors(&i.listen)
}

fn listen_selectors(listen: &[IngressListen]) -> HashSet<&IngressListenAddresses> {
    if listen.iter().any(|l| l.addresses.is_empty()) {
        return HashSet::new();
    }
    listen.iter().flat_map(|l| &l.addresses).collect()
}

fn selectors_view(i: &IngressView) -> HashSet<(bool, &[u8])> {
    if i.listen().any(|l| l.addresses().is_empty()) {
        return HashSet::new();
    }
    i.listen()
        .flat_map(|l| l.addresses())
        .map(|a| match a {
            IngressListenAddressesView::IPv4Prefix(p) => (true, p.bytes()),
            IngressListenAddressesView::IPv6Prefix(p) => (false, p.bytes()),
        })
        .collect()
}

fn stored_ports(i: &IngressView) -> impl Iterator<Item = Port> {
    let (first, second) = match i.config() {
        IngressConfigView::HttpsConfig(_) => (Port(443), Some(Port(80))),
        IngressConfigView::TlsPassthroughConfig(t) => (t.host_port().unwrap_or(Port(443)), None),
    };
    std::iter::once(first).chain(second)
}

pub(crate) fn placement(i: &Ingress, node: u64) -> Result<()> {
    for listen in &i.listen {
        match &listen.node {
            None => {}
            Some(IngressListenNode::SpecificNode(n)) => {
                hold(n.node_id == node, &law::INGRESS_LOCAL_LISTENER)?
            }
            Some(_) => return Err(Error::Law(&law::INGRESS_LISTEN_PLACEMENT_ONLY)),
        }
    }
    Ok(())
}

pub(crate) fn placement_view(i: &IngressView, node: u64) -> Result<()> {
    for listen in i.listen() {
        match listen.node() {
            None => {}
            Some(IngressListenNodeView::SpecificNode(n)) => {
                hold(n.node_id() == node, &law::INGRESS_LOCAL_LISTENER)?
            }
            Some(_) => return Err(Error::Law(&law::INGRESS_LISTEN_PLACEMENT_ONLY)),
        }
    }
    Ok(())
}

pub(super) fn stored_listeners(i: &IngressView, held: &[ListenAddressView<&[u8]>]) -> Result<()> {
    validate_listeners(stored_ports(i), i.listen(), held)
}

fn validate_listeners(
    ports: impl Iterator<Item = Port>,
    listen: Items<'_, IngressListen>,
    held: &[ListenAddressView<&[u8]>],
) -> Result<()> {
    for listener in ports.flat_map(|p| held.iter().filter(move |l| l.port() == p)) {
        // An unspecified address holds every address of its family.
        let reaches = |l: IngressListenView<&[u8]>| -> Result<bool> {
            Ok(match listener.ip() {
                None => true,
                Some(ip) if ip.is_unspecified() => {
                    l.addresses().is_empty()
                        || l.addresses().any(|a| {
                            matches!(a, IngressListenAddressesView::IPv4Prefix(_)) == ip.is_ipv4()
                        })
                }
                Some(ip) => listens_on_view(&l, ip),
            })
        };
        let mut reached = listen.is_empty();
        for l in &listen {
            reached = reached || reaches(l)?;
        }
        hold(
            !reached,
            &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
        )?;
    }
    Ok(())
}

pub(super) fn validate(
    view: &View<'_>,
    i: &IngressView,
    previous: Option<&IngressView>,
) -> Result<()> {
    let id = i
        .as_ref()
        .deployment_id()
        .ok_or(Error::Law(&law::HTTPS_CONFIG_ROUTES_REQUIRED))?;
    let saved = view.open.view();
    require_live(&saved, DEPLOYMENT, id)?;
    let d = view.require_view::<Deployment>(id)?;
    let visible = d.unredacted();
    let space = visible.space_id();
    let datamodel::views::unredacted::DeploymentSpecView::ContainerSpec(spec) = visible.spec();
    if let Some(old) = previous
        && let Some(prior) = old.as_ref().deployment_id()
        && saved
            .require_view::<Deployment>(prior)?
            .unredacted()
            .space_id()
            != space
    {
        return Err(Error::Law(&law::INGRESS_SPACE_FIXED));
    }
    hold(
        spec.networking().mode() == NetworkingMode::Virtual,
        &law::INGRESS_TARGET_VIRTUAL_TARGET,
    )?;
    hold(
        view.can_publish(space, i.hostname())?,
        &law::DEPLOYMENT_AND_SCHEDULING_PUBLISHED_HOSTNAMES_ALLOWED,
    )?;
    if let Some(pin) = i.as_ref().certificate_secret() {
        require_live(view, SECRET, pin.secret_id())?;
        hold(
            pinned_space(view, SECRET, pin.secret_id(), pin.version())?
                .is_some_and(|target| deployment::in_reach(space, target)),
            &law::INGRESS_CERTIFICATE_IN_REACH,
        )?;
    }
    let node = deployments::scheduled_node(&visible.scheduling());
    placement_view(i, node)?;
    hold(
        !i.as_ref().host_ports().any(|port| {
            view.laws()
                .deployments
                .forward_owner(&(node, PortForwardProtocol::Tcp, port))
                .is_some()
        }),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    )?;
    let selected = selectors_view(i);
    for other in view
        .laws()
        .ingresses_on(node)
        .filter(|&other| other != i.id())
    {
        let peer = view.require_view::<Ingress>(other)?;
        if stored_ports(&peer).any(|port| i.as_ref().host_ports().any(|p| p == port)) {
            hold(
                selectors_view(&peer) == selected,
                &law::INGRESS_SHARED_PORT_SELECTORS,
            )?;
        }
    }
    if control_node(view, node)
        && let Some(config) = view.latest_view::<SystemConfig>(1)?
        && let Some(held) = super::stored_listeners(&config)
    {
        validate_listeners(i.as_ref().host_ports(), i.listen(), &held)?;
    }
    Ok(())
}

pub(super) fn validate_deployment(
    view: &View<'_>,
    d: &DeploymentView,
    previous: Option<&DeploymentView>,
) -> Result<()> {
    let network = d.unredacted().spec().as_container().networking();
    hold(
        network.mode() == NetworkingMode::Virtual
            || view
                .laws()
                .ingresses_for(d.unredacted().id())
                .next()
                .is_none(),
        &law::INGRESS_TARGET_VIRTUAL_TARGET,
    )?;
    if previous.is_some_and(|old| {
        old.unredacted()
            .spec()
            .as_container()
            .networking()
            .port_forwarding()
            == network.port_forwarding()
    }) {
        return Ok(());
    }
    let tcp: HashSet<_> = network
        .port_forwarding()
        .filter(|f| f.protocol() == PortForwardProtocol::Tcp)
        .map(|f| f.host_port())
        .collect();
    if !tcp.is_empty() {
        for id in view.laws().ingresses_on(deployments::node_view(d)) {
            hold(
                !stored_ports(&view.require_view::<Ingress>(id)?).any(|p| tcp.contains(&p)),
                &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
            )?;
        }
    }
    Ok(())
}
