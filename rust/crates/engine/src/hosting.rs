//! What the host of a primary reads from the committed state of a tenant.
use crate::{Engine, Result, resources, series::NODE};
use datamodel::entities::core::*;
use std::collections::HashMap;

/// The two listeners a self-hosted primary binds at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listeners {
    pub public_origin: Option<String>,
    pub public: String,
    pub tls: PublicListenerTls,
    pub cluster: String,
}

/// An evicted certificate can still complete the TLS handshake. The worker
/// needs an explicit eviction on reconnect to discard its offline snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Membership {
    Active(u64),
    Evicted,
}

/// Connection handles occupy a separate range from allocated worker IDs.
/// These handles never identify an author or an entity in the log.
pub fn principal_route(id: u32) -> u64 {
    (1 << 63) | u64::from(id)
}
pub fn standalone(route: u64) -> bool {
    route >> 63 == 1
}

fn listen(address: &ListenAddress) -> String {
    match address.ip() {
        None => format!(":{}", address.port.0),
        Some(ip) => std::net::SocketAddr::new(ip, address.port.0 as u16).to_string(),
    }
}
impl Engine {
    pub fn listeners(&self) -> Result<Option<Listeners>> {
        let Some(c) = self.latest::<SystemConfig>(1)?.and_then(|v| v.value) else {
            return Ok(None);
        };
        let settings = LogicalSystemConfig::try_from(c)?.settings;
        let ClusterSettingsHost::SelfHosted(h) = settings.host else {
            return Ok(None);
        };
        Ok(Some(Listeners {
            public_origin: settings.auth.public_origin,
            public: listen(&h.public.listen),
            tls: h.public.tls,
            cluster: listen(&h.cluster.listen),
        }))
    }

    pub fn publication(
        &self,
        principal: u32,
    ) -> Result<Option<datamodel::protocols::PublicationPosition>> {
        let Some(id) = self.indexes().laws.names.connectivity(principal) else {
            return Ok(None);
        };
        let record = self
            .latest::<ParticipantConnectivity>(id)?
            .ok_or(crate::Error::Denied)?;
        Ok(Some(datamodel::protocols::PublicationPosition {
            id,
            version: record.metadata.authorship.version.0,
        }))
    }

    pub fn connectivity(&self) -> Result<datamodel::wire::ClusterConnectivity> {
        use datamodel::wire::{ClusterConnectivity, MemberEndpoint, PublicEndpoint};
        let mut routes = ClusterConnectivity::default();
        let Some(config) = self.latest::<SystemConfig>(1)?.and_then(|v| v.value) else {
            return Ok(routes);
        };
        let settings = LogicalSystemConfig::try_from(config)?.settings;
        let discovery = settings.discovery.as_ref();
        let routing = discovery.map(|d| &d.routing);
        let public = routing.and_then(|r| r.public.as_ref());
        let member = routing.and_then(|r| r.member.as_ref());
        if let Some(origin) = &settings.auth.public_origin {
            routes.public.push(PublicEndpoint {
                address: origin.clone(),
            });
        }
        let mut add_public = |endpoints: &[PublicEndpoint]| {
            for endpoint in endpoints {
                if !routes.public.contains(endpoint) {
                    routes.public.push(endpoint.clone());
                }
            }
        };
        let mut add_member = |address: String, principal_id: Option<u32>| {
            if !routes.member.iter().any(|r| r.address == address) {
                routes.member.push(MemberEndpoint {
                    address,
                    principal_id,
                });
            }
        };
        if let Some(external) = public {
            add_public(&external.endpoints)
        }
        if let Some(external) = member {
            for address in &external.endpoints {
                add_member(address.clone(), None);
            }
        }
        let Some(control) = self.control() else {
            return Ok(routes);
        };
        let state = &control.state;
        let roles = std::iter::once(::control::leader(state))
            .chain(::control::standbys(state))
            .chain(
                state
                    .distributor_assignments
                    .iter()
                    .filter_map(|a| ::control::principal(state, a.value.principal_id)),
            );
        for participant in roles {
            let id = participant.id;
            if let Some(row) = self.indexes().laws.names.connectivity(id) {
                let notice = self
                    .latest::<ParticipantConnectivity>(row)?
                    .and_then(|r| r.value)
                    .ok_or(crate::Error::Denied)?;
                if public.is_none() {
                    add_public(&notice.public);
                }
                if member.is_none() || ::control::is_distributor(state, id) {
                    for address in &notice.member {
                        add_member(address.clone(), Some(id));
                    }
                }
                continue;
            }
            if member.is_some() && !::control::is_distributor(state, id) {
                continue;
            }
            let ClusterSettingsHost::SelfHosted(host) = &settings.host else {
                continue;
            };
            let Some(node) = self.bound_node(id) else {
                continue;
            };
            let Some(node) = self.latest::<Node>(node)?.and_then(|v| v.value) else {
                continue;
            };
            let ip: std::net::IpAddr = match node.unredacted.reported.underlay_address {
                NodeReportedUnderlayAddress::IPv4Address(v) => v.octets.into(),
                NodeReportedUnderlayAddress::IPv6Address(v) => v.octets.into(),
            };
            if ip.is_unspecified() || ip.is_multicast() {
                continue;
            }
            add_member(
                std::net::SocketAddr::new(ip, host.cluster.listen.port.0 as u16).to_string(),
                Some(id),
            );
        }
        Ok(routes)
    }

    pub fn leader_transport_key(&self) -> Option<[u8; 32]> {
        ::control::leader(&self.control()?.state)
            .keys
            .tls_key_fingerprint
    }

    /// Committed member status by the hash of the public key.
    pub fn members(&self) -> Result<HashMap<[u8; 32], Membership>> {
        let mut members = HashMap::new();
        // A bound principal and worker share one authenticated connection.
        for id in self.live(NODE) {
            let row = self.latest_view::<Node>(id)?.unwrap().value.unwrap();
            let node = row.unredacted();
            if node.status() == NodeLifecycleStatus::MemberEvicted {
                members.insert(node.reported().tls_key_fingerprint(), Membership::Evicted);
            } else if resources::member_status(node.status()).is_ok() {
                members.insert(
                    node.reported().tls_key_fingerprint(),
                    Membership::Active(id),
                );
            }
        }
        if let Some(head) = self.control() {
            let state = &head.state;
            for entry in &state.principals {
                let p = &entry.value;
                if let Some(pin) = p.keys.tls_key_fingerprint
                    && ::control::has_participant_role(state, p.id)
                    && self.bound_node(p.id).is_none()
                    && members
                        .insert(pin, Membership::Active(principal_route(p.id)))
                        .is_some()
                {
                    return Err(crate::Error::Denied);
                }
            }
        }
        Ok(members)
    }
}

fn member_address(address: &str) -> bool {
    if let Ok(socket) = address.parse::<std::net::SocketAddr>() {
        return socket.port() != 0 && !socket.ip().is_unspecified() && !socket.ip().is_multicast();
    }
    let Some((host, port)) = address.rsplit_once(':') else {
        return false;
    };
    port.parse::<u16>()
        .is_ok_and(|p| p != 0 && p.to_string() == port)
        && public_origin(&format!("https://{host}")).is_ok_and(|name| name == host)
}

pub(crate) fn check_addresses(public: &[PublicEndpoint], member: &[String]) -> Result<()> {
    if public.iter().any(|p| public_origin(&p.address).is_err())
        || member.iter().any(|a| !member_address(a))
    {
        return Err(crate::Error::Invalid("invalid participant connectivity"));
    }
    Ok(())
}

pub(crate) fn check_discovery(next: Option<&Discovery>) -> Result<()> {
    let Some(next) = next else { return Ok(()) };
    let routing = &next.routing;
    if routing
        .public
        .as_ref()
        .is_some_and(|p| p.endpoints.is_empty())
        || routing
            .member
            .as_ref()
            .is_some_and(|m| m.endpoints.is_empty())
    {
        return Err(crate::Error::Invalid("empty external route"));
    }
    check_addresses(
        routing.public.as_ref().map_or(&[], |p| &p.endpoints),
        routing.member.as_ref().map_or(&[], |m| &m.endpoints),
    )
}

pub(crate) fn publisher(state: &datamodel::control::ControlState, id: u32) -> bool {
    ::control::is_member(state, id) || ::control::is_distributor(state, id)
}

/// Browser-visible origin of this cluster. Its exact DNS hostname is the
/// relying party ID. Listener addresses and forwarded headers are unrelated.
pub fn public_origin(origin: &str) -> Result<&str> {
    let invalid = || crate::Error::Invalid("expected a canonical HTTPS origin or HTTP localhost");
    let url = url::Url::parse(origin).map_err(|_| invalid())?;
    let rp = url.domain().ok_or_else(invalid)?;
    if !(url.scheme() == "https" || (url.scheme() == "http" && rp == "localhost"))
        || url.origin().ascii_serialization() != origin
        || url.port() == Some(0)
        || rp.len() > 253
        || rp.split('.').any(|label| {
            !(1..=63).contains(&label.len())
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(invalid());
    }
    let start = url.scheme().len() + "://".len();
    Ok(&origin[start..start + rp.len()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_routes_allow_withdrawal_and_validate_each_address() {
        check_addresses(&[], &[]).unwrap();
        check_addresses(&[], &["node.example:9443".into()]).unwrap();
        assert!(check_addresses(&[], &["bad/path:443".into()]).is_err());
        assert!(member_address("[2001:db8::2]:443"));
        assert!(!member_address("127.0.0.1:0"));
    }

    #[test]
    fn rp_is_the_canonical_public_hostname() {
        for (url, rp) in [
            ("https://ui.example.org:8443", "ui.example.org"),
            ("https://ui.example.org", "ui.example.org"),
            ("http://localhost:8080", "localhost"),
        ] {
            assert_eq!(public_origin(url).unwrap(), rp);
        }
        for url in [
            "https://user@ui.example.org",
            "https://ui.example.org:443",
            "https://ui.example.org/",
            "https://ui.example.org?a",
            "https://ui.example.org.",
            "https://ui.example.org:0",
            "https://ui..example.org",
            "https://-ui.example.org",
            "https://_ui.example.org",
            "https://UI.example.org",
            "https://127.0.0.1",
            "http://ui.example.org",
            "localhost",
            "",
        ] {
            assert!(public_origin(url).is_err(), "{url}");
        }
    }
}
