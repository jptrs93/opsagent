/// Version of the cluster protocol shared by workers and primaries.
pub const CLUSTER_PROTOCOL_VERSION: u32 = 30;

pub mod authorisation;
pub mod authority;
pub mod block_codec;
pub mod custody;
pub mod node;
mod records;
pub mod redacted;
mod replay;
pub mod signing;
pub use codec;
pub use records::{Record, partitions, views};
mod generated;

pub use generated::*;
mod accounts;
mod authored;
mod dependencies;
pub mod operation_id;
pub mod operations;
pub mod patch;
pub mod protocols;

impl entities::core::DeploymentSpec {
    pub fn as_container(&self) -> &entities::core::ContainerSpec {
        let Self::ContainerSpec(spec) = self;
        spec
    }

    pub fn as_container_mut(&mut self) -> &mut entities::core::ContainerSpec {
        let Self::ContainerSpec(spec) = self;
        spec
    }
}

impl partitions::unredacted::DeploymentSpec {
    pub fn as_container(&self) -> &partitions::unredacted::ContainerSpec {
        let Self::ContainerSpec(spec) = self;
        spec
    }

    pub fn as_container_mut(&mut self) -> &mut partitions::unredacted::ContainerSpec {
        let Self::ContainerSpec(spec) = self;
        spec
    }
}

impl partitions::redacted::DeploymentSpec {
    pub fn as_container(&self) -> &partitions::redacted::ContainerSpec {
        let Self::ContainerSpec(spec) = self;
        spec
    }

    pub fn as_container_mut(&mut self) -> &mut partitions::redacted::ContainerSpec {
        let Self::ContainerSpec(spec) = self;
        spec
    }
}

impl entities::core::DeploymentName {
    pub fn is_valid(&self) -> bool {
        let b = self.0.as_bytes();
        (1..=63).contains(&b.len())
            && b[0].is_ascii_alphanumeric()
            && b[b.len() - 1].is_ascii_alphanumeric()
            && b.iter()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    }

    pub fn dns_label(&self) -> String {
        let mut label = String::with_capacity(self.0.len());
        for c in self.0.chars() {
            if matches!(c, '_' | '-') {
                if !label.ends_with('-') {
                    label.push('-');
                }
            } else {
                label.push(c.to_ascii_lowercase());
            }
        }
        label
    }
}

impl entities::core::ListenAddress {
    pub fn ip(&self) -> Option<std::net::IpAddr> {
        use entities::core::ListenAddressAddress::*;
        match &self.address {
            AnyAddress(_) => None,
            IPv4Address(a) => Some(a.octets.into()),
            IPv6Address(a) => Some(a.octets.into()),
        }
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        self.port == other.port
            && match (self.ip(), other.ip()) {
                (Some(a), Some(b)) => {
                    a == b
                        || a.is_ipv4() == b.is_ipv4() && (a.is_unspecified() || b.is_unspecified())
                }
                _ => true,
            }
    }
}

impl std::str::FromStr for entities::core::ListenAddress {
    type Err = std::net::AddrParseError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        use entities::core::*;
        let any = value.starts_with(':');
        let socket: std::net::SocketAddr = if any {
            format!("0.0.0.0{value}").parse()?
        } else {
            value.parse()?
        };
        let address = if any {
            ListenAddressAddress::AnyAddress(AnyAddress {})
        } else {
            match socket.ip() {
                std::net::IpAddr::V4(ip) => ListenAddressAddress::IPv4Address(IPv4Address {
                    octets: ip.octets(),
                }),
                std::net::IpAddr::V6(ip) => ListenAddressAddress::IPv6Address(IPv6Address {
                    octets: ip.octets(),
                }),
            }
        };
        Ok(Self {
            address,
            port: Port(socket.port().into()),
        })
    }
}

impl entities::core::NodeCapabilities {
    /// The capabilities of a worker that states no proxy, or of a
    /// control-only member.
    pub fn of(worker: bool) -> Self {
        Self {
            containers: worker.then_some(entities::core::ContainerCapability { proxy: None }),
        }
    }
}

impl entities::core::Node {
    pub fn set_profile(&mut self, profile: Option<entities::core::NodeProfileChoice>) {
        let (redacted, unredacted) = profile.map(partitions::split_node_profile_choice).unzip();
        self.redacted.profile = redacted;
        self.unredacted.profile = unredacted;
    }

    /// Reference a shared profile at one version.
    pub fn set_profile_reference(&mut self, profile_id: u64, version: u32) {
        use entities::core::*;
        self.set_profile(Some(NodeProfileChoice::NodeProfileReference(
            NodeProfileReference {
                profile_id,
                version: PositiveU32(version),
            },
        )));
    }
}

impl partitions::unredacted::Node {
    pub fn worker(&self) -> bool {
        self.capabilities.containers.is_some()
    }

    pub fn proxy(&self) -> Option<&entities::core::ProxyRelease> {
        self.capabilities.containers.as_ref()?.proxy.as_ref()
    }

    pub fn profile_reference(&self) -> Option<&entities::core::NodeProfileReference> {
        match self.profile.as_ref()? {
            partitions::unredacted::NodeProfileChoice::NodeProfileReference(r) => Some(r),
            partitions::unredacted::NodeProfileChoice::InlineNodeProfile(_) => None,
        }
    }
}

impl protocols::CustodyKeyContext {
    /// Reserve the immediate successor of an established custody key.
    pub fn next_epoch(&self) -> Option<entities::core::CustodialKey> {
        use entities::core::*;
        self.key.public_key()?;
        Some(CustodialKey {
            id: 0,
            scope: self.key.scope.clone(),
            epoch: PositiveU64(self.key.epoch.0.checked_add(1)?),
            state: CustodialKeyState::Pending(Pending {}),
        })
    }
}

impl entities::core::CustodialKey {
    pub fn public_key(&self) -> Option<[u8; 32]> {
        use entities::core::CustodialKeyState::*;
        match &self.state {
            Pending(_) => None,
            Established(k) => Some(k.public_key),
        }
    }
}

impl entities::core::RetentionPolicy {
    pub fn forever() -> Self {
        use entities::core::{Forever, Retention, RetentionKeep};
        let keep = || Retention {
            keep: RetentionKeep::Forever(Forever {}),
        };
        Self {
            configuration: keep(),
            instances: keep(),
            statuses: keep(),
            logs: keep(),
            metrics: keep(),
        }
    }
}

impl entities::core::Ingress {
    /// All routes currently share a target deployment. Validation checks the
    /// entire list before this accessor is used to resolve a publication.
    pub fn deployment_id(&self) -> Option<u64> {
        use entities::core::IngressConfig::*;
        match &self.config {
            HttpsConfig(h) => h.routes.first().map(|r| r.target.deployment_id),
            TlsPassthroughConfig(t) => Some(t.target.deployment_id),
        }
    }

    /// HTTPS also claims port 80 for redirects and HTTP-01.
    pub fn host_ports(&self) -> impl Iterator<Item = entities::core::Port> {
        use entities::core::{IngressConfig, Port};
        let (first, second) = match &self.config {
            IngressConfig::HttpsConfig(_) => (Port(443), Some(Port(80))),
            IngressConfig::TlsPassthroughConfig(t) => (t.host_port.unwrap_or(Port(443)), None),
        };
        std::iter::once(first).chain(second)
    }

    pub fn acme_method(&self) -> Option<entities::core::AcmeChallenge> {
        use entities::core::*;
        let IngressConfig::HttpsConfig(h) = &self.config else {
            return None;
        };
        match &h.cert_source {
            None => Some(AcmeChallenge::Http01),
            Some(HttpsConfigCertSource::AcmeCertSource(c)) => Some(c.challenge),
            Some(HttpsConfigCertSource::SecretCertSource(_)) => None,
        }
    }

    pub fn certificate_secret(&self) -> Option<&entities::core::SecretRef> {
        use entities::core::*;
        if let IngressConfig::HttpsConfig(h) = &self.config
            && let Some(HttpsConfigCertSource::SecretCertSource(c)) = &h.cert_source
        {
            Some(&c.secret)
        } else {
            None
        }
    }
}
