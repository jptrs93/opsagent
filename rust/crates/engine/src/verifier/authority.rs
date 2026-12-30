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
};

mod custody;
mod links;
mod release;
mod sessions;

pub(crate) fn recovery_user(e: &CoreEvent) -> Result<u64> {
    if e.header.operation_id == client::REDEEM_RECOVERY {
        let first = e.mutations.first().ok_or(Error::Denied)?;
        require(first.header.entity_type == USER)?;
        return Ok(first.header.entity_id);
    }
    let last = e.mutations.last().ok_or(Error::Denied)?;
    Ok(stated::<UserKey>(last)?.user_id())
}

fn signature(
    p: &AuthorityPolicy,
    e: &CoreEvent,
    proof: &WriteProof,
    key: &[u8],
    context: Option<[u8; 32]>,
) -> Result<()> {
    require(proof.scheme == datamodel::authority::ProofScheme::Ed25519)?;
    ed(
        key,
        &proof.challenge(&p.tenant, e, context)?,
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
        previous: Option<[u8; 32]>,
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
                    h.author_kind == Kind::ControlPrincipal
                        && h.author == u64::from(leader)
                        && h.session.is_none(),
                )?;
                if op == system::BOOTSTRAP_CLUSTER {
                    require(f.block_seq == 1)?;
                    for m in &e.mutations {
                        require(match m.header.entity_type {
                            CLUSTER_GRANT => {
                                stated::<ClusterGrant>(m)?
                                    == datamodel::views::of(&crate::builtin::user_visibility())
                            }
                            CLUSTER_GRANT_TEMPLATE => {
                                stated::<ClusterGrantTemplate>(m)?
                                    == datamodel::views::of(&crate::builtin::cluster_admin())
                            }
                            SPACE_GRANT_TEMPLATE => {
                                stated::<SpaceGrantTemplate>(m)?
                                    == datamodel::views::of(&crate::builtin::space_admin())
                            }
                            NODE => false,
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
            cluster::ACME_ATTEMPT_FAILURE
            | cluster::REWRAP_CUSTODY
            | cluster::REPORT_INVENTORY
            | cluster::PUBLISH_CONNECTIVITY => {
                let proof = p.proof(write, at)?;
                require(
                    h.author_kind == Kind::ControlPrincipal
                        && h.session.is_none()
                        && proof.key_id == h.author,
                )?;
                let id = u32::try_from(h.author).map_err(|_| Error::Denied)?;
                let state = &control.state;
                let principal = ::control::principal(state, id).ok_or(Error::Denied)?;
                signature(
                    p,
                    write,
                    &proof,
                    &principal.keys.signing_key.public_key,
                    None,
                )?;
                if op == cluster::ACME_ATTEMPT_FAILURE {
                    require(::control::leader(state).id == id)
                } else if op == cluster::PUBLISH_CONNECTIVITY {
                    require(crate::hosting::publisher(state, id))
                } else if op == cluster::REPORT_INVENTORY {
                    require(
                        ::control::is_member(state, id)
                            || ::control::entitlement(state, id).is_some(),
                    )
                } else {
                    self.rewrap(state, id, first)
                }
            }
            _ if op >> 16 == cluster::NODE_REPORT >> 16 => {
                let proof = p.proof(write, at)?;
                require(
                    h.author_kind == Kind::Node && h.session.is_none() && proof.key_id == h.author,
                )?;
                let node = self.member(h.author)?;
                signature(p, write, &proof, node.signing_key().public_key(), None)
            }
            client::REWRAP_RECOVERY | client::RETIRE_RECOVERY_COPIES => {
                proof::verify_root_write(control, write, at, previous)
            }
            client::ADMIT_ADMIN | client::RECOVER_ROOT_ADMIN => {
                proof::verify_root_write(control, write, at, previous)?;
                if op == client::ADMIT_ADMIN {
                    let u = stated::<User>(first)?;
                    require(u.status() == UserStatus::Active)?;
                    let g = stated::<ClusterGrant>(&e.mutations[2])?;
                    require(
                        u.invite().is_none()
                            && !g.disabled()
                            && g.builtin() == ClusterGrantBuiltin::None
                            && matches!(g.subjects(),ClusterGrantSubjectsView::AuthzExactUsers(v) if v.users().eq([u.id()]))
                            && matches!(
                                g.terms().grant(),
                                ClusterGrantTermsGrantView::ClusterGrantTemplateId(1)
                            ),
                    )?;
                    self.replace_keys(u.id(), &e.mutations[3..], false)
                } else {
                    let user = recovery_user(e)?;
                    let prior = self.get::<User>(user)?;
                    require(
                        self.permissions(Subject::User(user), false)?
                            .is_cluster_admin(),
                    )?;
                    let keys = match prior.status() {
                        UserStatus::RecoveringLocked => {
                            let expected = prior.with(|u| u.status(UserStatus::Active))?;
                            require(stated::<User>(first)? == expected)?;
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
                self.credential_write(p, write, e, at, previous)
            }
            _ => self.signed_write(p, write, e, at, previous),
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
        if crate::hosting::standalone(id) {
            let state = &self.control().ok_or(Error::Denied)?.state;
            let p = ::control::principal(state, id as u32).ok_or(Error::Denied)?;
            return require(
                self.policy.is_some()
                    && crate::hosting::principal_route(p.id) == id
                    && self.bound(p.id).is_none()
                    && ::control::has_participant_role(state, p.id)
                    && p.keys.tls_key_fingerprint == Some(*tls_key_fingerprint)
                    && p.keys.signing_key.public_key == signing_key.public_key.0,
            );
        }
        let node = self.member(id)?;
        require(
            self.policy.is_some()
                && node.reported().tls_key_fingerprint() == *tls_key_fingerprint
                && node.signed_by(signing_key),
        )
    }

    fn member(&self, id: u64) -> Result<visible::NodeView<&[u8]>> {
        let n = self.get::<Node>(id)?;
        require(matches!(
            n.status(),
            NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
        ))?;
        Ok(n)
    }

    fn live_keys(&self, user: u64) -> impl Iterator<Item = UserKeyView<&[u8]>> {
        self.referring((USER, user))
            .filter(|(series, _)| *series == USER_KEY)
            .filter_map(|k| self.rows[&k].value.as_ref())
            .map(UserKey::visible)
            .filter(|k| k.status() == UserKeyStatus::Active)
    }

    pub(super) fn retain_signing_key(&self, id: u64) -> Result<()> {
        let user = self.get::<UserKey>(id)?.user_id();
        crate::hold(
            self.get::<User>(user)?.status() != UserStatus::Active
                || self.live_keys(user).any(|k| k.id() != id),
            &crate::law::USER_KEY_RETAIN_SIGNING_KEY,
        )
    }

    fn credential(&self, id: u64, user: u64) -> Result<UserKeyView<&[u8]>> {
        let k = self.get::<UserKey>(id)?;
        require(
            k.user_id() == user
                && k.status() == UserKeyStatus::Active
                && self.get::<User>(user)?.status() == UserStatus::Active,
        )?;
        Ok(k)
    }

    fn replace_keys(&self, user: u64, mutations: &[CoreMutation], recovery: bool) -> Result<()> {
        let (new, old) = mutations.split_last().ok_or(Error::Denied)?;
        let mut live = self.live_keys(user);
        require(recovery || old.is_empty())?;
        for mutation in old {
            let expected = revoked(&live.next().ok_or(Error::Denied)?)?;
            require(mutation.header.kind == Update && stated::<UserKey>(mutation)? == expected)?;
        }
        require(!recovery || live.next().is_none())?;
        let key = stated::<UserKey>(new)?;
        require(
            new.header.kind == Create
                && key.user_id() == user
                && key.status() == UserKeyStatus::Active,
        )?;
        proof::validate_credential(key.material())
    }

    fn credential_write(
        &self,
        p: &AuthorityPolicy,
        write: &CoreEvent,
        core: &CoreEvent,
        at: i64,
        context: Option<[u8; 32]>,
    ) -> Result<()> {
        let h = &write.header;
        let proof = p.proof(write, at)?;
        require(h.author_kind == Kind::User && h.session.is_none())?;
        let parent = self.credential(proof.key_id, h.author)?;
        p.user_key(parent, &proof, write, context, None)?;
        let last = core.mutations.last().unwrap();
        if last.header.entity_type == USER_SIGNING_KEY {
            let k = stated::<UserSigningKey>(last)?;
            return require(
                k.user_id() == h.author
                    && k.user_key_id() == parent.id()
                    && valid_public(&k.public_key()),
            );
        }
        let k = stated::<UserKey>(last)?;
        require(k.user_id() == h.author)?;
        if h.operation_id == client::REGISTER_USER_KEY {
            proof::validate_credential(k.material())?;
        }
        Ok(())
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
        let replacement = stated::<ControlWrite>(first)?.changes().effects().is_some();
        let before = self.control.as_ref();
        let t = before.map(|before| ::control::transition(&before.state, &after.state));
        let inventory = self.control_inventory(t.as_ref())?;
        let expected = effects::replay(t.as_ref(), &after.state, replacement, &inventory, written)?;
        for (effect, m) in expected.iter().zip(written) {
            if effect.hidden == effects::Hidden::Kept && m.header.kind == Update {
                let key = (m.header.entity_type, m.header.entity_id);
                crate::hold(self.rows[&key].parts == m.commitments, effect.law)?;
            }
        }
        crate::permit(
            before.is_none()
                || u64::from(::control::leader(&after.state).id) == write.header.author,
            &crate::law::CONTROL_WRITE_APPLY_CONTROL,
        )
    }

    fn rewrap(
        &self,
        state: &datamodel::control::ControlState,
        principal: u32,
        m: &CoreMutation,
    ) -> Result<()> {
        let copy = stated::<CustodialKeyRecovery>(m)?;
        let key = self.get::<CustodialKey>(copy.key_id())?;
        let scope = Scope::from(key.scope());
        let holder = match scope {
            Scope::Leader => Holder::LeaderAndStandbys,
            _ => {
                let held = ::control::entitlement(state, principal).ok_or(Error::Denied)?;
                Holder::Entitlement(held.value.id)
            }
        };
        require(crate::custody::may_act(state, principal, holder, scope))?;
        if let visible::CustodialKeyRecoveryMaterialView::Threshold(points) = copy.material() {
            let held = self
                .referring((CUSTODIAL_KEY, key.id()))
                .filter(|(series, _)| *series == CUSTODIAN_PAIR)
                .filter_map(|k| self.rows[&k].value.as_ref())
                .map(CustodianPair::visible)
                .any(|p| {
                    Holder::from(p.holder()) == holder
                        && p.custodian_point() == points.custodian_point()
                        && p.leader_point() == points.leader_point()
                });
            crate::hold(held, &crate::law::CUSTODIAL_KEY_RECOVERY_REWRAP_PAIR)?;
        }
        Ok(())
    }
}
