// @generated from datamodel/wire/instance_session.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceSessionRequest {
    pub secret_sha256: [u8; 32],
    pub signing_public_key: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceSessionReply {
    pub result: InstanceSessionReplyResult,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InstanceSessionReplyResult {
    InstanceSessionGranted(InstanceSessionGranted),
    InstanceSessionError(InstanceSessionError),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceSessionGranted {
    pub session_id: u64,
    pub renew_after_seconds: u32,
    pub api_origin: String,
    pub api_ca_pem: String,
    pub tenant: [u8; 32],
    pub service_account: crate::entities::core::ServiceAccountRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceSessionError {
    pub kind: InstanceSessionErrorKind,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InstanceSessionErrorKind {
    InstanceSessionTemporary(InstanceSessionTemporary),
    InstanceSessionRefused(InstanceSessionRefused),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceSessionTemporary {
    pub retry_after_seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceSessionRefused {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ApiEndpoint {
    pub scheme: String,
    pub host: String,
    pub port: u32,
    pub ca_pem: String,
}
