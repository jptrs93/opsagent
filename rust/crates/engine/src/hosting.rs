//! What the host of a primary reads from the committed state of a tenant.
use crate::{Engine, Result, resources, series::NODE};
use datamodel::entities::core::*;
use std::collections::HashMap;

/// The two listeners a self-hosted primary binds at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listeners {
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
        let Some(ClusterSettingsHost::SelfHosted(h)) = self
            .latest::<SystemConfig>(1)?
            .and_then(|v| v.value)
            .map(|c| {
                LogicalSystemConfig::try_from(c)
                    .expect("valid settings")
                    .settings
                    .host
            })
        else {
            return Ok(None);
        };
        Ok(Some(Listeners {
            public: listen(&h.public.listen),
            tls: h.public.tls,
            cluster: listen(&h.cluster.listen),
        }))
    }

    /// Committed member status by the hash of the public key.
    pub fn members(&self) -> Result<HashMap<String, Membership>> {
        let mut members = HashMap::new();
        // Member transport includes the worker on the primary. Enrollment
        // collection is only available to remote secondaries.
        let control = self.control()?;
        for id in self.live(NODE) {
            let node = self.latest::<Node>(id)?.unwrap().value.unwrap();
            if node.unredacted.status == NodeLifecycleStatus::MemberEvicted {
                members.insert(node.unredacted.reported.identifier, Membership::Evicted);
            } else if (node.unredacted.operator.worker
                || control
                    .as_ref()
                    .is_some_and(|r| r.statement.standbys.iter().any(|m| m.node_id == id)))
                && resources::member(&node).is_ok()
            {
                members.insert(node.unredacted.reported.identifier, Membership::Active(id));
            }
        }
        Ok(members)
    }
}
