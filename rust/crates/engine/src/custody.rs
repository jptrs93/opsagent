//! Inline consequences reserve epochs. Only an authenticated acquisition
//! can establish one, and only after its participants persist their parts.
use crate::{
    Engine, EntityRecord, EntityType, Error, Mutation, Result, WriteContext, hold, law,
    operations::system, series::*, verifier::proof::require,
};
use curve25519_dalek::{ristretto::CompressedRistretto, traits::IsIdentity};
use datamodel::partitions::{redacted as private, unredacted as public};
use datamodel::views::{ViewRecord, core::CustodialKeyRecoveryView};
use datamodel::{
    Record,
    block::{AuthorKind, MutationHeader, MutationKind, WriteEvent},
    control::ControlState,
    custody::{Holder, Scope},
    entities::core::*,
    operation_id::{client, cluster},
    protocols::{
        CustodyKeyContext, CustodySource, CustodySourceHolder, KeyRequest, ProposalHeader,
        ProposedWrite,
    },
    views::redacted::CustodialKeyRecoveryMaterialView,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub(crate) mod epochs;
pub(crate) mod guard;
pub mod reconcile;
mod recovery;
pub use guard::FIRST_GUARD_VERSION;
pub use reconcile::{KeyInventory, reconcile};

#[derive(Default, PartialEq)]
pub(crate) struct Changes {
    pub created: Vec<SpaceNumber>,
    pub deleted: Vec<SpaceNumber>,
    /// The first epochs of the ingress scope and of the leader scope.
    pub founding: bool,
}

fn empty_inventory() -> KeyMaterialStatus {
    KeyMaterialStatus {
        guard_keys: vec![],
        private_keys: vec![],
        leader_shares: vec![],
        custodian_shares: vec![],
    }
}

pub(crate) fn may_act(state: &ControlState, principal: u32, holder: Holder, scope: Scope) -> bool {
    match holder {
        Holder::Entitlement(id) => ::control::entitlement(state, principal).is_some_and(|e| {
            e.value.id == id && ::control::covers(&e.value.selectors, &scope.into())
        }),
        Holder::LeaderAndStandbys => {
            ::control::leader(state).id == principal && scope == Scope::Leader
        }
    }
}

/// The epoch is the leadership epoch of the block that holds the contribution.
pub(crate) fn check_offer(
    control: &::control::Verified,
    epoch: u64,
    offer: &MintOffer,
) -> Result<()> {
    let state = &control.state;
    let t = &offer.terms;
    let leader = ::control::leader(state);
    hold(
        t.cluster == control.cluster_id
            && t.leader == leader.id
            && u64::from(t.leadership_epoch.0) == epoch,
        &law::CUSTODIAN_CONTRIBUTION_CURRENT_OFFER,
    )?;
    let recipient = ::control::custody_recipient(state);
    hold(
        t.recovery_recipient == WrappingKeyRef::from(recipient)
            && t.recovery_key_hash
                == <[u8; 32]>::from(Sha256::digest(&recipient.value.wrapping_key.public_key)),
        &law::CUSTODIAN_CONTRIBUTION_RECOVERY_RECIPIENT,
    )?;
    hold(
        match t.holder() {
            Holder::Entitlement(id) => state
                .custody_entitlements
                .iter()
                .any(|e| e.value.id == id && ::control::covers(&e.value.selectors, &t.scope.kind)),
            Holder::LeaderAndStandbys => t.scope() == Scope::Leader,
        },
        &law::CUSTODIAN_CONTRIBUTION_OFFER_HOLDER,
    )?;
    crate::control::verify_bytes(
        &leader.keys.signing_key.public_key,
        &t.digest(),
        &offer.signature,
    )
}

/// A key record enters the state only through the operation that owns it.
/// The founding block holds the first guard key and its recovery copy.
pub(crate) fn check_key_event<'a>(
    block: u64,
    op: u32,
    changes: impl IntoIterator<Item = &'a MutationHeader>,
) -> Result<()> {
    use MutationKind::*;
    let founding = block == 1 && op == system::BOOTSTRAP_ACCESS;
    for h in changes {
        let first = founding && h.entity_id == 1;
        let owned = match (h.entity_type, h.kind) {
            (PARTICIPANT_CONNECTIVITY, Create | Update) => op == cluster::PUBLISH_CONNECTIVITY,
            (PARTICIPANT_CONNECTIVITY, _) => false,
            (PRINCIPAL_INVENTORY, Create | Update) => {
                op == cluster::REPORT_INVENTORY || op == system::ACQUIRE_CUSTODY
            }
            (PRINCIPAL_INVENTORY, Delete) => false,
            (GUARD_KEY, Create) => {
                first || op == client::ROTATE_GUARD_KEY || op == system::APPLY_CONTROL
            }
            (GUARD_KEY, Update) => op == system::ESTABLISH_GUARD_KEY,
            (GUARD_KEY, Delete) => return Err(Error::Law(&law::GUARD_KEY_RETAINED)),
            (GUARD_KEY_RECOVERY, Create) => {
                first
                    || op == system::ESTABLISH_GUARD_KEY
                    || op == system::REWRAP_GUARD_KEY
                    || op == client::REWRAP_RECOVERY
            }
            (CUSTODIAL_KEY_RECOVERY, Create) => {
                op == system::ACQUIRE_CUSTODY
                    || op == cluster::REWRAP_CUSTODY
                    || op == client::REWRAP_RECOVERY
            }
            (GUARD_KEY_RECOVERY | CUSTODIAL_KEY_RECOVERY, Delete) => {
                op == client::RETIRE_RECOVERY_COPIES
            }
            (GUARD_KEY_RECOVERY, Update) => {
                return Err(Error::Law(&law::GUARD_KEY_RECOVERY_NEVER_UPDATED));
            }
            (CUSTODIAL_KEY_RECOVERY, Update) => {
                return Err(Error::Law(&law::CUSTODIAL_KEY_RECOVERY_NEVER_UPDATED));
            }
            (CUSTODIAN_PAIR, Create) => {
                op == system::ACQUIRE_CUSTODY || op == system::APPLY_CONTROL
            }
            (GUARD_KEY | GUARD_KEY_RECOVERY | CUSTODIAL_KEY_RECOVERY | CUSTODIAN_PAIR, Clone) => {
                false
            }
            _ => true,
        };
        require(owned)?;
    }
    Ok(())
}

pub(crate) fn lost_pairs<'a>(
    losses: &[::control::EntitlementLoss],
    keys: &[CustodialKey],
    pairs: &'a [CustodianPair],
) -> Vec<&'a CustodianPair> {
    let mut lost: Vec<_> = pairs
        .iter()
        .filter(|pair| {
            let Holder::Entitlement(id) = pair.holder() else {
                return false;
            };
            let key = keys
                .iter()
                .find(|k| k.id == pair.key_id)
                .expect("a pair names a retained key");
            losses
                .iter()
                .any(|loss| loss.entitlement_id == id && loss.lost(&key.scope.kind))
        })
        .collect();
    lost.sort_by_key(|pair| pair.id);
    lost
}

fn point(bytes: [u8; 32]) -> Option<curve25519_dalek::RistrettoPoint> {
    CompressedRistretto(bytes)
        .decompress()
        .filter(|p| !p.is_identity())
}

pub(crate) fn sums(custodian: [u8; 32], leader: [u8; 32], public: [u8; 32]) -> bool {
    point(custodian)
        .zip(point(leader))
        .is_some_and(|(custodian, leader)| Some(custodian + leader) == point(public))
}

/// The proofs of the pairs of a leader replacement bind the head before the
/// decision, since the decision commits to those pairs. Every other pair
/// binds the head in force.
pub(crate) fn check_pair(
    control: &::control::Verified,
    proof_head: [u8; 32],
    suite: CustodySuite,
    key: CustodialKey,
    pair: &CustodianPair,
) -> Result<()> {
    let holder = pair.holder();
    hold(
        holder.entitlement().is_none_or(|id| {
            control
                .state
                .custody_entitlements
                .iter()
                .any(|e| e.value.id == id && ::control::covers(&e.value.selectors, &key.scope.kind))
        }),
        &law::CUSTODIAN_PAIR_LIVE_HOLDER,
    )?;
    hold(
        (holder == Holder::LeaderAndStandbys) == (key.scope() == Scope::Leader),
        &law::CUSTODIAN_PAIR_LEADER_SCOPE,
    )?;
    hold(
        suite == CustodySuite::Tdh2a,
        &law::CUSTODIAN_PAIR_THRESHOLD_SUITE,
    )?;
    hold(
        key.public_key().is_some(),
        &law::CUSTODIAN_PAIR_ESTABLISHED_KEY,
    )?;
    let context = CustodyKeyContext {
        cluster: control.cluster_id,
        suite,
        key,
    };
    hold(
        ::custody::valid_pair(&context, pair, proof_head),
        &law::CUSTODIAN_PAIR_VERIFIED_PAIR,
    )
}

pub(crate) fn wrap_hash(copy: &CustodialKeyRecoveryView) -> [u8; 32] {
    match copy.redacted().material() {
        CustodialKeyRecoveryMaterialView::Standard(s) => {
            Sha256::digest(s.wrapped_private_key().as_bytes())
        }
        CustodialKeyRecoveryMaterialView::Threshold(s) => {
            Sha256::digest(s.wrapped_custodian_share().as_bytes())
        }
    }
    .into()
}

pub(crate) struct Establishment<'a> {
    pub control_head: [u8; 32],
    pub contribution: &'a CustodianContribution,
    pub before: &'a CustodialKey,
    pub after: &'a CustodialKey,
    pub copy: &'a public::CustodialKeyRecovery,
    pub wrap: [u8; 32],
    pub pair: Option<&'a CustodianPair>,
}

pub(crate) fn check_establishment(e: &Establishment<'_>) -> Result<()> {
    let t = &e.contribution.offer.terms;
    hold(
        t.key_id == e.before.id
            && t.key_epoch == e.before.epoch
            && t.scope == e.before.scope
            && e.before.public_key().is_none(),
        &law::CUSTODIAN_CONTRIBUTION_PENDING_EPOCH,
    )?;
    hold(
        t.leader_point.is_some() == e.pair.is_some(),
        &law::CUSTODIAN_CONTRIBUTION_SUITE,
    )?;
    let confirmation = e.contribution.confirmation();
    let minted = ::custody::minted(&e.contribution.offer, &confirmation, e.control_head);
    hold(
        minted.is_some_and(|minted| minted.key == *e.after)
            && e.pair.is_none_or(|pair| {
                pair.key_id == t.key_id
                    && pair.holder() == t.holder()
                    && Some(pair.leader_point) == t.leader_point
                    && pair.custodian_point == e.contribution.custodian_point
            }),
        &law::CUSTODIAN_CONTRIBUTION_ESTABLISHMENT,
    )?;
    let points = match (&e.copy.material, e.pair) {
        (public::CustodialKeyRecoveryMaterial::Standard(_), None) => true,
        (public::CustodialKeyRecoveryMaterial::Threshold(v), Some(pair)) => {
            v.leader_point == pair.leader_point && v.custodian_point == pair.custodian_point
        }
        _ => return Err(Error::Law(&law::CUSTODIAL_KEY_RECOVERY_SUITE)),
    };
    hold(
        points
            && e.copy.key_id == e.after.id
            && e.copy.recipient == t.recovery_recipient
            && e.contribution.recovery_hash == e.wrap,
        &law::CUSTODIAL_KEY_RECOVERY_ORIGINAL_WRAP,
    )
}

pub(crate) fn replacement_pairs(live: &[CustodianPair], supplied: &[CustodianPair]) -> Result<()> {
    let mut replaced = BTreeSet::new();
    for pair in supplied {
        hold(
            live.iter()
                .any(|old| old.key_id == pair.key_id && old.holder() == pair.holder())
                && replaced.insert((pair.key_id, pair.holder())),
            &law::CONTROL_EFFECTS_LEADER_REPLACEMENT,
        )?;
    }
    hold(
        live.iter()
            .all(|old| replaced.contains(&(old.key_id, old.holder()))),
        &law::CONTROL_EFFECTS_LEADER_REPLACEMENT,
    )
}

impl Engine {
    pub fn records<T: EntityRecord>(&self) -> Result<Vec<T>> {
        self.live(T::TYPE as u32)
            .map(|id| self.latest::<T>(id).map(|r| r.unwrap().value.unwrap()))
            .collect()
    }

    pub(crate) fn record_views<T: EntityRecord + ViewRecord>(
        &self,
    ) -> impl Iterator<Item = Result<T::View>> + '_ {
        self.live(T::TYPE as u32)
            .map(|id| self.latest_view::<T>(id).map(|r| r.unwrap().value.unwrap()))
    }

    pub fn custody_pair(&self, key: u64, holder: Holder) -> Result<Option<CustodianPair>> {
        for (series, id) in self.indexes().laws.referring_to(CUSTODIAL_KEY, key) {
            if series == CUSTODIAN_PAIR {
                let pair = self
                    .latest_view::<CustodianPair>(id)?
                    .unwrap()
                    .value
                    .unwrap();
                if Holder::from(pair.holder()) == holder {
                    return Ok(Some(pair.to_owned_record()?));
                }
            }
        }
        Ok(None)
    }

    pub fn live_scope(&self, scope: Scope) -> bool {
        live_scope(scope, |id| self.indexes().entities.live(SPACE, id))
    }

    pub fn current_key(&self, scope: Scope) -> Result<CustodialKey> {
        let id = self
            .indexes()
            .laws
            .custody_keys
            .range((scope, 0, 0)..=(scope, u64::MAX, u64::MAX))
            .next_back()
            .ok_or(Error::Unavailable)?
            .2;
        let key = self.latest::<CustodialKey>(id)?.unwrap().value.unwrap();
        key.public_key().ok_or(Error::Unavailable)?;
        Ok(key)
    }

    /// A lost remote leader share can be replaced by a sibling join.
    pub fn retire_pairs(&mut self, now: i64, missing: &[u64]) -> Result<()> {
        self.write(now, |w| {
            let changes = missing
                .iter()
                .map(|&id| w.delete(EntityType::CustodianPair, id))
                .collect::<Result<_>>()?;
            w.install_material(changes)
        })
    }

    pub fn custody_suite(&self) -> Result<CustodySuite> {
        Ok(self
            .latest_view::<SystemConfig>(1)?
            .and_then(|v| v.value)
            .ok_or(Error::Unavailable)?
            .unredacted()
            .custody_suite())
    }

    /// What the leader and the standbys hold of each established key of the
    /// leader scope, by key ID: the public key under Standard, the custodian
    /// point of its pair under TDH2a.
    pub fn leader_scope_points(&self) -> Result<Vec<(u64, [u8; 32])>> {
        let suite = self.custody_suite()?;
        let mut points = vec![];
        for key in self.records::<CustodialKey>()? {
            let Some(public) = key.public_key().filter(|_| key.scope() == Scope::Leader) else {
                continue;
            };
            match suite {
                CustodySuite::Standard => points.push((key.id, public)),
                CustodySuite::Tdh2a => {
                    if let Some(pair) = self.custody_pair(key.id, Holder::LeaderAndStandbys)? {
                        points.push((key.id, pair.custodian_point));
                    }
                }
            }
        }
        Ok(points)
    }

    /// The update of the leader's own node that states the inventory of
    /// its machine store, for the leader to sign as a report of the node.
    /// None when the node states it already.
    pub fn inventory_report(
        &mut self,
        now: i64,
        inventory: impl FnOnce(&[CustodialKey], &[CustodianPair], &[GuardKey]) -> KeyMaterialStatus,
    ) -> Result<Option<(u32, Mutation)>> {
        self.write(now, |w| {
            let status = inventory(&w.material()?, &w.material()?, &w.material()?);
            let mut report = w.leader_inventory()?;
            if report.unredacted.id != 0 && report.redacted.material == status {
                return Ok(None);
            }
            report.redacted.material = status;
            Ok(Some((report.unredacted.principal_id, w.put(report)?)))
        })
    }

    /// Recheck the staged view, including changes accepted earlier this turn.
    /// A mint establishes the reserved epoch and its recovery in one write.
    /// The leader alone acquires a key of the leader scope, for itself and
    /// the standbys.
    pub fn acquire_custody(
        &mut self,
        now: i64,
        node: u64,
        holder: Holder,
        key: CustodialKey,
        recovery: Option<(CustodialKeyRecovery, ProposedWrite)>,
        pair: Option<CustodianPair>,
    ) -> Result<CustodySource> {
        self.write(now, |w| {
            let view = w.view();
            let principal = w.member_principal(node).ok_or(Error::Denied)?;
            let control = w.verified();
            require(
                may_act(&control.state, principal, holder, key.scope())
                    && key.public_key().is_some(),
            )?;
            let old = view.require::<CustodialKey>(key.id)?;
            if let Scope::Space(space) = old.scope() {
                require(w.exists(SPACE, space.0))?;
            }
            hold(
                old.scope == key.scope && old.epoch == key.epoch,
                &law::CUSTODIAL_KEY_FIXED_SCOPE,
            )?;
            let suite = view
                .require_view::<SystemConfig>(1)?
                .unredacted()
                .custody_suite();
            hold(
                pair.is_none() || suite == CustodySuite::Tdh2a,
                &law::CUSTODIAN_PAIR_THRESHOLD_SUITE,
            )?;
            require(pair.is_some() || suite == CustodySuite::Standard)?;
            let mut changes = vec![];
            let mut mint = None;
            if let Some((mut r, write)) = recovery {
                require(write.signing_context_hint.is_none())?;
                let wrapped = match (&r.unredacted.material, &r.redacted.material, &pair) {
                    (_, private::CustodialKeyRecoveryMaterial::Standard(v), None) => {
                        &v.wrapped_private_key
                    }
                    (
                        public::CustodialKeyRecoveryMaterial::Threshold(_),
                        private::CustodialKeyRecoveryMaterial::Threshold(hidden),
                        Some(_),
                    ) => &hidden.wrapped_custodian_share,
                    _ => return Err(Error::Law(&law::CUSTODIAL_KEY_RECOVERY_SUITE)),
                };
                let mut evidence = write.mint_contribution(wrapped).ok_or(Error::Denied)?;
                check_offer(control, w.epoch, &evidence.offer)?;
                let t = &evidence.offer.terms;
                require(t.holder() == holder && write.header.author == u64::from(principal))?;
                hold(t.suite == suite, &law::CUSTODIAN_CONTRIBUTION_CURRENT_OFFER)?;
                check_establishment(&Establishment {
                    control_head: control.control_head,
                    contribution: &evidence,
                    before: &old,
                    after: &key,
                    copy: &r.unredacted,
                    wrap: evidence.recovery_hash,
                    pair: pair.as_ref(),
                })?;
                let signer = ::control::principal(&control.state, principal)
                    .expect("may_act found the principal");
                crate::control::verify_bytes(
                    &signer.keys.signing_key.public_key,
                    &write.node_digest(&control.cluster_id),
                    &write.signature.as_ref().ok_or(Error::Denied)?.0,
                )?;
                evidence.id = w.next_id(CUSTODIAN_CONTRIBUTION);
                mint = Some((write.header.into(), write.signature, evidence));
                changes.push(w.put(key.clone())?);
                r.unredacted.id = w.next_id(CUSTODIAL_KEY_RECOVERY);
                changes.push(Mutation::Create(r.into()));
            } else {
                if old.public_key().is_none() {
                    return Err(Error::Unavailable);
                }
                hold(key == old, &law::CUSTODIAL_KEY_ESTABLISH_ONCE)?;
            }
            let mut retired = None;
            let source = if let Some(mut pair) = pair {
                require(pair.holder() == holder && pair.key_id == key.id)?;
                for (s, id) in view.referring_to(CUSTODIAL_KEY, key.id) {
                    if s == CUSTODIAN_PAIR
                        && Holder::from(view.require_view::<CustodianPair>(id)?.holder()) == holder
                    {
                        retired = Some(id);
                        changes.push(w.delete(EntityType::CustodianPair, id)?);
                    }
                }
                let id = w.next_id(CUSTODIAN_PAIR);
                pair.id = id;
                changes.push(Mutation::Create(pair.into()));
                CustodySourceHolder::CustodianPairId(id)
            } else {
                match holder {
                    Holder::Entitlement(id) => CustodySourceHolder::CustodyEntitlementId(id),
                    Holder::LeaderAndStandbys => {
                        CustodySourceHolder::LeaderAndStandbys(LeaderAndStandbys {})
                    }
                }
            };
            // The participants have persisted these points. A leader share
            // enters the leader's inventory in the same event as its pair.
            if let CustodySourceHolder::CustodianPairId(id) = source {
                let mut leader = w.leader_inventory()?;
                let status = &mut leader.redacted.material;
                if let Some(old) = retired {
                    status.leader_shares.retain(|&i| i != old);
                    status.custodian_shares.retain(|&i| i != old);
                }
                status.leader_shares.push(id);
                if principal == leader.unredacted.principal_id {
                    status.custodian_shares.push(id);
                }
                if leader.unredacted.id == 0 {
                    leader.unredacted.id = w.next_id(PRINCIPAL_INVENTORY);
                }
                changes.push(w.put(leader)?);
            }
            if !changes.is_empty() {
                let delta = w.prepare_changes(changes)?;
                if let Some((header, sig, evidence)) = mint {
                    let contribution = w.prepare_changes([Mutation::Create(evidence.into())])?;
                    w.apply(header, sig, contribution)?;
                    w.abort_on_error = true;
                }
                w.apply(w.leader_header(system::ACQUIRE_CUSTODY), None, delta)?;
            }
            Ok(CustodySource { holder: source })
        })
    }

    /// Reconstruct the custodian's create before ID allocation. Replay holds
    /// the scope of the terms to the key and the establishment that follows
    /// to the contribution.
    pub(crate) fn authenticate_mint(
        &self,
        control: &::control::Verified,
        epoch: u64,
        event: &WriteEvent,
        establish: &WriteEvent,
    ) -> Result<()> {
        let [m] = event.mutations.as_slice() else {
            return Err(Error::Malformed);
        };
        let h = &event.header;
        require(
            h.operation_id == cluster::ACQUIRE_CUSTODY
                && h.author_kind == AuthorKind::ControlPrincipal
                && h.session.is_none()
                && m.header.kind == MutationKind::Create,
        )?;
        let mut evidence =
            CustodianContribution::decode(m.body.payload.as_deref().ok_or(Error::Malformed)?)?;
        check_offer(control, epoch, &evidence.offer)?;
        let t = &evidence.offer.terms;
        let state = &control.state;
        let principal = match t.holder() {
            Holder::LeaderAndStandbys => {
                require(h.author == establish.header.author)?;
                ::control::leader(state)
            }
            Holder::Entitlement(_) => {
                ::control::principal(state, u32::try_from(h.author).map_err(|_| Error::Denied)?)
                    .ok_or(Error::Denied)?
            }
        };
        let settings = self.latest_view::<SystemConfig>(1)?.and_then(|r| r.value);
        hold(
            settings.is_none_or(|c| c.unredacted().custody_suite() == t.suite),
            &law::CUSTODIAN_CONTRIBUTION_CURRENT_OFFER,
        )?;
        require(may_act(state, principal.id, t.holder(), t.scope()))?;
        evidence.id = 0;
        let request = ProposedWrite {
            signing_context_hint: None,
            header: ProposalHeader {
                author_kind: h.author_kind,
                author: h.author,
                author_time: h.author_time,
                operation_id: h.operation_id,
                nonce: h.nonce.ok_or(Error::Denied)?,
                session: None,
            },
            signature: None,
            mutations: vec![Mutation::Create(evidence.into()).into()],
        };
        crate::control::verify_bytes(
            &principal.keys.signing_key.public_key,
            &request.node_digest(&control.cluster_id),
            &event.signature.as_ref().ok_or(Error::Denied)?.0,
        )
    }

    /// What the leader checks of a request for key material before it
    /// supplies or relays it, and again before it sends the transfer: the
    /// control head, the principal that asks through its node, the
    /// appointment and the signature of that principal. Return the signing
    /// key that the request was checked against.
    pub fn check_key_request(
        &self,
        node: u64,
        request: &KeyRequest,
    ) -> Result<datamodel::control::SigningKey> {
        check_transfer(
            self.verified(),
            request,
            |principal| self.participant_route(principal) == node,
            |id| {
                let key = self
                    .latest_view::<CustodialKey>(id)?
                    .and_then(|v| v.value)
                    .ok_or(Error::Denied)?;
                Ok(key.scope().into())
            },
            |scope| self.live_scope(scope),
        )
    }
}

pub(crate) fn live_scope(scope: Scope, exists: impl FnOnce(u64) -> bool) -> bool {
    match scope {
        Scope::Space(space) => exists(space.0),
        Scope::Leader | Scope::Ingress => true,
    }
}

/// The leader knows the requesting node from the connection. A custodian
/// checks the binding in its own replay of the same control head.
pub(crate) fn check_transfer(
    control: &::control::Verified,
    request: &KeyRequest,
    bound: impl FnOnce(u32) -> bool,
    key_scope: impl FnOnce(u64) -> Result<Scope>,
    live_scope: impl FnOnce(Scope) -> bool,
) -> Result<datamodel::control::SigningKey> {
    use datamodel::protocols::KeyRequestMaterial as Item;
    if request.control_head != control.control_head {
        return Err(Error::Stale);
    }
    let state = &control.state;
    let principal = request.principal_id;
    require(bound(principal))?;
    match &request.material {
        Item::ScopeShare(wanted) => {
            let scope = key_scope(wanted.key_id)?;
            require(
                request.standby_assignment_id.is_none()
                    && live_scope(scope)
                    && may_act(
                        state,
                        principal,
                        Holder::Entitlement(wanted.entitlement_id),
                        scope,
                    ),
            )?;
        }
        Item::GuardKeyId(_) | Item::CustodianPairId(_) | Item::LeaderScopeKey(_) => {
            let standby = ::control::standby_assignment(state, principal).ok_or(Error::Denied)?;
            require(request.standby_assignment_id == Some(standby.value.id))?;
        }
    }
    let key = &::control::principal(state, principal)
        .ok_or(Error::Denied)?
        .keys
        .signing_key;
    crate::control::verify_bytes(
        &key.public_key,
        &request.digest(&control.cluster_id),
        &request.signature,
    )?;
    Ok(key.clone())
}

impl WriteContext<'_> {
    pub(crate) fn prepare_custody(&mut self, events: Changes) -> Result<()> {
        let mut changes = vec![];
        if !events.deleted.is_empty() {
            for key in self.material::<CustodialKey>()? {
                if key.public_key().is_none()
                    && matches!(key.scope(), Scope::Space(space) if events.deleted.contains(&space))
                {
                    changes.push(self.delete(EntityType::CustodialKey, key.id)?);
                }
            }
        }
        let mut reserve = BTreeSet::new();
        if events.founding {
            reserve.extend([Scope::Ingress, Scope::Leader]);
        }
        reserve.extend(events.created.into_iter().map(Scope::Space));
        for (id, scope) in (self.next_id(CUSTODIAL_KEY)..).zip(reserve) {
            let k = CustodialKey {
                id,
                scope: scope.into(),
                epoch: PositiveU64(1),
                state: CustodialKeyState::Pending(Pending {}),
            };
            changes.push(Mutation::Create(k.into()));
        }
        self.install_material(changes)
    }

    fn leader_inventory(&self) -> Result<PrincipalInventory> {
        let p = ::control::leader(&self.verified().state);
        let mut report = PrincipalInventory::from(LogicalPrincipalInventory {
            id: 0,
            principal_id: p.id,
            signing_key: p.keys.signing_key.clone(),
            material: empty_inventory(),
        });
        for row in self.material::<PrincipalInventory>()? {
            if row.unredacted.principal_id == p.id {
                if row.unredacted.signing_key == p.keys.signing_key {
                    return Ok(row);
                }
                report.unredacted.id = row.unredacted.id;
                break;
            }
        }
        Ok(report)
    }

    fn material<T: EntityRecord>(&self) -> Result<Vec<T>> {
        self.live_ids(T::TYPE as u32)
            .map(|id| self.view().require::<T>(id))
            .collect()
    }
    fn install_material(&mut self, changes: Vec<Mutation>) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let delta = self.prepare_changes(changes)?;
        self.apply(self.leader_header(system::PREPARE_CUSTODY), None, delta)?;
        Ok(())
    }
}
