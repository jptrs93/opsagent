//! Publication is independent of instance lifetime and deployment versions.
use super::*;
use crate::ingress::listens_on;

pub(crate) fn change(i: &Ingress, before: Option<&Ingress>) -> Result<()> {
    policies::hostname(&i.hostname.0)?;
    if before.is_some_and(|old| old.hostname != i.hostname) {
        return Err(Error::Invalid("ingress hostname is fixed"));
    }
    for listen in &i.listen {
        if !distinct(&listen.addresses)
            || !listen.addresses.iter().all(|a| match a {
                IngressListenAddresses::IPv4Prefix(p) => deployment::ipv4_prefix(p),
                IngressListenAddresses::IPv6Prefix(p) => deployment::ipv6_prefix(p),
            })
        {
            return Err(Error::Invalid("invalid ingress listen addresses"));
        }
    }
    match &i.config {
        IngressConfig::TlsPassthroughConfig(t) => {
            if let Some(host) = t.host_port {
                port(host)?;
                if matches!(host.0, 53 | 80) {
                    return Err(Error::Invalid("reserved passthrough host port"));
                }
            }
            port(t.target.container_port)?;
        }
        IngressConfig::HttpsConfig(h) => {
            let id = i
                .deployment_id()
                .ok_or(Error::Invalid("missing ingress target"))?;
            let mut paths = HashSet::new();
            for r in &h.routes {
                if r.target.deployment_id != id {
                    return Err(Error::Invalid(
                        "multiple ingress deployments are unsupported",
                    ));
                }
                port(r.target.container_port)?;
                if !deployment::path_prefix(&r.path_prefix) || !paths.insert(&r.path_prefix) {
                    return Err(Error::Invalid("invalid or duplicate HTTPS path prefix"));
                }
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
        if let Some(selector) = &listen.node
            && !matches!(selector, IngressListenNode::SpecificNode(n) if n.node_id == node)
        {
            return Err(Error::Invalid("ingress must listen on the placement node"));
        }
    }
    Ok(())
}

pub(super) fn validate_listeners(i: &Ingress, held: &[&ListenAddress]) -> Result<()> {
    for listener in held {
        if i.host_ports().any(|p| p == listener.port)
            && listener
                .ip()
                .is_none_or(|ip| i.listen.is_empty() || i.listen.iter().any(|l| listens_on(l, ip)))
        {
            return Err(Error::Invalid("listener is held by the cluster settings"));
        }
    }
    Ok(())
}

pub(super) fn validate(view: &View<'_>, i: &Ingress, previous: Option<&Ingress>) -> Result<()> {
    let id = i
        .deployment_id()
        .ok_or(Error::Invalid("missing ingress target"))?;
    let saved = view.open.view();
    require_live(&saved, DEPLOYMENT, id)?;
    let d = view.require::<Deployment>(id)?;
    if let Some(old) = previous
        && let Some(prior) = old.deployment_id()
        && saved.require::<Deployment>(prior)?.unredacted.space_id != d.unredacted.space_id
    {
        return Err(Error::Invalid("ingress space is fixed"));
    }
    if d.unredacted.spec.as_container().networking.mode != NetworkingMode::Virtual {
        return Err(Error::Invalid("ingress needs virtual networking"));
    }
    if !view.can_publish(d.unredacted.space_id, &i.hostname)? {
        return Err(Error::Invalid("domain policy denies ingress hostname"));
    }
    if let Some(pin) = i.certificate_secret() {
        require_live(view, SECRET, pin.secret_id)?;
        if !pinned_space(view, SECRET, pin.secret_id, pin.version)?
            .is_some_and(|space| deployment::reachable(&d, space))
        {
            return Err(Error::Invalid("certificate is out of reach"));
        }
    }
    let node = deployments::node(&d);
    placement(i, node)?;
    if i.host_ports().any(|port| {
        view.laws()
            .deployments
            .forward_owner(&(node, PortForwardProtocol::Tcp, port))
            .is_some()
    }) {
        return Err(Error::Invalid("port already claimed"));
    }
    let selected = selectors(i);
    for other in view
        .laws()
        .ingresses_on(node)
        .filter(|&other| other != i.id)
    {
        let peer = view.require::<Ingress>(other)?;
        if i.host_ports()
            .any(|port| peer.host_ports().any(|p| p == port))
            && selectors(&peer) != selected
        {
            return Err(Error::Invalid(
                "incompatible ingress address selectors on a shared port",
            ));
        }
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
    if network.mode != NetworkingMode::Virtual
        && view.laws().ingresses_for(d.unredacted.id).next().is_some()
    {
        return Err(Error::Invalid("ingress needs virtual networking"));
    }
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
            if view
                .require::<Ingress>(id)?
                .host_ports()
                .any(|p| tcp.contains(&p))
            {
                return Err(Error::Invalid("port already claimed"));
            }
        }
    }
    Ok(())
}
