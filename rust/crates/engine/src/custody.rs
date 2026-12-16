//! Inline consequences reserve epochs. Only an authenticated acquisition
//! can establish one, and only after its participants persist their parts.
use crate::{
    Engine, EntityRecord, EntityType, Error, Mutation, Result, WriteContext, operations::system,
    series::*,
};
use datamodel::partitions::{redacted as private, unredacted as public};
use datamodel::{entities::core::*, protocols::PreparedRoot};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, PartialEq)]
pub(crate) struct Changes {
    pub created: Vec<SpaceNumber>,
    pub deleted: Vec<SpaceNumber>,
    pub admitted: Vec<u64>,
    pub evicted: BTreeSet<u64>,
    pub system: bool,
}

fn empty_inventory() -> KeyMaterialStatus {
    KeyMaterialStatus {
        machine_slots: vec![],
        private_keys: vec![],
        primary_shares: vec![],
        custodian_shares: vec![],
    }
}

impl Engine {
    pub fn records<T: EntityRecord>(&self) -> Result<Vec<T>> {
        self.live(T::TYPE as u32)
            .map(|id| self.latest::<T>(id).map(|r| r.unwrap().value.unwrap()))
            .collect()
    }

    pub fn recovery_copies(&self, root: RootKey) -> Result<PreparedRoot> {
        let mut slots = self.records::<SecretKeyslot>()?;
        slots.retain(|s| match &s.unredacted.recipient {
            public::SecretKeyslotRecipient::Recovery(r) => r.root_key_id == root.id,
            public::SecretKeyslotRecipient::Machine(_) => false,
        });
        let mut custody = self.records::<CustodialKeyRecovery>()?;
        custody.retain(|r| r.unredacted.root_key_id == root.id);
        Ok(PreparedRoot {
            root,
            slots,
            custody,
        })
    }

    pub fn assignment(&self, node: u64) -> Result<Option<CustodyAssignment>> {
        for (series, id) in self.indexes().laws.referring_to(NODE, node) {
            if series == CUSTODY_ASSIGNMENT {
                return Ok(self.latest::<CustodyAssignment>(id)?.and_then(|v| v.value));
            }
        }
        Ok(None)
    }

    pub fn custody_pair(&self, key: u64, assignment: u64) -> Result<Option<CustodianPair>> {
        for (series, id) in self.indexes().laws.referring_to(CUSTODIAL_KEY, key) {
            if series == CUSTODIAN_PAIR {
                let pair = self.latest::<CustodianPair>(id)?.unwrap().value.unwrap();
                if pair.assignment_id == assignment {
                    return Ok(Some(pair));
                }
            }
        }
        Ok(None)
    }

    pub fn current_key(&self, space: Option<SpaceNumber>) -> Result<CustodialKey> {
        let id = self
            .indexes()
            .laws
            .custody_keys
            .range((space, 0, 0)..=(space, u64::MAX, u64::MAX))
            .next_back()
            .ok_or(Error::Unavailable)?
            .2;
        let key = self.latest::<CustodialKey>(id)?.unwrap().value.unwrap();
        key.public_key().ok_or(Error::Unavailable)?;
        Ok(key)
    }

    /// A lost remote primary share can be replaced by a sibling join.
    pub fn retire_pairs(&mut self, now: i64, missing: &[u64]) -> Result<()> {
        self.write(now, |w| {
            let changes = missing
                .iter()
                .map(|&id| w.delete(EntityType::CustodianPair, id))
                .collect::<Result<_>>()?;
            w.install_material(changes)
        })
    }

    /// A disaster restore invalidates every old primary share. Siblings
    /// see their missing pairs in core and request new ones.
    pub fn restore_pairs(&mut self, now: i64, pairs: Vec<CustodianPair>) -> Result<()> {
        self.write(now, |w| {
            if w.established_keys()?
                .into_iter()
                .ne(pairs.iter().map(|p| p.key_id))
            {
                return Err(Error::Invalid("custodial key inventory changed"));
            }
            let mut changes = vec![];
            for id in w.live_ids(CUSTODIAN_PAIR) {
                changes.push(w.delete(EntityType::CustodianPair, id)?);
            }
            for (i, mut p) in pairs.into_iter().enumerate() {
                p.id = w.next_id(CUSTODIAN_PAIR) + i as u64;
                changes.push(Mutation::Create(p.into()));
            }
            w.install_material(changes)
        })
    }

    pub fn install_machine_slots(&mut self, now: i64, slots: Vec<SecretKeyslot>) -> Result<()> {
        self.write(now, |w| {
            let mut changes = vec![];
            let leader = w.primary_header(system::PREPARE_CUSTODY).author;
            for id in w.live_ids(SECRET_KEYSLOT) {
                let slot = w.view().require::<SecretKeyslot>(id)?;
                if let public::SecretKeyslotRecipient::Machine(m) = slot.unredacted.recipient
                    && m.node_id == leader
                {
                    changes.push(w.delete(EntityType::SecretKeyslot, id)?);
                }
            }
            for (i, mut s) in slots.into_iter().enumerate() {
                s.unredacted.id = w.next_id(SECRET_KEYSLOT) + i as u64;
                changes.push(Mutation::Create(s.into()));
            }
            w.install_material(changes)
        })
    }

    /// Rebuild once from the machine store during installation or recovery.
    pub fn report_inventory(
        &mut self,
        now: i64,
        inventory: impl FnOnce(&[CustodialKey], &[CustodianPair], &[SecretKeyslot]) -> KeyMaterialStatus,
    ) -> Result<()> {
        self.write(now, |w| {
            let status = inventory(&w.material()?, &w.material()?, &w.material()?);
            let mut node = w.view().require::<Node>(w.leader())?;
            if node.redacted.reported.key_material.as_ref() != Some(&status) {
                node.redacted.reported.key_material = Some(status);
                w.install_material(vec![w.put(node)?])?;
            }
            Ok(())
        })
    }

    /// Recheck the staged view, including changes accepted earlier this turn.
    /// A mint establishes the reserved epoch and its recovery in one write.
    pub fn acquire_custody(
        &mut self,
        now: i64,
        node: u64,
        assignment: u64,
        key: CustodialKey,
        recovery: Option<(CustodialKeyRecovery, datamodel::protocols::AuthoredWrite)>,
        pair: Option<CustodianPair>,
    ) -> Result<datamodel::protocols::CustodySource> {
        use datamodel::protocols::CustodySource;
        self.write(now, |w| {
            let view = w.view();
            let a = view.require::<CustodyAssignment>(assignment)?;
            let old = view.require::<CustodialKey>(key.id)?;
            let suite = view.require::<SystemConfig>(1)?.unredacted.custody_suite;
            if a.holder != CustodyAssignmentHolder::NodeId(node)
                || !a.covers(key.space_id)
                || old.space_id != key.space_id
                || old.epoch != key.epoch
                || key.public_key().is_none()
                || pair.is_some() != (suite == CustodySuite::Tdh2a)
            {
                return Err(Error::Denied);
            }
            crate::resources::member(&view.require::<Node>(node)?)?;
            let mut changes = vec![];
            let mut mint = None;
            if let Some((mut r, write)) = recovery {
                let wrapped = match (&r.unredacted.material, &r.redacted.material, &pair) {
                    (_, private::CustodialKeyRecoveryMaterial::Standard(v), None) => {
                        &v.wrapped_private_key
                    }
                    (
                        public::CustodialKeyRecoveryMaterial::Threshold(v),
                        private::CustodialKeyRecoveryMaterial::Threshold(hidden),
                        Some(p),
                    ) if v.primary_point == p.primary_point
                        && v.custodian_point == p.custodian_point =>
                    {
                        &hidden.wrapped_custodian_share
                    }
                    _ => return Err(Error::Denied),
                };
                let mut evidence = write.mint_contribution(wrapped).ok_or(Error::Denied)?;
                let t = &evidence.offer.terms;
                if let Some(control) = view.latest::<ControlRecord>(w.epoch)? {
                    let tenant = view.require::<ControlRecord>(1)?.statement.digest();
                    crate::control::verify_offer(&tenant, &control.statement, &evidence.offer)?;
                }
                let op = datamodel::operation_id::cluster::ACQUIRE_CUSTODY;
                if t.assignment_id != assignment
                    || t.key_id != key.id
                    || t.key_epoch != key.epoch
                    || t.space_id != key.space_id
                    || t.suite != suite
                    || t.root_id != r.unredacted.root_key_id
                    || t.leader != w.leader()
                    || t.leadership_epoch != w.epoch
                    || pair.as_ref().map(|p| p.primary_point) != t.primary_point
                    || pair
                        .as_ref()
                        .map(|p| p.custodian_point)
                        .or_else(|| key.public_key())
                        != Some(evidence.custodian_point)
                    || write.author != node
                {
                    return Err(Error::Denied);
                }
                crate::control::verify(
                    &view.require::<Node>(node)?.unredacted.signing_public_key,
                    &write.node_digest(&t.cluster, op),
                    write.signature.as_ref().ok_or(Error::Denied)?,
                )?;
                evidence.id = w.next_id(CUSTODIAN_CONTRIBUTION);
                mint = Some((
                    datamodel::block::EventHeader {
                        author_kind: datamodel::block::AuthorKind::Node,
                        author: node,
                        author_time: write.author_time,
                        session: None,
                        operation_id: op,
                    },
                    write.signature,
                    evidence,
                ));
                if old.public_key().is_some()
                    || r.unredacted.key_id != key.id
                    || view.laws().access.root_ids().next() != Some(r.unredacted.root_key_id)
                {
                    return Err(Error::Unavailable);
                }
                changes.push(w.put(key.clone())?);
                r.unredacted.id = w.next_id(CUSTODIAL_KEY_RECOVERY);
                changes.push(Mutation::Create(r.into()));
            } else if key != old {
                return Err(Error::Unavailable);
            }
            let mut retired = None;
            let source = if let Some(mut pair) = pair {
                if pair.assignment_id != a.id || pair.key_id != key.id {
                    return Err(Error::Denied);
                }
                for (s, id) in view.referring_to(CUSTODIAL_KEY, key.id) {
                    if s == CUSTODIAN_PAIR
                        && view.require::<CustodianPair>(id)?.assignment_id == a.id
                    {
                        retired = Some(id);
                        changes.push(w.delete(EntityType::CustodianPair, id)?);
                    }
                }
                let id = w.next_id(CUSTODIAN_PAIR);
                pair.id = id;
                changes.push(Mutation::Create(pair.into()));
                CustodySource::CustodianPairId(id)
            } else {
                CustodySource::CustodyAssignmentId(assignment)
            };
            // These points have been persisted by the participants. Publish
            // the primary's inventory in the same event as the new pair.
            if node == w.leader() || suite == CustodySuite::Tdh2a {
                let mut leader = w.view().require::<Node>(w.leader())?;
                let status = leader
                    .redacted
                    .reported
                    .key_material
                    .get_or_insert_with(empty_inventory);
                match source {
                    CustodySource::CustodyAssignmentId(_) => {
                        let i = status.private_keys.partition_point(|&id| id < key.id);
                        status.private_keys.insert(i, key.id);
                    }
                    CustodySource::CustodianPairId(id) => {
                        if let Some(old) = retired {
                            status.primary_shares.retain(|&i| i != old);
                        }
                        status.primary_shares.push(id);
                        if node == leader.unredacted.id {
                            status.custodian_shares.push(id);
                        }
                    }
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
                w.apply(w.primary_header(system::ACQUIRE_CUSTODY), None, delta)?;
            }
            Ok(source)
        })
    }
}

impl WriteContext<'_> {
    fn leader(&self) -> u64 {
        self.primary_header(system::PREPARE_CUSTODY).author
    }

    pub(crate) fn established_keys(&self) -> Result<Vec<u64>> {
        Ok(self
            .material::<CustodialKey>()?
            .into_iter()
            .filter(|k| k.public_key().is_some())
            .map(|k| k.id)
            .collect())
    }

    pub(crate) fn prepare_custody(&mut self, events: Changes) -> Result<()> {
        let mut changes = vec![];
        for (next, node) in (self.next_id(CUSTODY_ASSIGNMENT)..).zip(events.admitted) {
            let a = CustodyAssignment {
                id: next,
                holder: CustodyAssignmentHolder::NodeId(node),
                spaces: CustodyAssignmentSpaces::AllSpaces(AllSpaces {}),
                system: true,
            };
            changes.push(Mutation::Create(a.into()));
        }
        let mut reserve = BTreeMap::new();
        if events.system {
            reserve.insert(None, 1);
        }
        for space in events.created {
            reserve.insert(Some(space), 1);
        }
        let mut removed = vec![];
        let mut retired = BTreeSet::new();
        for node in events.evicted {
            for (series, id) in self.view().referring_to(NODE, node) {
                if series != CUSTODY_ASSIGNMENT {
                    continue;
                }
                removed.push(self.view().require::<CustodyAssignment>(id)?);
                for (s, pair) in self.view().referring_to(CUSTODY_ASSIGNMENT, id) {
                    if s == CUSTODIAN_PAIR {
                        retired.insert(pair);
                        changes.push(self.delete(EntityType::CustodianPair, pair)?);
                    }
                }
                changes.push(self.delete(EntityType::CustodyAssignment, id)?);
            }
        }
        if !retired.is_empty() {
            let mut leader = self.view().require::<Node>(self.leader())?;
            let status = leader.redacted.reported.key_material.as_mut().unwrap();
            status.primary_shares.retain(|id| !retired.contains(id));
            changes.push(self.put(leader)?);
        }
        let rotate = !removed.is_empty()
            && self
                .view()
                .require::<SystemConfig>(1)?
                .unredacted
                .custody_suite
                == CustodySuite::Standard;
        if rotate || !events.deleted.is_empty() {
            for key in self.material::<CustodialKey>()? {
                if key.space_id.is_some_and(|s| events.deleted.contains(&s)) {
                    if key.public_key().is_none() {
                        changes.push(self.delete(EntityType::CustodialKey, key.id)?);
                    }
                } else if rotate
                    && removed.iter().any(|a| a.covers(key.space_id))
                    && key.space_id.is_none_or(|s| self.exists(SPACE, s.0))
                {
                    if key.public_key().is_none() {
                        // No new values can yet have been sealed under this epoch.
                        reserve.remove(&key.space_id);
                    } else {
                        reserve.insert(key.space_id, key.epoch.0 + 1);
                    }
                }
            }
        }
        for (id, (space_id, epoch)) in (self.next_id(CUSTODIAL_KEY)..).zip(reserve) {
            let k = CustodialKey {
                id,
                space_id,
                epoch: PositiveU64(epoch),
                state: CustodialKeyState::Pending(Pending {}),
            };
            changes.push(Mutation::Create(k.into()));
        }
        self.install_material(changes)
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
        self.apply(self.primary_header(system::PREPARE_CUSTODY), None, delta)?;
        Ok(())
    }
}

impl Engine {
    /// A replica can install only the machine slot negotiated by this
    /// exchange. Reported inventory is updated separately after local unlock.
    pub fn install_replica_slot(
        &mut self,
        now: i64,
        tenant: &[u8; 32],
        node: u64,
        request: &datamodel::protocols::PrimaryMaterialRequest,
        write: datamodel::protocols::AuthoredWrite,
    ) -> Result<u64> {
        use datamodel::{
            block::AuthorKind, operation_id::cluster, protocols::PrimaryMaterialRequestMaterial,
        };
        let PrimaryMaterialRequestMaterial::MasterVersion(version) = &request.material else {
            return Err(Error::Denied);
        };
        let operation = cluster::ACQUIRE_PRIMARY_MATERIAL;
        self.write(now, |w| {
            let control = w.view().require::<ControlRecord>(w.epoch)?;
            let member = control
                .statement
                .standbys
                .iter()
                .find(|m| m.node_id == node)
                .ok_or(Error::Denied)?;
            if request.control_hash != control.statement.digest()
                || write.author != node
                || write.author_kind != AuthorKind::Node
                || write.session.is_some()
            {
                return Err(Error::Denied);
            }
            crate::control::verify(
                &member.signing_public_key,
                &request.digest(tenant, w.leader(), node),
                request.signature.as_ref().ok_or(Error::Denied)?,
            )?;
            // The staged writer checks the standby signature on the slot
            // commitment. The transfer request above is a separate proof.
            if write.signature.is_none() {
                return Err(Error::Denied);
            }
            let [mutation] = write.mutations.as_slice() else {
                return Err(Error::Denied);
            };
            let Mutation::Create(crate::Entity::SecretKeyslot(mut slot)) =
                mutation.clone().try_into()?
            else {
                return Err(Error::Denied);
            };
            let (
                public::SecretKeyslotRecipient::Machine(owner),
                private::SecretKeyslotRecipient::Machine(machine),
            ) = (&slot.unredacted.recipient, &slot.redacted.recipient)
            else {
                return Err(Error::Denied);
            };
            let size = if version.purpose == KeyPurpose::PrimaryMaster {
                80
            } else {
                48
            };
            if slot.unredacted.id != 0
                || slot.unredacted.purpose != version.purpose
                || slot.unredacted.key_version != version.key_version
                || owner.node_id != node
                || machine.wrap.nonce.0.len() != 24
                || machine.wrap.ciphertext.0.len() != size
            {
                return Err(Error::Denied);
            }
            let mut changes = vec![];
            let mut retained = false;
            for s in w.material::<SecretKeyslot>()? {
                if s.unredacted.purpose == slot.unredacted.purpose
                    && s.unredacted.key_version == slot.unredacted.key_version
                {
                    match s.unredacted.recipient {
                        public::SecretKeyslotRecipient::Machine(m) if m.node_id == node => {
                            changes.push(w.delete(EntityType::SecretKeyslot, s.unredacted.id)?)
                        }
                        public::SecretKeyslotRecipient::Machine(m) if m.node_id == w.leader() => {
                            retained = true
                        }
                        _ => {}
                    }
                }
            }
            if !retained {
                return Err(Error::Denied);
            }
            let id = w.next_id(SECRET_KEYSLOT);
            slot.unredacted.id = id;
            changes.push(Mutation::Create((*slot).into()));
            let delta = w.prepare_changes(changes)?;
            let header = datamodel::block::EventHeader {
                author_kind: AuthorKind::Node,
                author: node,
                session: None,
                author_time: write.author_time,
                operation_id: operation,
            };
            w.apply(header, write.signature, delta)?;
            Ok(id)
        })
    }
}
