// @generated from datamodel/entities/core/ingress.dm. Do not edit.

use super::{Hostname, IPv4Prefix, IPv6Prefix, Port, PositiveU32, PositiveU64, SecretRef};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Ingress {
    pub id: u64,
    pub hostname: Hostname,
    pub listen: Vec<IngressListen>,
    pub config: IngressConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IngressConfig {
    TlsPassthroughConfig(TlsPassthroughConfig),
    HttpsConfig(HttpsConfig),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IngressTarget {
    pub deployment_id: u64,
    pub container_port: Port,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AnyNode {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpecificNode {
    pub node_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IngressListen {
    pub node: Option<IngressListenNode>,
    pub addresses: Vec<IngressListenAddresses>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IngressListenNode {
    AnyNode(AnyNode),
    SpecificNode(SpecificNode),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IngressListenAddresses {
    IPv4Prefix(IPv4Prefix),
    IPv6Prefix(IPv6Prefix),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TlsPassthroughConfig {
    pub host_port: Option<Port>,
    pub target: IngressTarget,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AcmeChallenge {
    Http01 = 1,
    TlsAlpn01 = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AcmeCertSource {
    pub challenge: AcmeChallenge,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretCertSource {
    pub secret: SecretRef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum HttpBackendProtocol {
    H2c = 1,
    Http1 = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HttpsRoute {
    pub path_prefix: String,
    pub target: IngressTarget,
    pub strip_prefix: bool,
    pub backend_protocol: HttpBackendProtocol,
    pub max_request_body_bytes: Option<PositiveU64>,
    pub flush_interval_ms: Option<PositiveU32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HttpsConfig {
    pub cert_source: Option<HttpsConfigCertSource>,
    pub routes: Vec<HttpsRoute>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HttpsConfigCertSource {
    AcmeCertSource(AcmeCertSource),
    SecretCertSource(SecretCertSource),
}
