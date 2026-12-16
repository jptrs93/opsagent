use super::{Entity, Result, Staged, Staging, update};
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
                for c in &u.redacted.authentication.credentials {
                    name(Key::Credential(c.id.clone()));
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
        self.names.check_unique(|k| match k {
            Key::User(k) => self.users.contains_key(k),
            Key::Email(k) => self.emails.contains_key(k),
            Key::Credential(k) => self.credentials.contains_key(k),
            Key::PublicKey(k) => self.public_keys.contains_key(k),
            Key::UserSession(k) => self.user_sessions.contains_key(k),
            Key::AgentSession(k) => self.agent_sessions.contains_key(k),
            Key::CopyKey(k) => self.copy_keys.contains_key(k),
            Key::AgentDelegation(k) => self.agent_delegations.contains_key(k),
            Key::Account(k) => self.accounts.contains_key(k),
            Key::Template(k) => self.templates.contains_key(k),
            Key::Grant(k) => self.grants.contains_key(k),
            Key::Domain(k) => self.domain_policies.contains_key(k),
            Key::Node(k) => self.node_policies.contains_key(k),
        })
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
