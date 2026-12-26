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
#[derive(Debug, Clone, Copy)]
pub enum Membership {
    Active(u64),
    Evicted,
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

    /// Committed member status by the hash of the public key.
    pub fn members(&self) -> Result<HashMap<[u8; 32], Membership>> {
        let mut members = HashMap::new();
        // Member transport includes the node of the primary. Enrollment
        // collection is only available to remote secondaries.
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
        Ok(members)
    }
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
