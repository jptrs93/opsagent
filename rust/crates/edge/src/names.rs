//! The tenant of a hostname. Both listeners read the table at each
//! connection, so the host changes a name in place.
use crate::Tenant;
use runtime::passkey::{Url, Webauthn, WebauthnBuilder};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};

#[derive(Debug, Default)]
struct Table {
    names: HashMap<String, Tenant>,
    default: Option<Tenant>,
}

/// A tenant has one name. Its passkeys belong to that name.
#[derive(Debug, Default)]
pub struct Names(RwLock<Table>);

impl Names {
    pub fn set(&self, name: &str, tenant: Tenant) {
        let mut table = self.0.write().unwrap();
        table.names.insert(name.to_ascii_lowercase(), tenant);
    }

    pub fn remove(&self, name: &str) {
        let mut table = self.0.write().unwrap();
        table.names.remove(&name.to_ascii_lowercase());
    }

    /// A self-hosted primary serves its one tenant under any name and by
    /// address. A primary with several tenants has no default.
    pub fn set_default(&self, tenant: Option<Tenant>) {
        self.0.write().unwrap().default = tenant;
    }

    /// `name` is the server name of a TLS client hello. A client that
    /// connects by address sends none.
    pub fn tenant(&self, name: Option<&str>) -> Option<Tenant> {
        let table = self.0.read().unwrap();
        name.and_then(|name| table.names.get(&name.to_ascii_lowercase()).copied())
            .or(table.default)
    }

    /// `authority` is an HTTP Host header, with or without a port.
    pub fn route(&self, authority: &str) -> Option<Tenant> {
        self.tenant(Some(host(authority)))
    }

    /// The relying party of each tenant: its name, with `https://name` as
    /// the origin. `port` is the public port when it is not 443.
    pub fn relying_parties(&self, port: Option<u16>) -> HashMap<Tenant, Arc<Webauthn>> {
        let table = self.0.read().unwrap();
        let party = |name: &String| {
            let origin = match port {
                Some(port) => format!("https://{name}:{port}"),
                None => format!("https://{name}"),
            };
            let origin = Url::parse(&origin).expect("name of a tenant");
            let builder = WebauthnBuilder::new(name, &origin).expect("name of a tenant");
            Arc::new(builder.build().expect("name of a tenant"))
        };
        table
            .names
            .iter()
            .map(|(name, tenant)| (*tenant, party(name)))
            .collect()
    }
}

fn host(authority: &str) -> &str {
    if authority.starts_with('[') {
        return authority.split_inclusive(']').next().unwrap();
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => authority,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: Tenant = [1; 32];
    const B: Tenant = [2; 32];

    #[test]
    fn a_name_selects_its_tenant_with_or_without_a_port() {
        let names = Names::default();
        names.set("Acme.clusters.example", A);
        names.set("beta.clusters.example", B);
        assert_eq!(names.route("acme.clusters.example"), Some(A));
        assert_eq!(names.route("ACME.clusters.example:8443"), Some(A));
        assert_eq!(names.tenant(Some("beta.clusters.example")), Some(B));
        for unknown in [
            "other.clusters.example",
            "203.0.113.7:8443",
            "[2001:db8::1]:8443",
        ] {
            assert_eq!(names.route(unknown), None);
        }
        assert_eq!(names.tenant(None), None);
        names.remove("beta.clusters.example");
        assert_eq!(names.route("beta.clusters.example"), None);
    }

    #[test]
    fn a_self_hosted_primary_answers_any_name_and_address() {
        let names = Names::default();
        names.set("deploy.example.org", A);
        names.set_default(Some(A));
        for authority in [
            "deploy.example.org",
            "203.0.113.7:8443",
            "[2001:db8::1]",
            "primary",
        ] {
            assert_eq!(names.route(authority), Some(A));
        }
        assert_eq!(names.tenant(None), Some(A));
    }

    #[test]
    fn each_tenant_gets_the_relying_party_of_its_name() {
        let names = Names::default();
        names.set("acme.clusters.example", A);
        names.set("beta.clusters.example", B);
        let parties = names.relying_parties(Some(8443));
        assert_eq!(parties.len(), 2);
        let (challenge, _) = runtime::passkey::login(&parties[&B]).unwrap();
        assert_eq!(challenge.public_key.rp_id, "beta.clusters.example");
        let origins = parties[&A].get_allowed_origins();
        assert_eq!(origins[0].as_str(), "https://acme.clusters.example:8443/");
    }
}
