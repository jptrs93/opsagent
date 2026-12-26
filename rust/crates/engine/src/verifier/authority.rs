//! Resolve every proof against the state immediately preceding the event.
//! In particular, a grant or key in the event cannot authorise itself.
use super::proof::{ed, require, valid_public};
use super::*;
use crate::control::effects;
use crate::permissions::{Permissions, Subject};
use datamodel::custody::{Holder, Scope};
use datamodel::{
    authority::{self, WriteProof},
    block::{AuthorKind as Kind, EventHeaderSession as Session, MutationKind::*},
    views::{core as core_views, unredacted as visible_views},
};

mod custody;
mod links;
mod release;
mod sessions;

fn fields(m: &CoreMutation, series: u32) -> Result<&[u8]> {
    require(m.header.entity_type == series)?;
    m.unredacted.as_deref().ok_or(Error::Malformed)
}

fn body(m: &CoreMutation) -> Result<Value> {
    Ok(Value::decode(
        m.header.entity_type,
        m.unredacted.as_deref().ok_or(Error::Malformed)?,
    )?)
}

pub(crate) fn recovery_user(e: &CoreEvent) -> Result<u64> {
    if e.header.operation_id == client::REDEEM_RECOVERY {
        let first = e.mutations.first().ok_or(Error::Denied)?;
        require(first.header.entity_type == USER)?;
        return Ok(first.header.entity_id);
    }
    let last = e.mutations.last().ok_or(Error::Denied)?;
    let key = core_views::UserKeyView::validate(fields(last, USER_KEY)?)?;
    Ok(key.user_id())
}

fn approval_grant(g: &core_views::AuthzGrantView<&[u8]>, user: u64) -> bool {
    !g.disabled()
        && g.builtin() == AuthzGrantBuiltin::None
        && matches!(g.users(), core_views::AuthzGrantUsersView::AuthzExactUsers(a) if a.users().eq([user]))
}

fn signature(
    p: &AuthorityPolicy,
    e: &CoreEvent,
    proof: &WriteProof,
    key: &[u8],
    admission: Option<[u8; 32]>,
) -> Result<()> {
    require(proof.scheme == datamodel::authority::ProofScheme::Ed25519)?;
    ed(
        key,
        &proof.challenge(&p.tenant, e, admission)?,
        &proof.signature,
    )
}

impl CoreVerifier {
    pub(super) fn authenticate(
        &self,
        p: &AuthorityPolicy,
        control: &::control::Verified,
        f: &CoreStreamFrame,
        i: usize,
        e: &CoreEvent,
    ) -> Result<()> {
        // State and access checks use the core projection. Proofs always
        // use the original write in the frame, in its original order.
        let write = &f.events[i];
        let h = &write.header;
        let at = f.time;
        let first = &e.mutations[0];
        let op = h.operation_id;
        match op {
            // Ahead of the arm of the system operations: the rows are
            // those before the write, which can admit the node of its leader.
            crate::control::APPLY_CONTROL => Ok(()),
            system::BOOTSTRAP_ACCESS | system::PROVISION_SETTINGS => require(
                f.block_seq == 1
                    && h.author_kind == Kind::Root
                    && h.author == 0
                    && h.session.is_none()
                    && e.mutations.iter().all(|m| {
                        matches!(
                            m.header.entity_type,
                            GUARD_KEY | GUARD_KEY_RECOVERY | SYSTEM_CONFIG
                        )
                    }),
            ),
            _ if op >> 16 == datamodel::operation_id::SYSTEM >> 16 => {
                let leader = ::control::leader(&control.state).id;
                require(
                    h.author_kind == Kind::Node
                        && h.author == self.principal_node(leader)?.id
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
                    let prev = &f.events[i.checked_sub(1).ok_or(Error::Denied)?];
                    require(
                        prev.write_seq.checked_add(1) == Some(e.write_seq)
                            && links::consume(prev.header.operation_id) == Some(op)
                            && first.header.entity_id == prev.header.author,
                    )?;
                }
                Ok(())
            }
            cluster::ACQUIRE_CUSTODY => self.mint(
                control,
                f.epoch,
                e,
                next_event(f, i).as_deref().ok_or(Error::Denied)?,
            ),
            cluster::REWRAP_CUSTODY => {
                let proof = p.proof(write, at)?;
                require(
                    h.author_kind == Kind::Node && h.session.is_none() && proof.key_id == h.author,
                )?;
                let node = self.member(h.author)?;
                signature(p, write, &proof, &node.signing_key.public_key.0, None)?;
                self.rewrap(&control.state, node, first)
            }
            _ if op >> 16 == cluster::NODE_REPORT >> 16 => {
                let proof = p.proof(write, at)?;
                require(
                    h.author_kind == Kind::Node && h.session.is_none() && proof.key_id == h.author,
                )?;
                let node = self.member(h.author)?;
                signature(p, write, &proof, &node.signing_key.public_key.0, None)
            }
            client::REWRAP_RECOVERY | client::RETIRE_RECOVERY_COPIES => {
                proof::verify_root_write(control, write, at)
            }
            client::ADMIT_ADMIN | client::RECOVER_ROOT_ADMIN => {
                proof::verify_root_write(control, write, at)?;
                if op == client::ADMIT_ADMIN {
                    let u = visible_views::UserView::validate(fields(first, USER)?)?;
                    require(u.status() == UserStatus::Active)?;
                    let g = core_views::AuthzGrantView::validate(fields(&e.mutations[1], GRANT)?)?;
                    require(
                        u.invite().is_none()
                            && approval_grant(&g, u.id())
                            && matches!(g.grant(),core_views::AuthzGrantGrantView::AuthzTemplateGrant(t) if t.template_id()==1 && t.args().next().is_none()),
                    )?;
                    self.replace_keys(u.id(), &e.mutations[2..], false)
                } else {
                    let user = recovery_user(e)?;
                    let prior = self.user(user)?;
                    require(
                        self.permissions(Subject::User(user), false)?
                            .is_cluster_admin(),
                    )?;
                    let keys = match prior.status {
                        UserStatus::RecoveringLocked => {
                            let mut expected = prior.clone();
                            expected.status = UserStatus::Active;
                            require(matches!(body(first)?,Value::User(u) if *u == expected))?;
                            &e.mutations[1..]
                        }
                        UserStatus::Active => &e.mutations[..],
                        _ => return Err(Error::Denied),
                    };
                    self.replace_keys(user, keys, true)
                }
            }
            client::REGISTER_LINK_KEY if operation::copy_create(e) => {
                self.copy_create(p, write, at)
            }
            client::REDEEM_RECOVERY | client::ACCEPT_INVITE | client::ENROLLMENT_REQUEST => {
                self.link(p, write, e, at, next_event(f, i).as_deref())
            }
            client::ENABLE_WRITES | client::REGISTER_USER_KEY | client::REVOKE_USER_KEY => {
                self.credential_write(p, write, e, at)
            }
            _ => self.signed_write(p, write, e, at),
        }
    }

    /// Check the local identity against the approved node before
    /// accepting a snapshot addressed to a server-supplied node ID.
    pub fn check_member(
        &self,
        id: u64,
        tls_key_fingerprint: &[u8; 32],
        signing_key: &NodeSigningKey,
    ) -> Result<()> {
        let node = self.member(id)?;
        require(
            self.policy.is_some()
                && node.reported.tls_key_fingerprint == *tls_key_fingerprint
                && node.signing_key == *signing_key,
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

    pub(super) fn principal_node(&self, principal: u32) -> Result<&public::Node> {
        let node = self.bound(principal).ok_or(Error::Denied)?;
        let Value::Node(n) = self.get((NODE, node))? else {
            unreachable!()
        };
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
                Value::Whole(Entity::UserKey(key)) if key.status == UserKeyStatus::Active => {
                    Some(key.as_ref())
                }
                _ => None,
            })
    }

    pub(super) fn retain_signing_key(&self, id: u64) -> Result<()> {
        let Value::Whole(Entity::UserKey(key)) = self.get((USER_KEY, id))? else {
            return Err(Error::Denied);
        };
        crate::hold(
            self.user(key.user_id)?.status != UserStatus::Active
                || self.live_keys(key.user_id).any(|k| k.id != id),
            &crate::law::USER_KEY_RETAIN_SIGNING_KEY,
        )
    }

    fn credential(&self, id: u64, user: u64) -> Result<&UserKey> {
        let Value::Whole(Entity::UserKey(k)) = self.get((USER_KEY, id))? else {
            unreachable!()
        };
        require(
            k.user_id == user
                && k.status == UserKeyStatus::Active
                && self.user(user)?.status == UserStatus::Active,
        )?;
        Ok(k)
    }

    fn replace_keys(&self, user: u64, mutations: &[CoreMutation], recovery: bool) -> Result<()> {
        let (new, old) = mutations.split_last().ok_or(Error::Denied)?;
        let mut live = self.live_keys(user);
        require(recovery || old.is_empty())?;
        for mutation in old {
            let mut expected = live.next().ok_or(Error::Denied)?.clone();
            expected.status = UserKeyStatus::Revoked;
            require(
                mutation.header.kind == Update
                    && matches!(body(mutation)?, Value::Whole(Entity::UserKey(key)) if *key == expected),
            )?;
        }
        require(!recovery || live.next().is_none())?;
        let Value::Whole(Entity::UserKey(key)) = body(new)? else {
            return Err(Error::Denied);
        };
        require(
            new.header.kind == Create && key.user_id == user && key.status == UserKeyStatus::Active,
        )?;
        proof::validate_credential(&key.material)
    }

    fn credential_write(
        &self,
        p: &AuthorityPolicy,
        write: &CoreEvent,
        core: &CoreEvent,
        at: i64,
    ) -> Result<()> {
        let h = &write.header;
        let proof = p.proof(write, at)?;
        require(h.author_kind == Kind::User && h.session.is_none())?;
        let parent = self.credential(proof.key_id, h.author)?;
        p.user_key(
            datamodel::views::of(parent).as_ref(),
            &proof,
            write,
            None,
            None,
        )?;
        match body(core.mutations.last().unwrap())? {
            Value::Whole(Entity::UserSigningKey(k)) => {
                require(
                    k.user_id == h.author
                        && k.user_key_id == parent.id
                        && valid_public(&k.public_key),
                )?;
                Ok(())
            }
            Value::Whole(Entity::UserKey(k)) => {
                require(k.user_id == h.author)?;
                if h.operation_id == client::REGISTER_USER_KEY {
                    proof::validate_credential(&k.material)?;
                }
                Ok(())
            }
            _ => Err(Error::Denied),
        }
    }
}

impl CoreVerifier {
    /// `after` is the control state that the decision results in. The
    /// rows and `self.control` are still those before it.
    pub(super) fn check_effects(
        &self,
        after: &::control::Verified,
        write: &CoreEvent,
    ) -> Result<()> {
        let (first, written) = write.mutations.split_first().ok_or(Error::Malformed)?;
        let replacement = core_views::ControlWriteView::validate(fields(first, CONTROL_WRITE)?)?
            .changes()
            .effects()
            .is_some();
        let before = self.control.as_ref();
        let t = before.map(|before| ::control::transition(&before.state, &after.state));
        let inventory = self.control_inventory(t.as_ref())?;
        let (nodes, leader) = effects::supplied(&after.state, replacement, &inventory, written)?;
        let expected = effects::derive(
            t.as_ref(),
            &after.state,
            replacement,
            &inventory,
            &effects::Supplied {
                nodes: &nodes,
                leader: leader.as_ref(),
            },
        )?;
        effects::check(&expected, written)?;
        for (effect, m) in expected.iter().zip(written) {
            if effect.hidden == effects::Hidden::Kept && m.header.kind == Update {
                let key = (m.header.entity_type, m.header.entity_id);
                crate::hold(self.rows[&key].parts == m.commitments, effect.law)?;
            }
        }
        crate::permit(
            before.is_none()
                || effects::leader_node(&after.state, &inventory, &expected)
                    == Some(write.header.author),
            &crate::law::CONTROL_WRITE_APPLY_CONTROL,
        )
    }

    fn rewrap(
        &self,
        state: &datamodel::control::ControlState,
        node: &public::Node,
        m: &CoreMutation,
    ) -> Result<()> {
        let Value::CustodialKeyRecovery(copy) = body(m)? else {
            return Err(Error::Denied);
        };
        let Value::Whole(Entity::CustodialKey(key)) = self.get((CUSTODIAL_KEY, copy.key_id))?
        else {
            unreachable!()
        };
        let principal = node.principal_id.ok_or(Error::Denied)?;
        let scope = key.scope();
        let holder = match scope {
            Scope::Leader => Holder::LeaderAndStandbys,
            _ => {
                let held = ::control::entitlement(state, principal).ok_or(Error::Denied)?;
                Holder::Entitlement(held.value.id)
            }
        };
        require(crate::custody::may_act(state, principal, holder, scope))?;
        if let public::CustodialKeyRecoveryMaterial::Threshold(points) = &copy.material {
            let held = self.referring((CUSTODIAL_KEY, key.id)).any(|k| {
                matches!(
                    self.rows[&k].value.as_ref(),
                    Some(Value::Whole(Entity::CustodianPair(p)))
                        if p.holder() == holder
                            && p.custodian_point == points.custodian_point
                            && p.leader_point == points.leader_point
                )
            });
            crate::hold(held, &crate::law::CUSTODIAL_KEY_RECOVERY_REWRAP_PAIR)?;
        }
        Ok(())
    }
}
