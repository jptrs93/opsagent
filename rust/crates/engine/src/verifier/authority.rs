//! Resolve every proof against the state immediately preceding the event.
//! In particular, a grant or key in the event cannot authorise itself.
use super::proof::{ed, require, valid_public};
use super::*;
use crate::permissions::{Permissions, Subject};
use datamodel::{
    authority::{self, WriteProof},
    block::{AuthorKind as Kind, EventHeaderSession as Session, MutationKind::*},
};

mod custody;
mod links;
mod sessions;

fn body(m: &CoreMutation) -> Result<Value> {
    Ok(Value::decode(
        m.header.entity_type,
        m.unredacted.as_deref().ok_or(Error::Malformed)?,
    )?)
}

fn signature(
    p: &AuthorityPolicy,
    e: &CoreEvent,
    proof: &WriteProof,
    key: &[u8],
    admission: Option<[u8; 32]>,
) -> Result<()> {
    require(proof.assertion.is_none())?;
    ed(
        key,
        &proof.challenge(&p.tenant, e, admission)?,
        &proof.signature,
    )
}

impl CoreVerifier {
    fn root(&self) -> Result<&RootKey> {
        let Value::Whole(Entity::RootKey(root)) = self.get((ROOT_KEY, 1))? else {
            unreachable!()
        };
        require(root.revoked_at.is_none())?;
        Ok(root)
    }

    pub(super) fn check_root(&self) -> Result<()> {
        let root = self.root()?;
        let control = self.control(1)?;
        let ControlStatementParent::ControlGenesis(genesis) = &control.parent else {
            return Err(Error::Denied);
        };
        require(
            genesis.root_commitment == root.initial_commitment()
                && valid_public(&root.signing_public_key)
                && root.signing_public_key[..] != control.policy.root_signing_public_key.0
                && root.signing_public_key[..] != control.leader.signing_public_key.0,
        )
    }

    pub(super) fn authenticate(
        &self,
        p: &AuthorityPolicy,
        f: &CoreStreamFrame,
        i: usize,
    ) -> Result<()> {
        let e = &f.events[i];
        let h = &e.header;
        let at = f.time;
        let first = &e.mutations[0];
        let op = h.operation_id;
        match op {
            crate::control::APPLY_CONTROL => {
                require(i == 0)?;
                let Value::Whole(Entity::ControlRecord(record)) = body(first)? else {
                    return Err(Error::Denied);
                };
                let prior = self
                    .anchor
                    .as_ref()
                    .map(|a| self.control(a.epoch.0))
                    .transpose()?;
                let upgrade = crate::control::upgrading(prior, &record.statement);
                let mut revoke = BTreeSet::new();
                if upgrade {
                    for (&key, row) in &self.rows {
                        if match &row.value {
                            Some(Value::Whole(Entity::UserSigningKey(k))) => k.revoked_at.is_none(),
                            Some(Value::Whole(Entity::AgentSigningKey(k))) => {
                                k.revoked_at.is_none()
                            }
                            Some(Value::InstanceSession(_)) => true,
                            _ => false,
                        } {
                            revoke.insert(key);
                        }
                    }
                }
                for m in &e.mutations[1..] {
                    if matches!(
                        m.header.entity_type,
                        USER_SIGNING_KEY | AGENT_SIGNING_KEY | INSTANCE_SESSION
                    ) {
                        require(revoke.remove(&(m.header.entity_type, m.header.entity_id)))?;
                        if m.header.entity_type != INSTANCE_SESSION {
                            require(match body(m)? {
                                Value::Whole(Entity::UserSigningKey(k)) => {
                                    k.revoked_at == Some(f.time)
                                }
                                Value::Whole(Entity::AgentSigningKey(k)) => {
                                    k.revoked_at == Some(f.time)
                                }
                                _ => false,
                            })?;
                        }
                    }
                    if m.header.entity_type == NODE && m.header.kind == Create {
                        let Value::Node(n) = body(m)? else {
                            return Err(Error::Denied);
                        };
                        require(
                            (f.block_seq == 1 || !n.worker())
                                && crate::control::members(&record.statement).any(|a| {
                                    a.node_id == n.id
                                        && a.signing_public_key == n.signing_public_key
                                }),
                        )?;
                    }
                }
                require(revoke.is_empty())
            }
            system::BOOTSTRAP_ACCESS | system::PROVISION_SETTINGS => require(
                f.block_seq == 1
                    && h.author_kind == Kind::RootKey
                    && h.author == 0
                    && h.session.is_none()
                    && e.mutations.iter().all(|m| {
                        matches!(m.header.entity_type, SECRET_KEYSLOT | SYSTEM_CONFIG)
                            || (m.header.entity_type, m.header.entity_id) == (ROOT_KEY, 1)
                    }),
            ),
            _ if op >> 16 == datamodel::operation_id::SYSTEM >> 16 => {
                require(
                    h.author_kind == Kind::Node
                        && h.author == self.control(f.epoch)?.leader.node_id
                        && h.session.is_none(),
                )?;
                if op == system::BOOTSTRAP_CLUSTER {
                    require(f.block_seq == 1)?;
                    for m in &e.mutations {
                        require(match body(m)? {
                            Value::Whole(Entity::AuthzGrant(g)) => {
                                *g == crate::builtin::user_visibility()
                            }
                            Value::Whole(Entity::AuthzGrantTemplate(t)) => {
                                crate::builtin::templates().contains(&t)
                            }
                            Value::Node(_) => false,
                            _ => true,
                        })?;
                    }
                }
                if matches!(
                    op,
                    system::CONSUME_USER_INVITE | system::CONSUME_NODE_INVITE
                ) {
                    let prev = &f.events[i.checked_sub(1).ok_or(Error::Denied)?].header;
                    require(
                        links::consume(prev.operation_id) == Some(op)
                            && first.header.entity_id == prev.author,
                    )?;
                }
                Ok(())
            }
            cluster::ACQUIRE_CUSTODY => self.mint(p, f, i),
            _ if op >> 16 == cluster::NODE_REPORT >> 16 => {
                if op == cluster::ACQUIRE_PRIMARY_MATERIAL {
                    self.machine_slot(e, f.epoch)?;
                }
                let proof = p.proof(e, at)?;
                require(
                    h.author_kind == Kind::Node && h.session.is_none() && proof.key_id == h.author,
                )?;
                let node = self.member(h.author)?;
                signature(p, e, &proof, &node.signing_public_key.0, None)
            }
            // TODO Decide who can replace a lost root, and what proof
            // constitutes continuity. Never inherit the legacy reset path.
            client::ROTATE_ROOT_KEY => Err(Error::Denied),
            client::ADMIT_ADMIN | client::CREATE_ROOT_ADMIN | client::RECOVER_ROOT_ADMIN => {
                let proof = p.proof(e, at)?;
                require(
                    h.author_kind == Kind::RootKey
                        && h.author == 1
                        && proof.key_id == 1
                        && h.session.is_none(),
                )?;
                signature(p, e, &proof, &self.root()?.signing_public_key, None)?;
                let Value::User(u) = body(first)? else {
                    return Err(Error::Denied);
                };
                require(u.status == UserStatus::Active)?;
                if matches!(op, client::CREATE_ROOT_ADMIN | client::ADMIT_ADMIN) {
                    let Value::Whole(Entity::AuthzGrant(g)) = body(&e.mutations[1])? else {
                        return Err(Error::Denied);
                    };
                    require(
                        u.invite.is_none()
                            && !g.disabled
                            && g.builtin == AuthzGrantBuiltin::None
                            && matches!(&g.users,AuthzGrantUsers::AuthzExactUsers(a) if a.users==[u.id])
                            && matches!(&g.grant,AuthzGrantGrant::AuthzTemplateGrant(t) if t.template_id==1 && t.args.is_empty()),
                    )?;
                    self.replace_keys(p, u.id, &e.mutations[2..], false)
                } else {
                    require(
                        matches!(
                            self.user(u.id)?.status,
                            UserStatus::Active | UserStatus::RecoveringLocked
                        ) && self
                            .permissions(Subject::User(u.id), false)?
                            .is_cluster_admin(),
                    )?;
                    self.replace_keys(p, u.id, &e.mutations[1..], true)
                }
            }
            client::ENTITY_WRITES if operation::copy_create(e) => self.copy_create(p, e, at),
            client::REDEEM_RECOVERY | client::ACCEPT_INVITE | client::ENROLLMENT_REQUEST => {
                self.link(p, f, i)
            }
            client::ENABLE_WRITES
            | client::REGISTER_USER_KEY
            | client::REVOKE_USER_KEY
            | client::PASSKEY_LOGIN
            | client::PASSKEY_REGISTER
            | client::DELETE_PASSKEY => self.credential_write(p, e, at),
            _ => self.session_write(p, e, at),
        }
    }

    /// Check the local identity against the approved node before
    /// accepting a snapshot addressed to a server-supplied node ID.
    pub fn check_member(&self, id: u64, identifier: &str, signing_key: &[u8]) -> Result<()> {
        let node = self.member(id)?;
        require(
            self.policy.is_some()
                && node.reported.identifier == identifier
                && node.signing_public_key.0 == signing_key,
        )
    }

    fn member(&self, id: u64) -> Result<&public::Node> {
        let Value::Node(n) = self.get((NODE, id))? else {
            unreachable!()
        };
        require(matches!(
            n.status,
            NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
        ))?;
        Ok(n)
    }

    fn user(&self, id: u64) -> Result<&public::User> {
        let Value::User(u) = self.get((USER, id))? else {
            unreachable!()
        };
        Ok(u)
    }

    fn live_keys(&self, user: u64) -> impl Iterator<Item = &UserKey> {
        self.referring((USER, user))
            .filter_map(|k| match self.rows[&k].value.as_ref()? {
                Value::Whole(Entity::UserKey(key)) if key.revoked_at.is_none() => {
                    Some(key.as_ref())
                }
                _ => None,
            })
    }

    fn credential(&self, id: u64, user: u64) -> Result<&UserKey> {
        let Value::Whole(Entity::UserKey(k)) = self.get((USER_KEY, id))? else {
            unreachable!()
        };
        require(
            k.user_id == user
                && k.revoked_at.is_none()
                && self.user(user)?.status == UserStatus::Active,
        )?;
        Ok(k)
    }

    fn new_key(&self, p: &AuthorityPolicy, key: &UserKey) -> Result<()> {
        require(match &key.material {
            UserKeyMaterial::WebAuthnKey(_) => true,
            UserKeyMaterial::ExternalSigningKey(k) => {
                p.allow_external_keys && valid_public(&k.public_key)
            }
        })
    }

    fn replace_keys(
        &self,
        p: &AuthorityPolicy,
        user: u64,
        mutations: &[CoreMutation],
        recovery: bool,
    ) -> Result<()> {
        let mut remaining = BTreeSet::new();
        if recovery {
            remaining.extend(self.live_keys(user).map(|k| k.id));
        }
        let mut replacement = false;
        for m in mutations {
            let Value::Whole(Entity::UserKey(k)) = body(m)? else {
                return Err(Error::Denied);
            };
            require(k.user_id == user)?;
            match m.header.kind {
                Create => {
                    self.new_key(p, &k)?;
                    replacement = true;
                }
                Update => require(remaining.remove(&k.id) && k.revoked_at.is_some())?,
                _ => return Err(Error::Denied),
            }
        }
        require(replacement && remaining.is_empty())
    }

    fn credential_write(&self, p: &AuthorityPolicy, e: &CoreEvent, at: i64) -> Result<()> {
        let h = &e.header;
        let proof = p.proof(e, at)?;
        require(h.author_kind == Kind::User)?;
        let parent = self.credential(proof.key_id, h.author)?;
        p.user_key(parent, &proof, &proof.challenge(&p.tenant, e, None)?)?;
        match body(e.mutations.last().unwrap())? {
            Value::Whole(Entity::UserSigningKey(k)) => {
                require(
                    k.user_id == h.author
                        && k.user_key_id == parent.id
                        && k.expires_at > at
                        && h.session == Some(Session::UserSessionId(k.session_id))
                        && valid_public(&k.public_key),
                )?;
                Ok(())
            }
            Value::Whole(Entity::UserKey(k)) => {
                require(k.user_id == h.author)?;
                require(matches!(h.session, None | Some(Session::UserSessionId(_))))?;
                if matches!(
                    h.operation_id,
                    client::PASSKEY_REGISTER | client::REGISTER_USER_KEY
                ) {
                    self.new_key(p, &k)
                } else {
                    Ok(())
                }
            }
            _ => Err(Error::Denied),
        }
    }
}
