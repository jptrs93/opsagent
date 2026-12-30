use super::{EntityView, Result, Staged, Staging, update};
use crate::{Error, law};
use datamodel::entities::core::*;
use datamodel::entities::reported::AgentSessionStatus;
use datamodel::views::core::UserKeyMaterialView;
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Debug, Hash, Eq, PartialEq)]
enum Key {
    User(NonEmptyString),
    Email(NonEmptyString),
    Credential(NonEmptyBytes),
    PublicKey((u64, Vec<u8>)),
    UserSession(NonEmptyString),
    AgentSession(NonEmptyString),
    CopyKey([u8; 32]),
    AgentPublic([u8; 32]),
    Account((SpaceNumber, Label)),
    ClusterAccount(Label),
    SpaceTemplate((Option<SpaceNumber>, Identifier)),
    SpaceGrant((SpaceNumber, Identifier)),
    Template(Identifier),
    Grant(Identifier),
    Node(Name),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Access {
    pub users: HashMap<NonEmptyString, u64>,
    pub emails: HashMap<NonEmptyString, u64>,
    pub credentials: HashMap<NonEmptyBytes, u64>,
    public_keys: HashMap<(u64, Vec<u8>), u64>,
    pub pending_users: BTreeSet<u64>,
    // Rejection releases these claims without rewriting the profile.
    pending_names: HashMap<u64, Vec<Key>>,
    pub approved_users: BTreeSet<u64>,
    pub user_sessions: HashMap<NonEmptyString, u64>,
    copy_keys: HashMap<[u8; 32], u64>,
    agent_keys: HashMap<[u8; 32], u64>,
    requested_keys: BTreeSet<([u8; 32], u64)>,
    requested: Staged<(([u8; 32], u64), bool)>,
    pub agent_sessions: HashMap<NonEmptyString, u64>,
    pub pending_agents: BTreeSet<(u64, u64)>,
    pub accounts: HashMap<(SpaceNumber, Label), u64>,
    pub cluster_accounts: HashMap<Label, u64>,
    pub space_templates: HashMap<(Option<SpaceNumber>, Identifier), u64>,
    pub space_grants: HashMap<(SpaceNumber, Identifier), u64>,
    pub templates: HashMap<Identifier, u64>,
    pub grants: HashMap<Identifier, u64>,
    pub enabled_grants: BTreeSet<u64>,
    pub node_policies: HashMap<Name, u64>,
    pub domain_allocations: BTreeSet<u64>,
    pub enabled_node_policies: BTreeSet<u64>,
    names: Staged<(Key, Option<u64>)>,
    candidates: Staged<(u64, bool)>,
    approvals: Staged<(u64, bool)>,
    pending: Staged<((u64, u64), bool)>,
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
            &mut self.requested,
            &mut self.enabled,
            &mut self.domains,
            &mut self.nodes,
        ]
    }

    pub(super) fn stage_mutation(&mut self, v: &EntityView, add: bool) {
        let id = v.id();
        let mut name = |key| self.names.entries.push((key, add.then_some(id)));
        match v {
            EntityView::User(u) => {
                if add && u.unredacted().status() == UserStatus::Rejected {
                    // An invitation can be redeemed and rejected in one block.
                    let keys = self.pending_names.get(&id).cloned().unwrap_or_else(|| {
                        self.names
                            .entries
                            .iter()
                            .filter(|(k, owner)| {
                                *owner == Some(id) && matches!(k, Key::User(_) | Key::Email(_))
                            })
                            .map(|(k, _)| k.clone())
                            .collect()
                    });
                    self.names
                        .entries
                        .extend(keys.into_iter().map(|k| (k, None)));
                }
                if matches!(
                    u.unredacted().status(),
                    UserStatus::UnapprovedLocked | UserStatus::RecoveringLocked
                ) {
                    self.candidates.entries.push((id, add));
                }
                if matches!(
                    u.unredacted().status(),
                    UserStatus::Active | UserStatus::RecoveringLocked
                ) {
                    self.approvals.entries.push((id, add));
                }
            }
            EntityView::UserProfile(p) => {
                // User precedes UserProfile during creation and index rebuild.
                if !add
                    || self
                        .approvals
                        .range(&self.approved_users, id..=id)
                        .next()
                        .is_some()
                    || self
                        .candidates
                        .range(&self.pending_users, id..=id)
                        .next()
                        .is_some()
                {
                    if let Some(n) = p.redacted().name() {
                        name(Key::User(NonEmptyString(n.to_owned())));
                    }
                    if let Some(n) = p.redacted().email() {
                        name(Key::Email(NonEmptyString(n.to_owned())));
                    }
                }
            }
            EntityView::UserKey(v) => {
                // Match the redacted reader's uniqueness rules. Changing
                // the credential handle cannot re-admit a revoked key.
                let key = match v.material() {
                    UserKeyMaterialView::WebAuthnKey(w) => w.public_key().to_vec(),
                    UserKeyMaterialView::ExternalSigningKey(w) => w.public_key().to_vec(),
                    UserKeyMaterialView::P256SigningKey(w) => w.public_key().to_vec(),
                };
                name(Key::PublicKey((v.user_id(), key)));
                // Even a revoked credential ID is reserved. Authentication
                // rechecks the record's status before issuing a session.
                if let UserKeyMaterialView::WebAuthnKey(k) = v.material() {
                    self.names.entries.push((
                        Key::Credential(NonEmptyBytes(k.credential_id().to_vec())),
                        add.then_some(v.user_id()),
                    ));
                }
            }
            EntityView::UserInviteKey(k) => name(Key::CopyKey(k.public_key())),
            EntityView::NodeInviteKey(k) => name(Key::CopyKey(k.public_key())),
            EntityView::AgentSessionInviteKey(k) => name(Key::CopyKey(k.public_key())),
            EntityView::UserRecoveryKey(k) => name(Key::CopyKey(k.public_key())),
            EntityView::AgentSigningKey(k) => name(Key::AgentPublic(k.public_key())),
            EntityView::AgentSession(v) => {
                let v = v.unredacted();
                name(Key::AgentSession(NonEmptyString(v.session_id().to_owned())));
                if v.status() == AgentSessionStatus::Pending {
                    self.pending.entries.push(((v.user_id(), id), add));
                    if let Some(key) = v.requested_signing_key() {
                        self.requested.entries.push(((key, id), add));
                    }
                }
            }
            EntityView::UserSession(v) => name(Key::UserSession(NonEmptyString(
                v.unredacted().session_id().to_owned(),
            ))),
            EntityView::ClusterServiceAccount(v) => {
                name(Key::ClusterAccount(Label(v.name().to_owned())))
            }
            EntityView::SpaceServiceAccount(v) => {
                name(Key::Account((v.space_id(), Label(v.name().to_owned()))))
            }
            EntityView::SpaceGrantTemplate(v) => name(Key::SpaceTemplate((
                v.space_id(),
                Identifier(v.name().to_owned()),
            ))),
            EntityView::SpaceGrant(v) => {
                if let Some(n) = v.name() {
                    name(Key::SpaceGrant((v.space_id(), Identifier(n.to_owned()))));
                }
            }
            EntityView::ClusterGrantTemplate(v) => {
                name(Key::Template(Identifier(v.name().to_owned())))
            }
            EntityView::ClusterGrant(v) => {
                if let Some(n) = v.name() {
                    name(Key::Grant(Identifier(n.to_owned())));
                }
                if !v.disabled() {
                    self.enabled.entries.push((id, add));
                }
            }
            EntityView::DomainAllocation(_) => self.domains.entries.push((id, add)),
            EntityView::NodeAccessPolicy(v) => {
                name(Key::Node(Name(v.name().to_owned())));
                if !v.disabled() {
                    self.nodes.entries.push((id, add));
                }
            }
            _ => {}
        }
    }

    pub(crate) fn requests_for_key(&self, key: [u8; 32]) -> impl Iterator<Item = u64> + '_ {
        self.requested
            .range(&self.requested_keys, (key, 0)..=(key, u64::MAX))
            .map(|(_, id)| id)
    }

    pub(crate) fn agent_key(&self, public: [u8; 32]) -> Option<u64> {
        self.names.get(&Key::AgentPublic(public), || {
            self.agent_keys.get(&public).copied()
        })
    }

    pub(crate) fn pending_requests(&self, user: u64) -> impl Iterator<Item = u64> + '_ {
        self.pending
            .range(&self.pending_agents, (user, 0)..=(user, u64::MAX))
            .map(|(_, id)| id)
    }

    pub(crate) fn enabled_grant_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.enabled.range(&self.enabled_grants, ..)
    }

    pub(crate) fn approved_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.approvals.range(&self.approved_users, ..)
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
        self.domains.range(&self.domain_allocations, ..)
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
                Key::AgentPublic(k) => self.agent_keys.get(k).copied(),
                Key::Account(k) => self.accounts.get(k).copied(),
                Key::ClusterAccount(k) => self.cluster_accounts.get(k).copied(),
                Key::Template(k) => self.templates.get(k).copied(),
                Key::SpaceTemplate(k) => self.space_templates.get(k).copied(),
                Key::Grant(k) => self.grants.get(k).copied(),
                Key::SpaceGrant(k) => self.space_grants.get(k).copied(),
                Key::Node(k) => self.node_policies.get(k).copied(),
            },
            |k, _, _| {
                Error::Law(match k {
                    Key::User(_) => &law::USER_PROFILE_USER_NAME,
                    Key::Email(_) => &law::USER_PROFILE_USER_EMAIL,
                    Key::Credential(_) => &law::USER_KEY_CREDENTIAL_ID,
                    Key::PublicKey(_) => {
                        return Error::Invalid("public key held twice by a user");
                    }
                    Key::UserSession(_) => &law::REPORTED_USER_SESSION_USER_SESSION_ID,
                    Key::AgentSession(_) => &law::REPORTED_AGENT_SESSION_AGENT_SESSION_ID,
                    // The three link keys state this law in the same words.
                    Key::CopyKey(_) => &law::USER_INVITE_KEY_UNIQUE_COPY,
                    Key::AgentPublic(_) => &law::AGENT_SIGNING_KEY_ONE_KEY,
                    Key::Account(_) => &law::SPACE_SERVICE_ACCOUNT_SERVICE_ACCOUNT_NAME,
                    Key::ClusterAccount(_) => &law::CLUSTER_SERVICE_ACCOUNT_SERVICE_ACCOUNT_NAME,
                    Key::Template(_) => &law::CLUSTER_GRANT_TEMPLATE_TEMPLATE_NAME,
                    Key::SpaceTemplate(_) => &law::SPACE_GRANT_TEMPLATE_TEMPLATE_NAME,
                    Key::Grant(_) => &law::CLUSTER_GRANT_GRANT_NAME,
                    Key::SpaceGrant(_) => &law::SPACE_GRANT_GRANT_NAME,
                    Key::Node(_) => &law::NODE_ACCESS_POLICY_NODE_ACCESS_POLICY_NAME,
                })
            },
        )
    }

    pub(super) fn apply(&mut self) {
        for (user, add) in &self.candidates.entries {
            if !add {
                self.pending_names.remove(user);
            }
        }
        self.candidates.apply_set(&mut self.pending_users);
        self.approvals.apply_set(&mut self.approved_users);
        for (k, v) in self.names.entries.drain(..) {
            if let Some(id) = v
                && matches!(k, Key::User(_) | Key::Email(_))
                && self.pending_users.contains(&id)
                && !self.approved_users.contains(&id)
            {
                self.pending_names.entry(id).or_default().push(k.clone());
            }
            match k {
                Key::User(k) => update(&mut self.users, k, v),
                Key::Email(k) => update(&mut self.emails, k, v),
                Key::Credential(k) => update(&mut self.credentials, k, v),
                Key::PublicKey(k) => update(&mut self.public_keys, k, v),
                Key::UserSession(k) => update(&mut self.user_sessions, k, v),
                Key::CopyKey(k) => update(&mut self.copy_keys, k, v),
                Key::AgentPublic(k) => update(&mut self.agent_keys, k, v),
                Key::AgentSession(k) => update(&mut self.agent_sessions, k, v),
                Key::Account(k) => update(&mut self.accounts, k, v),
                Key::ClusterAccount(k) => update(&mut self.cluster_accounts, k, v),
                Key::Template(k) => update(&mut self.templates, k, v),
                Key::SpaceTemplate(k) => update(&mut self.space_templates, k, v),
                Key::Grant(k) => update(&mut self.grants, k, v),
                Key::SpaceGrant(k) => update(&mut self.space_grants, k, v),
                Key::Node(k) => update(&mut self.node_policies, k, v),
            }
        }
        self.pending.apply_set(&mut self.pending_agents);
        self.requested.apply_set(&mut self.requested_keys);
        self.enabled.apply_set(&mut self.enabled_grants);
        self.domains.apply_set(&mut self.domain_allocations);
        self.nodes.apply_set(&mut self.enabled_node_policies);
    }
}
