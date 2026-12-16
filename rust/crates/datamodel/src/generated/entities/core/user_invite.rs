// @generated from datamodel/entities/core/user_invite.dm. Do not edit.

use super::{AuthzRules, AuthzTemplateGrant, Label, PositiveU32};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserInvite {
    pub redacted: crate::partitions::redacted::UserInvite,
    pub unredacted: crate::partitions::unredacted::UserInvite,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalUserInvite {
    pub id: u64,
    pub label: Option<Label>,
    pub max_uses: Option<PositiveU32>,
    pub uses: u32,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
    pub grants: Vec<UserInviteGrants>,
    pub link_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UserInviteGrants {
    AuthzRules(AuthzRules),
    AuthzTemplateGrant(AuthzTemplateGrant),
}
