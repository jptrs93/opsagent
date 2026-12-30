//! Reserving an epoch is separate from establishing its public key. The
//! leader reserves the first epoch of a scope. A control write reserves
//! the epoch after a loss, and every other advance is an authorised
//! rotation.
use super::*;
use crate::{EntityView, delta::Delta, hold, law, verifier::proof::require};
use datamodel::{
    block::{MutationKind, WriteEvent},
    operation_id::client,
    views::core::{CustodialKeyView, MintTermsView},
    wire::CoreEvent,
};

pub(crate) fn next_pending(keys: &[CustodialKey], scope: Scope, id: u64) -> Option<CustodialKey> {
    let latest = keys
        .iter()
        .filter(|k| k.scope() == scope)
        .max_by_key(|k| k.epoch.0)?;
    latest.public_key()?;
    Some(CustodialKey {
        id,
        scope: scope.into(),
        epoch: PositiveU64(latest.epoch.0 + 1),
        state: CustodialKeyState::Pending(Pending {}),
    })
}

pub(crate) fn reserve<'a>(
    key: CustodialKeyView<&[u8]>,
    keys: impl Iterator<Item = CustodialKeyView<&'a [u8]>>,
    exists: impl Fn(u64) -> bool,
) -> Result<()> {
    let scope = Scope::from(key.scope());
    if let Scope::Space(space) = scope {
        hold(exists(space.0), &law::CUSTODIAL_KEY_SPACE_EXISTS)?;
    }
    hold(
        key.public_key().is_none(),
        &law::CUSTODIAL_KEY_PENDING_ON_CREATE,
    )?;
    let mut epoch = 0;
    for old in keys.filter(|k| Scope::from(k.scope()) == scope) {
        if old.public_key().is_none() {
            return Err(Error::Unavailable);
        }
        epoch = epoch.max(old.epoch().0);
    }
    hold(
        epoch.checked_add(1) == Some(key.epoch().0),
        &law::CUSTODIAL_KEY_ROTATION,
    )
}

/// A PrepareCustody write reserves the first epoch of each of its scopes.
/// Only pending keys of deleted spaces can disappear.
pub(crate) fn prepare<'a>(
    event: &CoreEvent,
    keys: impl Iterator<Item = CustodialKeyView<&'a [u8]>> + Clone,
    exists: impl Fn(u64) -> bool,
) -> Result<()> {
    let mut scopes = BTreeSet::new();
    for m in &event.mutations {
        if m.header.entity_type != CUSTODIAL_KEY {
            continue;
        }
        match m.header.kind {
            MutationKind::Create => {
                let k =
                    CustodialKeyView::validate(m.unredacted.as_deref().ok_or(Error::Malformed)?)?;
                require(scopes.insert(Scope::from(k.scope())) && k.epoch().0 == 1)?;
                reserve(k, keys.clone(), &exists)?;
            }
            MutationKind::Delete => {
                let old = keys
                    .clone()
                    .find(|k| k.id() == m.header.entity_id)
                    .ok_or(Error::Denied)?;
                hold(
                    old.public_key().is_none()
                        && matches!(Scope::from(old.scope()), Scope::Space(s) if !exists(s.0)),
                    &law::CUSTODIAL_KEY_RETENTION,
                )?;
            }
            _ => return Err(Error::Denied),
        }
    }
    Ok(())
}

/// The next write establishes the pending epoch named by this contribution.
pub(crate) fn check_contribution<'a>(
    terms: MintTermsView<&[u8]>,
    key: Option<CustodialKeyView<&[u8]>>,
    next: Option<(u32, impl Iterator<Item = &'a MutationHeader>)>,
) -> Result<()> {
    hold(
        key.is_some_and(|k| {
            k.public_key().is_none() && k.epoch() == terms.key_epoch() && k.scope() == terms.scope()
        }),
        &law::CUSTODIAN_CONTRIBUTION_PENDING_EPOCH,
    )?;
    hold(
        next.is_some_and(|(op, mut mutations)| {
            op == system::ACQUIRE_CUSTODY
                && mutations
                    .any(|h| (h.entity_type, h.entity_id) == (CUSTODIAL_KEY, terms.key_id()))
        }),
        &law::CUSTODIAN_CONTRIBUTION_ESTABLISHMENT,
    )
}

impl WriteContext<'_> {
    // The committed index omits reservations staged earlier in this block.
    // Replay does not stage indexes, so read new IDs from the writer in both cases.
    pub(crate) fn current_custodial_key(&self, scope: Scope) -> Result<Option<CustodialKeyView>> {
        let prior = self
            .engine
            .indexes()
            .laws
            .custody_keys
            .range((scope, 0, 0)..=(scope, u64::MAX, u64::MAX))
            .rev()
            .find(|&&(_, _, id)| self.exists(CUSTODIAL_KEY, id))
            .map(|&(_, _, id)| self.view().require_view::<CustodialKey>(id))
            .transpose()?;
        let mut latest = prior;
        for id in self.created_ids(CUSTODIAL_KEY) {
            if let Some(k) = self.view().latest_view::<CustodialKey>(id)?
                && Scope::from(k.scope()) == scope
                && latest.as_ref().is_none_or(|old| old.epoch() < k.epoch())
            {
                latest = Some(k);
            }
        }
        Ok(latest)
    }

    pub(crate) fn check_custodial_rotation(&self, key: CustodialKeyView<&[u8]>) -> Result<()> {
        let current = self.current_custodial_key(key.scope().into())?;
        reserve(key, current.iter().map(|k| k.as_ref()), |s| {
            self.exists(SPACE, s)
        })?;
        require(current.is_some())
    }

    fn check_leader_custody(&self, event: &WriteEvent, delta: &Delta) -> Result<()> {
        self.require_leader_statement(&event.header, event.signature.is_some())?;
        require(
            delta
                .items
                .iter()
                .all(|item| item.header.entity_type != NODE),
        )
    }

    fn replay_contribution(&self, delta: &Delta, next: Option<&WriteEvent>) -> Result<()> {
        let [item] = delta.items.as_slice() else {
            return Err(Error::Denied);
        };
        let Some(EntityView::CustodianContribution(contribution)) = &item.value else {
            return Err(Error::Denied);
        };
        require(item.header.kind == MutationKind::Create)?;
        let terms = contribution.as_ref().offer().terms();
        let key = self.view().latest_view::<CustodialKey>(terms.key_id())?;
        check_contribution(
            terms,
            key.as_ref().map(|k| k.as_ref()),
            next.map(|e| (e.header.operation_id, e.mutations.iter().map(|m| &m.header))),
        )
    }

    fn replay_establishment(&self, delta: &Delta) -> Result<()> {
        let of = |series| {
            delta
                .items
                .iter()
                .filter(move |item| item.header.entity_type == series)
        };
        let mut keys = of(CUSTODIAL_KEY);
        let mut copies = of(CUSTODIAL_KEY_RECOVERY);
        let Some(key) = keys.next() else {
            // A join adds a pair to an already established key.
            for item in of(CUSTODIAN_PAIR) {
                if let Some(EntityView::CustodianPair(pair)) = &item.value {
                    let key = self.view().require_view::<CustodialKey>(pair.key_id())?;
                    if let Scope::Space(space) = Scope::from(key.scope()) {
                        require(self.exists(SPACE, space.0))?;
                    }
                }
            }
            return hold(
                copies.next().is_none(),
                &law::CUSTODIAL_KEY_ATOMIC_ESTABLISHMENT,
            );
        };
        let contribution = self
            .prepared_writes()
            .last()
            .filter(|e| e.header.operation_id == cluster::ACQUIRE_CUSTODY)
            .and_then(|e| e.mutations[0].body.payload.as_deref());
        let (Some(contribution), Some(copy), None, None) =
            (contribution, copies.next(), copies.next(), keys.next())
        else {
            return Err(Error::Law(&law::CUSTODIAL_KEY_ATOMIC_ESTABLISHMENT));
        };
        require(key.header.kind == MutationKind::Update)?;
        let old = self
            .current_view(CUSTODIAL_KEY, key.header.entity_id)?
            .ok_or(Error::Denied)?;
        let new = key.value.as_ref().ok_or(Error::Denied)?;
        crate::validation::validate_value(new, Some(&old))?;
        let (
            EntityView::CustodialKey(before),
            EntityView::CustodialKey(after),
            Some(EntityView::CustodialKeyRecovery(copy)),
        ) = (&old, new, &copy.value)
        else {
            return Err(Error::Denied);
        };
        let mut pairs = delta.items.iter().filter_map(|item| match &item.value {
            Some(EntityView::CustodianPair(pair)) => Some(pair),
            _ => None,
        });
        let pair = pairs
            .next()
            .map(|pair| pair.to_owned_record())
            .transpose()?;
        hold(
            pairs.next().is_none(),
            &law::CUSTODIAL_KEY_ATOMIC_ESTABLISHMENT,
        )?;
        check_establishment(&Establishment {
            control_head: self.verified().control_head,
            contribution: &CustodianContribution::decode(contribution)?,
            before: &before.to_owned_record()?,
            after: &after.to_owned_record()?,
            copy: &copy.unredacted().to_owned_record()?,
            wrap: wrap_hash(copy),
            pair: pair.as_ref(),
        })
    }

    pub(crate) fn replay_custodial_keys(
        &self,
        event: &WriteEvent,
        delta: &Delta,
        next: Option<&WriteEvent>,
    ) -> Result<()> {
        let h = &event.header;
        if h.operation_id == client::ROTATE_CUSTODIAL_KEYS {
            let [item] = delta.items.as_slice() else {
                return Err(Error::Denied);
            };
            let Some(EntityView::CustodialKey(k)) = &item.value else {
                return Err(Error::Denied);
            };
            require(
                item.header.kind == MutationKind::Create
                    && k.id() == self.next_id(CUSTODIAL_KEY)
                    && event.signature.is_some(),
            )?;
            self.check_write_signature(h, event.signature.as_ref(), delta, None)?;
            self.check_rotation_access(h, k.as_ref().scope().into())?;
            return self.check_custodial_rotation(k.as_ref());
        }
        match h.operation_id {
            cluster::ACQUIRE_CUSTODY => return self.replay_contribution(delta, next),
            system::ACQUIRE_CUSTODY => {
                self.check_leader_custody(event, delta)?;
                self.replay_establishment(delta)?;
            }
            system::PREPARE_CUSTODY => self.check_leader_custody(event, delta)?,
            _ => {}
        }
        for item in &delta.items {
            let created = item.header.kind == MutationKind::Create;
            match &item.value {
                Some(EntityView::CustodianPair(pair)) => {
                    hold(created, &law::CUSTODIAN_PAIR_NEVER_UPDATED)?;
                    crate::validation::validate_pair(&self.view_of(delta), pair)?;
                }
                Some(EntityView::CustodialKeyRecovery(_)) => {
                    hold(created, &law::CUSTODIAL_KEY_RECOVERY_NEVER_UPDATED)?;
                }
                _ => {}
            }
        }
        if !delta.affects(&[CUSTODIAL_KEY]) {
            return Ok(());
        }
        // The effects of a control write state the keys that it reserves.
        if h.operation_id == system::APPLY_CONTROL {
            return Ok(());
        }
        self.require_leader_statement(h, event.signature.is_some())?;
        match h.operation_id {
            system::PREPARE_CUSTODY => prepare(
                &CoreEvent::from_full(event),
                self.live_ids(CUSTODIAL_KEY)
                    .map(|id| self.view().require_view::<CustodialKey>(id))
                    .collect::<Result<Vec<_>>>()?
                    .iter()
                    .map(|k| k.as_ref()),
                |id| self.exists(SPACE, id),
            ),
            system::ACQUIRE_CUSTODY => Ok(()),
            _ => Err(Error::Denied),
        }
    }
}
