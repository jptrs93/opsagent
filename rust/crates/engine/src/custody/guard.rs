//! The guard key seals the wrap of every data key. A secret is sealed
//! under the newest version that the leader has established.
use super::*;
use crate::{EntityView, delta::Delta, verifier::proof::require};
use datamodel::{
    block::{MutationKind, WriteEvent},
    control::WrappingKey,
    operation_id::client,
};

/// The founding block establishes this version.
pub const FIRST_GUARD_VERSION: PositiveU32 = PositiveU32(1);

/// No version is deleted, so the version of a guard key is its ID.
pub(crate) fn next_pending(guard_keys: &[GuardKey], id: u64) -> Option<GuardKey> {
    guard_keys
        .iter()
        .all(|k| k.commitment.is_some())
        .then(|| GuardKey {
            id,
            version: PositiveU32(u32::try_from(id).expect("a guard version fits its field")),
            commitment: None,
        })
}

impl Engine {
    /// The newest established guard version in committed state.
    pub fn guard_key(&self) -> Result<GuardKey> {
        self.records::<GuardKey>()?
            .into_iter()
            .filter(|k| k.commitment.is_some())
            .max_by_key(|k| k.version)
            .ok_or(Error::Unavailable)
    }

    /// The recipient that a new scope key is copied to.
    pub fn custody_recipient(&self) -> (WrappingKeyRef, WrappingKey) {
        let entry = ::control::custody_recipient(&self.verified().state);
        (entry.into(), entry.value.wrapping_key.clone())
    }

    /// The recipient that a new guard version is copied to.
    pub fn guard_recipient(&self) -> (WrappingKeyRef, WrappingKey) {
        let entry = ::control::guard_recipient(&self.verified().state);
        (entry.into(), entry.value.wrapping_key.clone())
    }

    /// The reserved guard version that the leader has not established yet.
    pub fn pending_guard_key(&self) -> Result<Option<GuardKey>> {
        Ok(self
            .records::<GuardKey>()?
            .into_iter()
            .find(|k| k.commitment.is_none()))
    }

    /// The leader holds the key of the version before this write names its
    /// commitment.
    pub fn establish_guard_key(
        &mut self,
        now: i64,
        id: u64,
        commitment: [u8; 32],
        copy: SealedCopy,
    ) -> Result<()> {
        self.write(now, |w| {
            let header = w.leader_header(crate::operations::system::ESTABLISH_GUARD_KEY);
            let mut key = w.view().require::<GuardKey>(id)?;
            key.commitment = Some(commitment);
            let copy = LogicalGuardKeyRecovery {
                id: w.next_id(GUARD_KEY_RECOVERY),
                guard_key_id: id,
                recipient: ::control::guard_recipient(&w.verified().state).into(),
                wrap: copy,
            };
            let changes = vec![
                w.put(key)?,
                Mutation::Create(GuardKeyRecovery::from(copy).into()),
            ];
            let delta = w.prepare_changes(changes)?;
            w.check_guard_records(&delta)?;
            w.apply(header, None, delta)?;
            Ok(())
        })
    }
}

impl WriteContext<'_> {
    /// No version is reserved while another is pending.
    pub(crate) fn check_guard_rotation(&self) -> Result<()> {
        for id in self.live_ids(GUARD_KEY) {
            crate::hold(
                self.view()
                    .require_view::<GuardKey>(id)?
                    .commitment()
                    .is_some(),
                &crate::law::GUARD_KEY_NEXT_VERSION,
            )?;
        }
        Ok(())
    }

    pub(crate) fn replay_guard_rotation(&self, event: &WriteEvent, delta: &Delta) -> Result<()> {
        let h = &event.header;
        let creates = |item: &crate::delta::Item| {
            item.header.entity_type == GUARD_KEY && item.header.kind == MutationKind::Create
        };
        if delta.items.iter().any(creates) {
            self.check_guard_rotation()?;
        }
        if h.operation_id != client::ROTATE_GUARD_KEY {
            return Ok(());
        }
        let [item] = delta.items.as_slice() else {
            return Err(Error::Denied);
        };
        let Some(EntityView::GuardKey(k)) = &item.value else {
            return Err(Error::Denied);
        };
        require(
            item.header.kind == MutationKind::Create
                && k.id() == self.next_id(GUARD_KEY)
                && event.signature.is_some(),
        )?;
        self.check_write_signature(h, event.signature.as_ref(), delta)?;
        self.check_rotation_access(h, datamodel::custody::Scope::Leader)
    }

    /// A copy of a guard version names the current guard recipient, and the
    /// write that establishes a version holds its one copy.
    pub(crate) fn check_guard_records(&self, delta: &Delta) -> Result<()> {
        if !delta.affects(&[GUARD_KEY, GUARD_KEY_RECOVERY]) {
            return Ok(());
        }
        let view = self.view_of(delta);
        let current = WrappingKeyRef::from(::control::guard_recipient(&self.verified().state));
        let mut established = vec![];
        let mut copied = vec![];
        for item in &delta.items {
            match &item.value {
                Some(EntityView::GuardKey(key)) if key.commitment().is_some() => {
                    established.push(key.id())
                }
                Some(EntityView::GuardKeyRecovery(copy)) => {
                    let copy = copy.unredacted();
                    let guard = view.require_view::<GuardKey>(copy.guard_key_id())?;
                    crate::hold(
                        guard.commitment().is_some(),
                        &crate::law::GUARD_KEY_RECOVERY_ESTABLISHED_VERSION,
                    )?;
                    crate::hold(
                        copy.recipient().owned() == current,
                        &crate::law::RECOVERY_COVERAGE_CURRENT_RECIPIENT,
                    )?;
                    copied.push(copy.guard_key_id());
                }
                _ => {}
            }
        }
        crate::hold(
            established
                .iter()
                .all(|id| copied.iter().filter(|key| *key == id).count() == 1),
            &crate::law::GUARD_KEY_RECOVERY,
        )
    }

    /// Seal versions are private. Only the writer and full replay can
    /// enforce this rule. A placement update preserves its entire old seal.
    pub(crate) fn check_seal_versions(&self, op: u32, delta: &Delta) -> Result<()> {
        if !delta.affects(&[SECRET]) {
            return Ok(());
        }
        let mut guard = None;
        for id in self.live_ids(GUARD_KEY) {
            let key = self.view().require_view::<GuardKey>(id)?;
            if key.commitment().is_some() {
                guard = guard.max(Some(key.version()));
            }
        }
        for item in &delta.items {
            if item.header.entity_type != SECRET {
                continue;
            }
            // Replay stages only the new value. Resolve the predecessor
            // from the same view used for a live placement change.
            let prior = match item.header.kind {
                MutationKind::Update | MutationKind::Delete => {
                    Some(self.view().require_view::<Secret>(item.header.entity_id)?)
                }
                _ => None,
            };
            let Some(EntityView::Secret(secret)) = &item.value else {
                if let Some(before) = &prior {
                    crate::cluster::check_ca_slot(op, &before.unredacted(), None)?;
                }
                continue;
            };
            if let Some(before) = &prior {
                crate::cluster::check_ca_slot(
                    op,
                    &before.unredacted(),
                    Some(&secret.unredacted()),
                )?;
            }
            if op == client::SECRET_PLACEMENT {
                require(prior.is_some_and(|v| v.redacted() == secret.redacted()))?;
                continue;
            }
            let Some(sealed) = secret.redacted().sealed() else {
                return Err(Error::Law(&crate::law::SECRET_PROTECTION));
            };
            if guard != Some(sealed.sealed_dek_wrap().guard_key_version()) {
                return Err(Error::Stale);
            }
            let key = self.current_custodial_key(secret.unredacted().scope())?;
            crate::hold(
                key.is_some_and(|k| k.id() == sealed.key_id() && k.as_ref().public_key().is_some()),
                &crate::law::SECRET_KEY_EPOCH,
            )?;
        }
        Ok(())
    }
}
