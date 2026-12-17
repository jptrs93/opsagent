use super::{Entity, Result, Staged, Staging, update};
use crate::{Error, law};
use datamodel::entities::core::*;
use datamodel::entities::reported::AgentSessionStatus;
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Hash, Eq, PartialEq)]
enum Key {
    User(NonEmptyString),
    Email(NonEmptyString),
    Credential(NonEmptyBytes),
    PublicKey((u64, Vec<u8>)),
    UserSession(NonEmptyString),
    AgentSession(NonEmptyString),
    CopyKey([u8; 32]),
    AgentDelegation(u64),
    Account(Label),
    Template(Identifier),
    Grant(Identifier),
    Domain(Name),
    Node(Name),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Access {
    pub users: HashMap<NonEmptyString, u64>,
    pub emails: HashMap<NonEmptyString, u64>,
    pub credentials: HashMap<NonEmptyBytes, u64>,
    public_keys: HashMap<(u64, Vec<u8>), u64>,
    pub pending_users: BTreeSet<u64>,
    pub approved_users: BTreeSet<u64>,
    pub root_keys: BTreeSet<u64>,
    pub user_sessions: HashMap<NonEmptyString, u64>,
    copy_keys: HashMap<[u8; 32], u64>,
    pub agent_delegations: HashMap<u64, u64>,
    pub agent_sessions: HashMap<NonEmptyString, u64>,
    pub pending_agents: BTreeSet<(u64, u64)>,
    pub accounts: HashMap<Label, u64>,
    pub templates: HashMap<Identifier, u64>,
    pub grants: HashMap<Identifier, u64>,
    pub enabled_grants: BTreeSet<u64>,
    pub domain_policies: HashMap<Name, u64>,
    pub node_policies: HashMap<Name, u64>,
    pub enabled_domain_policies: BTreeSet<u64>,
    pub enabled_node_policies: BTreeSet<u64>,
    names: Staged<(Key, Option<u64>)>,
    candidates: Staged<(u64, bool)>,
    approvals: Staged<(u64, bool)>,
    pending: Staged<((u64, u64), bool)>,
    roots: Staged<(u64, bool)>,
    enabled: Staged<(u64, bool)>,
    domains: Staged<(u64, bool)>,
    nodes: Staged<(u64, bool)>,
}

impl Access {
    pub(super) fn stages(&mut self) -> [&mut dyn Staging; 8] {
        [
            &mut self.names,
            &mut self.candidates,
            &mut self.approvals,
            &mut self.pending,
            &mut self.roots,
            &mut self.enabled,
            &mut self.domains,
            &mut self.nodes,
        ]
    }

    pub(super) fn stage_mutation(&mut self, v: &Entity, add: bool) {
        let id = v.id();
        let mut name = |key| self.names.entries.push((key, add.then_some(id)));
        match v {
            Entity::User(u) => {
                if u.unredacted.status != UserStatus::Rejected {
                    if let Some(n) = &u.redacted.name {
                        name(Key::User(n.clone()));
                    }
                    if let Some(n) = &u.redacted.email {
                        name(Key::Email(n.clone()));
                    }
                }
                if matches!(
                    u.unredacted.status,
                    UserStatus::UnapprovedLocked | UserStatus::RecoveringLocked
                ) {
                    self.candidates.entries.push((id, add));
                }
                if matches!(
                    u.unredacted.status,
                    UserStatus::Active | UserStatus::RecoveringLocked
                ) {
                    self.approvals.entries.push((id, add));
                }
            }
            Entity::UserKey(v) => {
                // Match the redacted reader's uniqueness rules. Changing
                // the credential handle cannot re-admit a revoked key.
                let key = match &v.material {
                    UserKeyMaterial::WebAuthnKey(w) => w.public_key.0.clone(),
                    UserKeyMaterial::ExternalSigningKey(w) => w.public_key.to_vec(),
                };
                name(Key::PublicKey((v.user_id, key)));
                // Even a revoked credential ID is reserved. Authentication
                // rechecks the record's status before issuing a session.
                if let UserKeyMaterial::WebAuthnKey(k) = &v.material {
                    self.names.entries.push((
                        Key::Credential(k.credential_id.clone()),
                        add.then_some(v.user_id),
                    ));
                }
            }
            Entity::UserInviteKey(k) => name(Key::CopyKey(k.public_key)),
            Entity::NodeInviteKey(k) => name(Key::CopyKey(k.public_key)),
            Entity::UserRecoveryKey(k) => name(Key::CopyKey(k.public_key)),
            Entity::AgentSigningKey(k) => name(Key::AgentDelegation(k.agent_session_id)),
            Entity::RootKey(v) if v.revoked_at.is_none() => self.roots.entries.push((id, add)),
            Entity::AgentSession(v) => {
                name(Key::AgentSession(v.unredacted.session_id.clone()));
                if v.unredacted.status == AgentSessionStatus::Pending {
                    self.pending.entries.push(((v.unredacted.user_id, id), add));
                }
            }
            Entity::UserSession(v) => name(Key::UserSession(v.unredacted.session_id.clone())),
            Entity::ServiceAccount(v) => name(Key::Account(v.name.clone())),
            Entity::AuthzGrantTemplate(v) => name(Key::Template(v.name.clone())),
            Entity::AuthzGrant(v) => {
                if let Some(n) = &v.name {
                    name(Key::Grant(n.clone()));
                }
                if !v.disabled {
                    self.enabled.entries.push((id, add));
                }
            }
            Entity::SpaceDomainPolicy(v) => {
                name(Key::Domain(v.name.clone()));
                if !v.disabled {
                    self.domains.entries.push((id, add));
                }
            }
            Entity::NodeAccessPolicy(v) => {
                name(Key::Node(v.name.clone()));
                if !v.disabled {
                    self.nodes.entries.push((id, add));
                }
            }
            _ => {}
        }
    }

    pub(crate) fn pending_requests(&self, user: u64) -> impl Iterator<Item = u64> + '_ {
        self.pending
            .range(&self.pending_agents, (user, 0)..=(user, u64::MAX))
            .map(|(_, id)| id)
    }

    pub(crate) fn enabled_grant_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.enabled.range(&self.enabled_grants, ..)
    }

    pub(crate) fn root_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.roots.range(&self.root_keys, ..)
    }
    pub(crate) fn approved_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.approvals.range(&self.approved_users, ..)
    }

    pub(crate) fn copy_key(&self, public: &[u8; 32]) -> Option<u64> {
        // Copy keys are permanent, including while staging a block.
        self.copy_keys.get(public).copied().or_else(|| {
            self.names.entries.iter().find_map(|(k, id)| match k {
                Key::CopyKey(p) if public == p => *id,
                _ => None,
            })
        })
    }

    pub(crate) fn approved(&self, user: u64) -> bool {
        self.approvals
            .range(&self.approved_users, user..=user)
            .next()
            .is_some()
    }

    pub fn node_policy_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.nodes.range(&self.enabled_node_policies, ..)
    }
    pub fn domain_policy_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.domains.range(&self.enabled_domain_policies, ..)
    }

    pub(crate) fn check_names_and_credentials(&self) -> Result<()> {
        self.names.check_unique(
            |k| match k {
                Key::User(k) => self.users.get(k).copied(),
                Key::Email(k) => self.emails.get(k).copied(),
                Key::Credential(k) => self.credentials.get(k).copied(),
                Key::PublicKey(k) => self.public_keys.get(k).copied(),
                Key::UserSession(k) => self.user_sessions.get(k).copied(),
                Key::AgentSession(k) => self.agent_sessions.get(k).copied(),
                Key::CopyKey(k) => self.copy_keys.get(k).copied(),
                Key::AgentDelegation(k) => self.agent_delegations.get(k).copied(),
                Key::Account(k) => self.accounts.get(k).copied(),
                Key::Template(k) => self.templates.get(k).copied(),
                Key::Grant(k) => self.grants.get(k).copied(),
                Key::Domain(k) => self.domain_policies.get(k).copied(),
                Key::Node(k) => self.node_policies.get(k).copied(),
            },
            |k, _, _| {
                Error::Law(match k {
                    Key::User(_) => &law::USER_USER_NAME,
                    Key::Email(_) => &law::USER_USER_EMAIL,
                    Key::Credential(_) => &law::USER_KEY_CREDENTIAL_ID,
                    Key::PublicKey(_) => {
                        return Error::Invalid("public key held twice by a user");
                    }
                    Key::UserSession(_) => &law::REPORTED_USER_SESSION_USER_SESSION_ID,
                    Key::AgentSession(_) => &law::REPORTED_AGENT_SESSION_AGENT_SESSION_ID,
                    // The three link keys state this law in the same words.
                    Key::CopyKey(_) => &law::USER_INVITE_KEY_UNIQUE_COPY,
                    Key::AgentDelegation(_) => &law::AGENT_SIGNING_KEY_ONE_KEY,
                    Key::Account(_) => &law::SERVICE_ACCOUNT_SERVICE_ACCOUNT_NAME,
                    Key::Template(_) => &law::AUTHZ_GRANT_TEMPLATE_AUTHZ_TEMPLATE_NAME,
                    Key::Grant(_) => &law::AUTHZ_GRANT_AUTHZ_GRANT_NAME,
                    Key::Domain(_) => &law::SPACE_DOMAIN_POLICY_DOMAIN_POLICY_NAME,
                    Key::Node(_) => &law::NODE_ACCESS_POLICY_NODE_ACCESS_POLICY_NAME,
                })
            },
        )
    }

    pub(super) fn apply(&mut self) {
        for (k, v) in self.names.entries.drain(..) {
            match k {
                Key::User(k) => update(&mut self.users, k, v),
                Key::Email(k) => update(&mut self.emails, k, v),
                Key::Credential(k) => update(&mut self.credentials, k, v),
                Key::PublicKey(k) => update(&mut self.public_keys, k, v),
                Key::UserSession(k) => update(&mut self.user_sessions, k, v),
                Key::CopyKey(k) => update(&mut self.copy_keys, k, v),
                Key::AgentDelegation(k) => update(&mut self.agent_delegations, k, v),
                Key::AgentSession(k) => update(&mut self.agent_sessions, k, v),
                Key::Account(k) => update(&mut self.accounts, k, v),
                Key::Template(k) => update(&mut self.templates, k, v),
                Key::Grant(k) => update(&mut self.grants, k, v),
                Key::Domain(k) => update(&mut self.domain_policies, k, v),
                Key::Node(k) => update(&mut self.node_policies, k, v),
            }
        }
        self.pending.apply_set(&mut self.pending_agents);
        self.candidates.apply_set(&mut self.pending_users);
        self.approvals.apply_set(&mut self.approved_users);
        self.roots.apply_set(&mut self.root_keys);
        self.enabled.apply_set(&mut self.enabled_grants);
        self.domains.apply_set(&mut self.enabled_domain_policies);
        self.nodes.apply_set(&mut self.enabled_node_policies);
    }
}
