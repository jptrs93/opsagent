//! Publication is independent of instance lifetime and deployment versions.
use super::*;
use crate::ingress::listens_on;

pub(crate) fn change(i: &Ingress, before: Option<&Ingress>) -> Result<()> {
    policies::hostname(&i.hostname.0)?;
    hold(
        before.is_none_or(|old| old.hostname == i.hostname),
        &law::INGRESS_HOSTNAME_FIXED,
    )?;
    for listen in &i.listen {
        hold(
            distinct(&listen.addresses),
            &law::INGRESS_LISTEN_ADDRESSES_DISTINCT,
        )?;
        for address in &listen.addresses {
            match address {
                IngressListenAddresses::IPv4Prefix(p) => deployment::ipv4_prefix(p)?,
                IngressListenAddresses::IPv6Prefix(p) => deployment::ipv6_prefix(p)?,
            }
        }
    }
    match &i.config {
        IngressConfig::TlsPassthroughConfig(t) => {
            if let Some(host) = t.host_port {
                port(host)?;
                hold(
                    !matches!(host.0, 53 | 80),
                    &law::TLS_PASSTHROUGH_CONFIG_HOST_PORT_NOT_RESERVED,
                )?;
            }
            port(t.target.container_port)?;
        }
        IngressConfig::HttpsConfig(h) => {
            let id = i
                .deployment_id()
                .ok_or(Error::Law(&law::HTTPS_CONFIG_ROUTES_REQUIRED))?;
            let mut paths = HashSet::new();
            for r in &h.routes {
                hold(
                    r.target.deployment_id == id,
                    &law::HTTPS_CONFIG_SINGLE_DEPLOYMENT,
                )?;
                port(r.target.container_port)?;
                hold(
                    deployment::path_prefix(&r.path_prefix),
                    &law::HTTPS_ROUTE_PATH_PREFIX_NORMAL,
                )?;
                hold(
                    paths.insert(&r.path_prefix),
                    &law::HTTPS_CONFIG_DISTINCT_PREFIXES,
                )?;
                if let Some(limit) = r.max_request_body_bytes {
                    positive_u64(limit)?;
                }
                if let Some(interval) = r.flush_interval_ms {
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
    if i.listen.iter().any(|l| l.addresses.is_empty()) {
        return HashSet::new();
    }
    i.listen.iter().flat_map(|l| &l.addresses).collect()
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

pub(super) fn validate_listeners(i: &Ingress, held: &[&ListenAddress]) -> Result<()> {
    for listener in held {
        // An unspecified address holds every address of its family.
        let reaches = |l: &IngressListen| match listener.ip() {
            None => true,
            Some(ip) if ip.is_unspecified() => {
                l.addresses.is_empty()
                    || l.addresses
                        .iter()
                        .any(|a| matches!(a, IngressListenAddresses::IPv4Prefix(_)) == ip.is_ipv4())
            }
            Some(ip) => listens_on(l, ip),
        };
        hold(
            !i.host_ports().any(|p| p == listener.port)
                || !(i.listen.is_empty() || i.listen.iter().any(reaches)),
            &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
        )?;
    }
    Ok(())
}

pub(super) fn validate(view: &View<'_>, i: &Ingress, previous: Option<&Ingress>) -> Result<()> {
    let id = i
        .deployment_id()
        .ok_or(Error::Law(&law::HTTPS_CONFIG_ROUTES_REQUIRED))?;
    let saved = view.open.view();
    require_live(&saved, DEPLOYMENT, id)?;
    let d = view.require::<Deployment>(id)?;
    if let Some(old) = previous
        && let Some(prior) = old.deployment_id()
        && saved.require::<Deployment>(prior)?.unredacted.space_id != d.unredacted.space_id
    {
        return Err(Error::Law(&law::INGRESS_SPACE_FIXED));
    }
    hold(
        d.unredacted.spec.as_container().networking.mode == NetworkingMode::Virtual,
        &law::INGRESS_TARGET_VIRTUAL_TARGET,
    )?;
    hold(
        view.can_publish(d.unredacted.space_id, &i.hostname)?,
        &law::DEPLOYMENT_AND_SCHEDULING_PUBLISHED_HOSTNAMES_ALLOWED,
    )?;
    if let Some(pin) = i.certificate_secret() {
        require_live(view, SECRET, pin.secret_id)?;
        hold(
            pinned_space(view, SECRET, pin.secret_id, pin.version)?
                .is_some_and(|space| deployment::reachable(&d, space)),
            &law::INGRESS_CERTIFICATE_IN_REACH,
        )?;
    }
    let node = deployments::node(&d);
    placement(i, node)?;
    hold(
        !i.host_ports().any(|port| {
            view.laws()
                .deployments
                .forward_owner(&(node, PortForwardProtocol::Tcp, port))
                .is_some()
        }),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    )?;
    let selected = selectors(i);
    for other in view
        .laws()
        .ingresses_on(node)
        .filter(|&other| other != i.id)
    {
        let peer = view.require::<Ingress>(other)?;
        hold(
            !i.host_ports()
                .any(|port| peer.host_ports().any(|p| p == port))
                || selectors(&peer) == selected,
            &law::INGRESS_SHARED_PORT_SELECTORS,
        )?;
    }
    if primary(view, node)?
        && let Some(config) = view.latest::<SystemConfig>(1)?
    {
        validate_listeners(i, &listeners(&config.unredacted.settings))?;
    }
    Ok(())
}

pub(super) fn validate_deployment(
    view: &View<'_>,
    d: &Deployment,
    previous: Option<&Deployment>,
) -> Result<()> {
    let network = &d.unredacted.spec.as_container().networking;
    hold(
        network.mode == NetworkingMode::Virtual
            || view.laws().ingresses_for(d.unredacted.id).next().is_none(),
        &law::INGRESS_TARGET_VIRTUAL_TARGET,
    )?;
    if previous.is_some_and(|old| {
        old.unredacted
            .spec
            .as_container()
            .networking
            .port_forwarding
            == network.port_forwarding
    }) {
        return Ok(());
    }
    let tcp: HashSet<_> = network
        .port_forwarding
        .iter()
        .filter(|f| f.protocol == PortForwardProtocol::Tcp)
        .map(|f| f.host_port)
        .collect();
    if !tcp.is_empty() {
        for id in view.laws().ingresses_on(deployments::node(d)) {
            hold(
                !view
                    .require::<Ingress>(id)?
                    .host_ports()
                    .any(|p| tcp.contains(&p)),
                &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
            )?;
        }
    }
    Ok(())
}
