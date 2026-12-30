//! Recovery copies on the device of the holder of a recovery key. The
//! leader stores the copies and never sees what they hold: the operator
//! reads them, opens them with its own key and seals new ones to the
//! recipients of the verified control state.
use super::*;
use custody::RecoverySecret;
use datamodel::{
    control::{
        ControlState, EntityVersion, RecipientEntry, WrappingKey, WrappingRecipient, WrappingScheme,
    },
    entities::core::{CustodialKeyRecovery, GuardKeyRecovery},
    operation_id::client as operation,
    operations::{EntityType, Mutation},
    protocols::{CustodyKeyContext, ProposedWrite, RecoveryCopiesRequest, RecoveryCopyList},
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    fmt,
};
use zeroize::Zeroizing;

/// What the recovery policy selects a recipient for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Purpose {
    /// The copies of custodial keys, under HPKE with X25519.
    Custody,
    /// The copies of guard versions, under ML-KEM-768 with X25519.
    Guard,
}

impl Purpose {
    fn scheme(self) -> WrappingScheme {
        match self {
            Purpose::Custody => WrappingScheme::HpkeX25519,
            Purpose::Guard => WrappingScheme::MlKem768X25519,
        }
    }

    pub(super) fn recipient(self, state: &ControlState) -> &RecipientEntry {
        match self {
            Purpose::Custody => control::custody_recipient(state),
            Purpose::Guard => control::guard_recipient(state),
        }
    }

    pub(super) fn generate(self) -> Result<(Zeroizing<[u8; 32]>, WrappingKey)> {
        vault::generate_wrapping_key(self.scheme()).context("randomness unavailable")
    }
}

/// Custodial keys and guard versions by ID.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Material {
    pub keys: Vec<u64>,
    pub guard_keys: Vec<u64>,
}

impl Material {
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.guard_keys.is_empty()
    }
}

impl fmt::Display for Material {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kinds = [
            ("custodial keys", &self.keys),
            ("guard keys", &self.guard_keys),
        ];
        let named = kinds.iter().filter(|(_, ids)| !ids.is_empty());
        let named: Vec<_> = named
            .map(|(kind, ids)| format!("{kind} {}", report::list(*ids)))
            .collect();
        f.write_str(&named.join(" and "))
    }
}

/// The private key of a recipient from what its holder kept: the 32 bytes
/// that `Proposal::rotate_recipient` returned, or the 24 words of the
/// phrase that derives it.
pub fn recovery_key(purpose: Purpose, kept: &[u8]) -> Option<Zeroizing<[u8; 32]>> {
    if let Ok(key) = <&[u8; 32]>::try_from(kept) {
        return Some(Zeroizing::new(*key));
    }
    let phrase = Phrase::parse(std::str::from_utf8(kept).ok()?)?;
    Some(match purpose {
        Purpose::Custody => phrase.custody_recovery(),
        Purpose::Guard => phrase.guard_recovery(),
    })
}

/// A current recipient whose private key may leave with the phrase of a
/// signer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stranded {
    pub purpose: Purpose,
    /// The signer whose phrase derives the key. None when the keys at hand
    /// cannot tell.
    pub signer: Option<u32>,
}

/// The current recipients that a decision strands when it takes signers off
/// the root. `keys` are those of the phrase at hand. Only the key that a
/// recipient was founded with comes from a phrase, since a rotation
/// generates one.
pub fn stranded(position: &Verified, keys: Option<&RootKeys>, leaving: &[u32]) -> Vec<Stranded> {
    let state = &position.state;
    let own = keys.and_then(|keys| keys.signer(state)).map(|own| own.id);
    let mut found = vec![];
    for purpose in [Purpose::Custody, Purpose::Guard] {
        let recipient = purpose.recipient(state);
        if recipient.value.id > FOUNDED || recipient.version.0 > 1 {
            continue;
        }
        let derived = keys.is_some_and(|keys| keys.recovery(recipient).is_some());
        let signer = own.filter(|_| derived);
        let leaves = match signer {
            Some(signer) => leaving.contains(&signer),
            None => leaving.iter().any(|id| Some(*id) != own),
        };
        if leaves {
            found.push(Stranded { purpose, signer });
        }
    }
    found
}

/// The founding decision allocates the recipients 1 and 2.
const FOUNDED: u32 = 2;

/// What the keys of the operator open of the copies of one recipient
/// reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryCheck {
    pub recipient: WrappingKeyRef,
    /// The recovery policy selects this reference now.
    pub current: bool,
    /// The custodial keys whose copy opened and matched the public key.
    pub keys: Vec<u64>,
    /// The custodial keys whose copy did not open or did not arrive.
    pub keys_unopened: Vec<u64>,
    /// The guard versions whose copy opened and matched the commitment.
    pub guard_keys: Vec<u64>,
    pub guard_keys_unopened: Vec<u64>,
}

/// The copies that the keys of the operator made for the current
/// recipients from copies of earlier references.
#[derive(Debug, Clone)]
pub struct Rewrap {
    /// The writes that create the copies, with no signature. Empty when the
    /// operator has no copy to make.
    pub writes: Vec<ProposedWrite>,
    pub keys: Vec<u64>,
    pub guard_keys: Vec<u64>,
    /// The custodial keys with no current copy and no copy that the keys
    /// of the operator open.
    pub keys_left: Vec<u64>,
    pub guard_keys_left: Vec<u64>,
}

/// The material that has a copy for each reference, the newest first.
pub(super) fn by_reference(
    coverage: &RecoveryCoverage,
    wanted: impl Fn(bool) -> bool,
) -> Vec<(WrappingKeyRef, Material)> {
    let mut references: BTreeMap<(u32, u32), Material> = BTreeMap::new();
    let of = |reference: &WrappingKeyRef| (reference.recipient_id, reference.version.0);
    for key in coverage.keys.iter().filter(|key| wanted(key.current)) {
        for copy in &key.copies {
            references
                .entry(of(copy))
                .or_default()
                .keys
                .push(key.key_id);
        }
    }
    for guard in coverage.guard_keys.iter().filter(|g| wanted(g.current)) {
        let id = guard.guard_key_id;
        for copy in &guard.copies {
            references.entry(of(copy)).or_default().guard_keys.push(id);
        }
    }
    references
        .into_iter()
        .rev()
        .map(|((recipient_id, version), sealed)| {
            let version = EntityVersion(version);
            (
                WrappingKeyRef {
                    recipient_id,
                    version,
                },
                sealed,
            )
        })
        .collect()
}

pub(super) fn context(inventory: &Inventory, copy: &CustodialKeyRecovery) -> CustodyKeyContext {
    let id = copy.unredacted.key_id;
    let key = inventory.keys.iter().find(|key| key.id == id);
    CustodyKeyContext {
        cluster: inventory.position.cluster_id,
        suite: inventory.suite,
        key: key
            .expect("a checked copy names a key of the inventory")
            .clone(),
    }
}

fn guard<'a>(inventory: &'a Inventory, copy: &GuardKeyRecovery) -> &'a GuardKey {
    let id = copy.unredacted.guard_key_id;
    let guard = inventory.guard_keys.iter().find(|guard| guard.id == id);
    guard.expect("a checked copy names a guard version of the inventory")
}

fn unique(ids: impl Iterator<Item = u64>) -> bool {
    let mut seen = BTreeSet::new();
    ids.into_iter().all(|id| seen.insert(id))
}

/// The established custodial keys and guard versions with no copy for the
/// current recipient that opened. A copy for an earlier one counts for
/// nothing: it is what a retirement deletes.
pub fn unrecovered(inventory: &Inventory, checks: &[RecoveryCheck]) -> Material {
    let current = || checks.iter().filter(|check| check.current);
    let keys = inventory.keys.iter();
    let guard_keys = inventory.guard_keys.iter();
    Material {
        keys: keys
            .filter(|key| key.public_key().is_some())
            .map(|key| key.id)
            .filter(|id| !current().any(|check| check.keys.contains(id)))
            .collect(),
        guard_keys: guard_keys
            .filter(|guard| guard.commitment.is_some())
            .map(|guard| guard.id)
            .filter(|id| !current().any(|check| check.guard_keys.contains(id)))
            .collect(),
    }
}

impl Operator {
    /// Holds the private half of a wrapping key in place of the one that
    /// the phrase derives for the purpose.
    pub fn hold(&mut self, purpose: Purpose, secret: Zeroizing<[u8; 32]>) {
        let secret = RecoverySecret::new(purpose.scheme(), secret);
        match purpose {
            Purpose::Custody => self.keys.custody = secret,
            Purpose::Guard => self.keys.guard = secret,
        }
    }

    /// The recipient of a reference as the control state has it. Of an
    /// earlier one the state has no key, so the holder of its private key
    /// states it. A copy opens under it only where this operator holds
    /// that key: the seal authenticates the reference, and the material is
    /// checked against the public key or the commitment.
    pub(super) fn held(
        &self,
        state: &ControlState,
        purpose: Purpose,
        reference: &WrappingKeyRef,
    ) -> RecipientEntry {
        let mut live = state.wrapping_recipients.iter();
        if let Some(entry) = live.find(|entry| WrappingKeyRef::from(*entry) == *reference) {
            return entry.clone();
        }
        let secret = match purpose {
            Purpose::Custody => &self.keys.custody,
            Purpose::Guard => &self.keys.guard,
        };
        RecipientEntry {
            version: reference.version,
            value: WrappingRecipient {
                id: reference.recipient_id,
                wrapping_key: secret.wrapping_key(),
            },
        }
    }

    /// The stored copies of the named material that are sealed to one
    /// recipient reference. A material with no copy for it has no entry.
    pub async fn recovery_copies(
        &self,
        inventory: &Inventory,
        recipient: WrappingKeyRef,
        keys: Vec<u64>,
        guard_keys: Vec<u64>,
    ) -> Result<RecoveryCopyList> {
        patiently(|| self.read_copies(inventory, &recipient, &keys, &guard_keys)).await
    }

    async fn read_copies(
        &self,
        inventory: &Inventory,
        recipient: &WrappingKeyRef,
        keys: &[u64],
        guard_keys: &[u64],
    ) -> Result<RecoveryCopyList> {
        use msg::RecoveryCopies as Step;
        let signer = self.signer(&inventory.position)?;
        let mut exchange = self.client.recovery_copies()?;
        let challenge = match exchange.next().await? {
            Step::Challenge(v) => self.challenged(v)?,
            Step::Refused(e) => return Err(Error::from(e).into()),
            _ => bail!("expected recovery copies challenge"),
        };
        let digest = datamodel::authority::recovery_copies_digest(&challenge);
        exchange.send(Step::Proof(RecoveryCopiesRequest {
            proof: signer.answer(&digest, None),
            recipient: recipient.clone(),
            keys: keys.to_vec(),
            guard_keys: guard_keys.to_vec(),
        }))?;
        let copies = match exchange.next().await? {
            Step::Result(v) => v,
            Step::Refused(e) => return Err(Error::from(e).into()),
            _ => bail!("expected recovery copies"),
        };
        let key_ids = || copies.keys.iter().map(|copy| copy.unredacted.key_id);
        let guard_ids = || copies.guard_keys.iter().map(|c| c.unredacted.guard_key_id);
        ensure!(
            copies
                .keys
                .iter()
                .all(|copy| copy.unredacted.recipient == *recipient)
                && copies
                    .guard_keys
                    .iter()
                    .all(|copy| copy.unredacted.recipient == *recipient)
                && key_ids().all(|id| {
                    keys.contains(&id) && inventory.keys.iter().any(|key| key.id == id)
                })
                && guard_ids().all(|id| {
                    guard_keys.contains(&id) && inventory.guard_keys.iter().any(|g| g.id == id)
                })
                && unique(key_ids())
                && unique(guard_ids()),
            "the leader sent other recovery copies than the ones asked for"
        );
        Ok(copies)
    }

    /// Opens every copy that the coverage lists, reference by reference,
    /// and reports what the keys of the operator open. `unrecovered` says
    /// whether that suffices.
    pub async fn check_recovery(&self, inventory: &Inventory) -> Result<Vec<RecoveryCheck>> {
        let mut checks = vec![];
        for (recipient, material) in by_reference(&inventory.coverage, |_| true) {
            checks.push(self.check_copies(inventory, recipient, material).await?);
        }
        Ok(checks)
    }

    async fn check_copies(
        &self,
        inventory: &Inventory,
        recipient: WrappingKeyRef,
        material: Material,
    ) -> Result<RecoveryCheck> {
        let state = &inventory.position.state;
        let cluster = &inventory.position.cluster_id;
        let coverage = &inventory.coverage;
        let Material { keys, guard_keys } = material;
        let copies = self
            .recovery_copies(
                inventory,
                recipient.clone(),
                keys.clone(),
                guard_keys.clone(),
            )
            .await?;
        let from = self.held(state, Purpose::Custody, &recipient);
        let opened: Vec<u64> = copies
            .keys
            .iter()
            .filter(|copy| {
                let key = context(inventory, copy);
                self.keys.custody.open_key_copy(&from, &key, copy).is_some()
            })
            .map(|copy| copy.unredacted.key_id)
            .collect();
        let from = self.held(state, Purpose::Guard, &recipient);
        let guards_opened: Vec<u64> = copies
            .guard_keys
            .iter()
            .filter(|copy| {
                let guard = guard(inventory, copy);
                let secret = &self.keys.guard;
                secret
                    .open_guard_copy(&from, cluster, guard, copy)
                    .is_some()
            })
            .map(|copy| copy.unredacted.guard_key_id)
            .collect();
        let unopened = |all: Vec<u64>, opened: &[u64]| {
            all.into_iter().filter(|id| !opened.contains(id)).collect()
        };
        Ok(RecoveryCheck {
            current: recipient == coverage.custody || recipient == coverage.guard,
            recipient,
            keys_unopened: unopened(keys, &opened),
            keys: opened,
            guard_keys_unopened: unopened(guard_keys, &guards_opened),
            guard_keys: guards_opened,
        })
    }

    /// Seals to the current recipients what has no copy for them, from the
    /// copies of earlier references that the keys of the operator open.
    pub async fn rewrap(&self, inventory: &Inventory) -> Result<Rewrap> {
        let state = &inventory.position.state;
        let cluster = &inventory.position.cluster_id;
        let custody = control::custody_recipient(state);
        let guard_recipient = control::guard_recipient(state);
        let mut keys = BTreeMap::new();
        let mut guard_keys = BTreeMap::new();
        for (recipient, sealed) in by_reference(&inventory.coverage, |current| !current) {
            let lacking = |ids: Vec<u64>, made: &BTreeMap<u64, Mutation>| -> Vec<u64> {
                ids.into_iter()
                    .filter(|id| !made.contains_key(id))
                    .collect()
            };
            let copies = self
                .recovery_copies(
                    inventory,
                    recipient.clone(),
                    lacking(sealed.keys, &keys),
                    lacking(sealed.guard_keys, &guard_keys),
                )
                .await?;
            let from = self.held(state, Purpose::Custody, &recipient);
            for copy in &copies.keys {
                let key = context(inventory, copy);
                if let Some(copy) = self.keys.rewrap_key_copy(&from, custody, &key, copy) {
                    keys.insert(key.key.id, Mutation::Create(copy.into()));
                }
            }
            let from = self.held(state, Purpose::Guard, &recipient);
            for copy in &copies.guard_keys {
                let guard = guard(inventory, copy);
                let to = guard_recipient;
                if let Some(copy) = self.keys.rewrap_guard_copy(&from, to, cluster, guard, copy) {
                    guard_keys.insert(guard.id, Mutation::Create(copy.into()));
                }
            }
        }
        let coverage = &inventory.coverage;
        let keys_left = coverage.keys.iter().filter(|key| !key.current);
        let guards_left = coverage.guard_keys.iter().filter(|guard| !guard.current);
        Ok(Rewrap {
            keys_left: keys_left
                .map(|key| key.key_id)
                .filter(|id| !keys.contains_key(id))
                .collect(),
            guard_keys_left: guards_left
                .map(|guard| guard.guard_key_id)
                .filter(|id| !guard_keys.contains_key(id))
                .collect(),
            keys: keys.keys().copied().collect(),
            guard_keys: guard_keys.keys().copied().collect(),
            writes: inventory.writes(
                operation::REWRAP_RECOVERY,
                keys.into_values().chain(guard_keys.into_values()),
            ),
        })
    }

    /// `rewrap` with its writes signed and submitted in one call, for a
    /// root whose threshold is one. Reports the copies of every attempt.
    pub async fn rewrap_recovery(&self) -> Result<Rewrap> {
        let made = RefCell::new((BTreeSet::new(), BTreeSet::new()));
        let last = on_current_head(async || {
            let inventory = self.inventory().await?;
            let rewrap = self.rewrap(&inventory).await?;
            made.borrow_mut().0.extend(&rewrap.keys);
            made.borrow_mut().1.extend(&rewrap.guard_keys);
            for write in &rewrap.writes {
                self.commit(&inventory, write.clone()).await?;
            }
            Ok(rewrap)
        })
        .await?;
        let (keys, guard_keys) = made.into_inner();
        Ok(Rewrap {
            keys: keys.into_iter().collect(),
            guard_keys: guard_keys.into_iter().collect(),
            ..last
        })
    }

    /// The writes that delete the copies of an earlier reference, for the
    /// material that has a copy for the current recipient. A copy of the
    /// current reference and the last copy of a material stay. The keys of
    /// the operator have to open the current copy of each material first:
    /// after the deletion no other copy is left to recover it.
    pub async fn retire(
        &self,
        inventory: &Inventory,
        recipient: WrappingKeyRef,
    ) -> Result<Vec<ProposedWrite>> {
        let coverage = &inventory.coverage;
        let (custody, guard) = (&coverage.custody, &coverage.guard);
        ensure!(
            recipient != *custody && recipient != *guard,
            "the copies of the current recipient are not retired"
        );
        let both = |copies: &[WrappingKeyRef], current: &WrappingKeyRef| {
            copies.contains(&recipient) && copies.contains(current)
        };
        let keys = coverage.keys.iter();
        let keys: Vec<_> = keys
            .filter(|key| both(&key.copies, custody))
            .map(|key| key.key_id)
            .collect();
        let guard_keys = coverage.guard_keys.iter();
        let guard_keys: Vec<_> = guard_keys
            .filter(|key| both(&key.copies, guard))
            .map(|key| key.guard_key_id)
            .collect();
        ensure!(
            !keys.is_empty() || !guard_keys.is_empty(),
            "no copy of this reference is of a material with a copy for the current recipient"
        );
        let mut unopened = Material::default();
        if !keys.is_empty() {
            let material = Material {
                keys: keys.clone(),
                guard_keys: vec![],
            };
            let check = self.check_copies(inventory, custody.clone(), material);
            unopened.keys = check.await?.keys_unopened;
        }
        if !guard_keys.is_empty() {
            let material = Material {
                keys: vec![],
                guard_keys: guard_keys.clone(),
            };
            let check = self.check_copies(inventory, guard.clone(), material);
            unopened.guard_keys = check.await?.guard_keys_unopened;
        }
        ensure!(
            unopened.is_empty(),
            "the recovery keys of this device do not open the current copies of {unopened}, so \
             the earlier copies stay"
        );
        let copies = self
            .recovery_copies(inventory, recipient, keys, guard_keys)
            .await?;
        let delete = |entity_type, id| Mutation::Delete {
            entity_type,
            id,
            version: 2,
        };
        let keys = copies.keys.iter().map(|copy| copy.unredacted.id);
        let guard_keys = copies.guard_keys.iter().map(|copy| copy.unredacted.id);
        let mutations = keys
            .map(|id| delete(EntityType::CustodialKeyRecovery, id))
            .chain(guard_keys.map(|id| delete(EntityType::GuardKeyRecovery, id)));
        let writes = inventory.writes(operation::RETIRE_RECOVERY_COPIES, mutations);
        ensure!(
            !writes.is_empty(),
            "the leader has no copy of this reference"
        );
        Ok(writes)
    }

    /// `retire` with its writes signed and submitted in one call, for a
    /// root whose threshold is one. Returns the number of copies deleted.
    pub async fn retire_recovery_copies(&self, recipient: WrappingKeyRef) -> Result<usize> {
        let deleted = Cell::new(0);
        on_current_head(async || {
            let inventory = self.inventory().await?;
            for write in self.retire(&inventory, recipient.clone()).await? {
                let copies = write.mutations.len();
                self.commit(&inventory, write).await?;
                deleted.set(deleted.get() + copies);
            }
            Ok(())
        })
        .await?;
        Ok(deleted.get())
    }
}
