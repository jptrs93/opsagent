// @generated from datamodel/materialised/worker_local_net_state.dm. Do not edit.

use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorkerLocalNetState {
    pub seq: i64,
    pub ula_prefix: [u8; 6],
    pub node_identifier: String,
    pub dns_services: Vec<WorkerDnsService>,
    pub upstream_resolvers: Vec<String>,
    pub ingress: Vec<NetIngress>,
    pub acme_challenges: Vec<AcmeHttpChallenge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorkerDnsService {
    pub name: String,
    pub environment: String,
    pub endpoints: Vec<Endpoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Endpoint {
    pub ordinal: u32,
    pub address: core::IPv6Address,
    pub state: EndpointState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum EndpointState {
    Ready = 1,
    Draining = 2,
    Down = 3,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NetIngress {
    pub kind: IngressKind,
    pub hostname: String,
    pub tls_passthrough: Option<TlsPassthroughNetIngress>,
    pub https: Option<HttpsNetIngress>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum IngressKind {
    TlsPassthrough = 1,
    Https = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TlsPassthroughNetIngress {
    pub host_port: core::Port,
    pub backends: Vec<IngressBackend>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HttpsNetIngress {
    pub path_prefix: String,
    pub strip_prefix: bool,
    pub backend_protocol: core::HttpBackendProtocol,
    pub max_request_body_bytes: Option<core::PositiveU64>,
    pub flush_interval_ms: Option<core::PositiveU32>,
    pub cert_id: String,
    pub backends: Vec<IngressBackend>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AcmeHttpChallenge {
    pub token: String,
    pub key_authorization: String,
    pub hostname: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IngressBackend {
    pub address: core::IPv6Address,
    pub port: core::Port,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CertBundle {
    pub seq: i64,
    pub certs: Vec<CertBundleEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CertBundleEntry {
    pub cert_id: String,
    pub pem: Vec<u8>,
}
