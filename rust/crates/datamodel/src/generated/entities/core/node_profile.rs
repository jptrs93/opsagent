// @generated from datamodel/entities/core/node_profile.dm. Do not edit.

use super::{Label, NonEmptyString};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeProfile {
    pub redacted: crate::partitions::redacted::NodeProfile,
    pub unredacted: crate::partitions::unredacted::NodeProfile,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalNodeProfile {
    pub id: u64,
    pub name: Label,
    pub ssh: Option<SshServer>,
    pub sudo: Option<Sudo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum SshKeysMode {
    Added = 1,
    Exact = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthorizedKey {
    pub key: NonEmptyString,
    pub comment: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SshAccess {
    pub users: Vec<NonEmptyString>,
    pub authorized_keys: Vec<AuthorizedKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SshServer {
    pub password_authentication: bool,
    pub mode: SshKeysMode,
    pub access: Vec<SshAccess>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Sudo {
    pub passwordless_users: Vec<NonEmptyString>,
}
