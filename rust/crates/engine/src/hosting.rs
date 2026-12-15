//! What the host of a primary reads from the committed state of a tenant.
use crate::{Engine, Result, permissions::State, resources, series::NODE};
use datamodel::entities::core::*;
use std::collections::HashMap;

/// The addresses a self-hosted primary binds, with each reference resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listeners {
    pub http: Option<String>,
    pub https: Option<String>,
    pub cluster: String,
}

/// An evicted certificate can still complete the TLS handshake. The worker
/// needs an explicit eviction on reconnect to discard its offline snapshot.
#[derive(Debug, Clone, Copy)]
pub enum Membership {
    Active(u64),
    Evicted,
}

/// The sections that describe how the primary is hosted. A managed host
/// keeps them fixed for its tenants.
pub fn host_sections(
    s: &ClusterSettings,
) -> (
    &HttpWebSettings,
    &HttpsWebSettings,
    &ClusterListenSettings,
    &BackupSettings,
) {
    (&s.http_web, &s.https_web, &s.cluster, &s.backup)
}

impl Engine {
    pub fn listeners(&self) -> Result<Option<Listeners>> {
        let Some(config) = self.latest::<SystemConfig>(1)?.and_then(|v| v.value) else {
            return Ok(None);
        };
        let s = config.settings;
        let state = State::Committed(self);
        let http = state.setting(s.http_web.enabled)?;
        let https = state.setting(s.https_web.enabled)?;
        Ok(Some(Listeners {
            http: http
                .then(|| self.string_setting(s.http_web.listen))
                .transpose()?,
            https: https
                .then(|| self.string_setting(s.https_web.listen))
                .transpose()?,
            cluster: self.string_setting(s.cluster.listen)?,
        }))
    }

    /// Committed member status by the hash of the public key.
    pub fn members(&self) -> Result<HashMap<String, Membership>> {
        let mut members = HashMap::new();
        // Member transport includes the worker on the primary. Enrollment
        // collection is only available to remote secondaries.
        for id in self.live(NODE) {
            let node = self.latest::<Node>(id)?.unwrap().value.unwrap();
            if node.status == NodeLifecycleStatus::MemberEvicted {
                members.insert(node.reported.identifier, Membership::Evicted);
            } else if node.operator.roles.contains(&NodeRole::Secondary)
                && resources::member(&node).is_ok()
            {
                members.insert(node.reported.identifier, Membership::Active(id));
            }
        }
        Ok(members)
    }
}
