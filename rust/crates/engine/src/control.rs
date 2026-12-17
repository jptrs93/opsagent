//! Control is an independently authenticated chain inside core. A replica
//! verifies a change before using the new leader's key to check the seal.
use crate::{Engine, Error, Mutation, Result, series::*};
use datamodel::partitions::{redacted as private, unredacted as public};
use datamodel::{
    Record,
    block::{AuthorKind, Block, BlockSeal, EventHeader, MutationKind},
    entities::core::*,
    redacted::head_digest,
};
use ring::signature::{ED25519, UnparsedPublicKey};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub use datamodel::operation_id::system::APPLY_CONTROL;

pub(crate) fn upgrading(old: Option<&ControlStatement>, new: &ControlStatement) -> bool {
    old.is_some_and(|c| c.policy.write_trust == WriteTrust::TrustedPrimary)
        && new.policy.write_trust == WriteTrust::VerifiedWrites
}

pub fn reference(epoch: u64, block_seq: PositiveU64, seal: &BlockSeal) -> BlockReference {
    BlockReference {
        epoch: PositiveU64(epoch),
        block_seq,
        core_head_hash: head_digest(&seal.core),
        reported_head_hash: head_digest(&seal.reported),
    }
}

pub fn seal_digest(tenant: &[u8; 32], parent: &BlockReference) -> [u8; 32] {
    Sha256::new()
        .chain_update(tenant)
        .chain_update(parent.epoch.0.to_be_bytes())
        .chain_update(parent.block_seq.0.to_be_bytes())
        .chain_update(parent.core_head_hash)
        .chain_update(parent.reported_head_hash)
        .finalize()
        .into()
}

pub fn verify(key: &NonEmptyBytes, message: &[u8], signature: &NonEmptyBytes) -> Result<()> {
    UnparsedPublicKey::new(&ED25519, &key.0)
        .verify(message, &signature.0)
        .map_err(|_| Error::Denied)
}

pub use datamodel::control::{ControlVerification, members};

pub fn verify_seal(
    control: &ControlStatement,
    tenant: &[u8; 32],
    parent: &BlockReference,
    signature: &[u8],
) -> Result<()> {
    match control.policy.write_trust {
        WriteTrust::TrustedPrimary if signature.is_empty() => Ok(()),
        _ => UnparsedPublicKey::new(&ED25519, &control.leader.signing_public_key.0)
            .verify(&seal_digest(tenant, parent), signature)
            .map_err(|_| Error::Denied),
    }
}

pub fn verify_record(
    tenant: &[u8; 32],
    previous: Option<&ControlStatement>,
    record: &ControlRecord,
) -> Result<()> {
    datamodel::control::verify_record(tenant, previous, record, |key, hash, sig| {
        verify(key, hash, sig).is_ok()
    })
    .map_err(Error::Chain)
}

/// A VerifiedWrites parent carries detached evidence. In TrustedPrimary
/// the controller must establish the accepted head independently.
pub fn verify_proposal(
    tenant: &[u8; 32],
    current: &ControlStatement,
    proposal: &datamodel::protocols::ControlProposal,
) -> Result<()> {
    let ControlStatementParent::ControlSuccessor(parent) = &proposal.statement.parent else {
        return Err(Error::Denied);
    };
    if parent.previous_hash != current.digest()
        || parent.resume_from.epoch != current.sequence
        || current.sequence.0.checked_add(1) != Some(proposal.statement.sequence.0)
        || !current.standbys.contains(&proposal.statement.leader)
    {
        return Err(Error::Chain("invalid proposed handover"));
    }
    verify_seal(
        current,
        tenant,
        &parent.resume_from,
        &proposal.resume_signature,
    )
}

pub(crate) fn verify_offer(
    id: &[u8; 32],
    control: &ControlStatement,
    offer: &MintOffer,
) -> Result<()> {
    let t = &offer.terms;
    if &t.cluster != id
        || t.leader != control.leader.node_id
        || t.leadership_epoch != control.sequence.0
    {
        return Err(Error::Denied);
    }
    verify(
        &control.leader.signing_public_key,
        &t.digest(),
        offer.signature.as_ref().ok_or(Error::Denied)?,
    )
}

impl Engine {
    pub fn leader(&self) -> u64 {
        self.scheduler.as_ref().expect("running primary").primary
    }
    pub fn control(&self) -> Result<Option<ControlRecord>> {
        let Some(head) = self.head() else {
            return Ok(None);
        };
        Ok(self
            .latest::<ControlRecord>(head.epoch)?
            .and_then(|v| v.value))
    }
    pub fn block_reference(&self) -> Option<BlockReference> {
        self.head()
            .map(|h| reference(h.epoch, h.block_seq, &h.seal))
    }
    pub(crate) fn check_successor(
        &self,
        tenant: &[u8; 32],
        old: Option<&ControlStatement>,
        record: &ControlRecord,
    ) -> Result<()> {
        self.check_history(tenant, old, record, ControlVerification::Required)
    }
    fn check_history(
        &self,
        tenant: &[u8; 32],
        old: Option<&ControlStatement>,
        record: &ControlRecord,
        mode: ControlVerification,
    ) -> Result<()> {
        datamodel::control::verify_history(tenant, old, record, mode, |key, hash, sig| {
            verify(key, hash, sig).is_ok()
        })
        .map_err(Error::Chain)?;
        if let ControlStatementParent::ControlSuccessor(parent) = &record.statement.parent {
            if Some(&parent.resume_from) != self.block_reference().as_ref() {
                return Err(Error::Chain("control requires exact parent"));
            }
            verify_seal(
                old.unwrap(),
                tenant,
                &parent.resume_from,
                &self.head().unwrap().seal.signature,
            )?;
        }
        Ok(())
    }

    /// A planned move stops admission and drains the old writer first. The
    /// new writer commits this event alone before starting its operators.
    pub fn apply_control(
        &mut self,
        now: i64,
        tenant: &[u8; 32],
        mut record: ControlRecord,
        admit: Vec<Node>,
    ) -> Result<()> {
        if self.has_pending_writes() {
            return Err(Error::Busy);
        }
        let old = self.control()?.map(|r| r.statement);
        self.check_successor(tenant, old.as_ref(), &record)?;
        let s = &record.statement;
        let epoch = s.sequence.0;
        let leader = s.leader.node_id;
        if self.scheduler.as_ref().is_some_and(|x| x.primary != leader) {
            return Err(Error::Denied);
        }
        let mut writer = self.open_block(epoch, now)?;
        record.id = writer.next_id(CONTROL_RECORD);
        if record.id != epoch {
            return Err(Error::Chain("control sequence mismatch"));
        }
        let mut node_changes = Vec::new();
        let mut admissions = BTreeMap::new();
        for node in admit {
            if old.is_some()
                && (node.unredacted.worker()
                    || node.unredacted.profile.is_some()
                    || node.unredacted.invite.is_some()
                    || node.unredacted.release.is_some()
                    || node.redacted.reported.key_material.is_some())
            {
                return Err(Error::Denied);
            }
            if admissions.insert(node.unredacted.id, node).is_some() {
                return Err(Error::Denied);
            }
        }
        for m in members(s) {
            let existing = writer.view().latest::<Node>(m.node_id)?;
            let create = existing.is_none();
            let n = existing
                .or_else(|| admissions.remove(&m.node_id))
                .ok_or(Error::Denied)?;
            if n.unredacted.status != NodeLifecycleStatus::MemberActive
                || n.unredacted.signing_public_key != m.signing_public_key
            {
                return Err(Error::Denied);
            }
            if create {
                node_changes.push(Mutation::Create(n.into()));
            }
        }
        if !admissions.is_empty() {
            return Err(Error::Denied);
        }
        if let Some(old) = old.as_ref() {
            for m in members(old).filter(|m| !members(s).any(|v| v == *m)) {
                let mut n = writer.view().require::<Node>(m.node_id)?;
                if !n.unredacted.worker() {
                    n.unredacted.status = NodeLifecycleStatus::MemberEvicted;
                    n.redacted.reported.key_material = None;
                    node_changes.push(writer.put(n)?);
                }
                for slot in writer.live_ids(SECRET_KEYSLOT) {
                    let held = writer.view().require::<SecretKeyslot>(slot)?;
                    if let public::SecretKeyslotRecipient::Machine(owner) =
                        held.unredacted.recipient
                        && owner.node_id == m.node_id
                    {
                        node_changes.push(writer.delete(crate::EntityType::SecretKeyslot, slot)?);
                    }
                }
            }
        }
        if upgrading(old.as_ref(), s) {
            node_changes.extend(writer.engine.retire_write_authority(now)?);
        }
        let delta = writer.prepare_changes(
            std::iter::once(Mutation::Create(record.into())).chain(node_changes),
        )?;
        writer.apply(
            EventHeader {
                author_kind: if old.is_none() {
                    AuthorKind::RootKey
                } else {
                    AuthorKind::Node
                },
                author: if old.is_none() { 0 } else { leader },
                session: None,
                author_time: now,
                operation_id: APPLY_CONTROL,
            },
            None,
            delta,
        )?;
        writer.retain();
        Ok(())
    }

    // A control change starts a fresh block, so these are all committed versions.
    fn retire_write_authority(&self, now: i64) -> Result<Vec<Mutation>> {
        let mut changes = Vec::new();
        let next = |series, id| {
            self.indexes().entities.versions[&(series, id)]
                .checked_add(1)
                .ok_or(Error::Exhausted("version exhausted"))
        };
        for mut key in self.records::<UserSigningKey>()? {
            if key.revoked_at.is_none() {
                key.revoked_at = Some(now);
                changes.push(Mutation::Update {
                    version: next(USER_SIGNING_KEY, key.id)?,
                    entity: key.into(),
                });
            }
        }
        for mut key in self.records::<AgentSigningKey>()? {
            if key.revoked_at.is_none() {
                key.revoked_at = Some(now);
                changes.push(Mutation::Update {
                    version: next(AGENT_SIGNING_KEY, key.id)?,
                    entity: key.into(),
                });
            }
        }
        for id in self.live(INSTANCE_SESSION) {
            changes.push(Mutation::Delete {
                entity_type: crate::EntityType::InstanceSession,
                id,
                version: next(INSTANCE_SESSION, id)?,
            });
        }
        Ok(changes)
    }

    /// Reconstruct the custodian's create before ID allocation. Its signature
    /// covers the recovery commitment carried by the following establishment.
    fn authenticate_mint(
        &self,
        id: &[u8; 32],
        control: &ControlStatement,
        event: &datamodel::block::WriteEvent,
        establish: &datamodel::block::WriteEvent,
    ) -> Result<()> {
        let [m] = event.mutations.as_slice() else {
            return Err(Error::Malformed);
        };
        let h = &event.header;
        if h.operation_id != datamodel::operation_id::cluster::ACQUIRE_CUSTODY
            || h.author_kind != AuthorKind::Node
            || h.session.is_some()
            || m.header.kind != MutationKind::Create
            || establish.header.operation_id != crate::operations::system::ACQUIRE_CUSTODY
            || establish.header.author != control.leader.node_id
        {
            return Err(Error::Denied);
        }
        let mut evidence =
            CustodianContribution::decode(m.body.payload.as_deref().ok_or(Error::Malformed)?)?;
        verify_offer(id, control, &evidence.offer)?;
        let t = &evidence.offer.terms;
        let assignment = self
            .latest::<CustodyAssignment>(t.assignment_id)?
            .and_then(|r| r.value)
            .ok_or(Error::Denied)?;
        if assignment.holder != CustodyAssignmentHolder::NodeId(h.author)
            || !assignment.covers(t.space_id)
        {
            return Err(Error::Denied);
        }
        let recovery = establish
            .mutations
            .iter()
            .find(|m| m.header.entity_type == CUSTODIAL_KEY_RECOVERY)
            .ok_or(Error::Denied)?;
        let r = CustodialKeyRecovery::decode(
            recovery.body.payload.as_deref().ok_or(Error::Malformed)?,
        )?;
        if r.unredacted.key_id != t.key_id || r.unredacted.root_key_id != t.root_id {
            return Err(Error::Denied);
        }
        let wrapped = match &r.redacted.material {
            private::CustodialKeyRecoveryMaterial::Standard(s) => &s.wrapped_private_key,
            private::CustodialKeyRecoveryMaterial::Threshold(s) => &s.wrapped_custodian_share,
        };
        if evidence.recovery_hash != <[u8; 32]>::from(Sha256::digest(wrapped.encoded())) {
            return Err(Error::Denied);
        }
        evidence.id = 0;
        let request = datamodel::protocols::AuthoredWrite {
            author_kind: h.author_kind,
            author: h.author,
            author_time: h.author_time,
            session: None,
            signature: None,
            mutations: vec![Mutation::Create(evidence.into()).into()],
        };
        let signer = self
            .latest::<Node>(h.author)?
            .and_then(|r| r.value)
            .ok_or(Error::Denied)?;
        verify(
            &signer.unredacted.signing_public_key,
            &request.node_digest(id, h.operation_id),
            event.signature.as_ref().ok_or(Error::Denied)?,
        )
    }

    /// Verify the proposed epoch and seal before replaying any of its events.
    pub fn authenticate(&self, tenant: &[u8; 32], b: &Block) -> Result<()> {
        self.authenticate_history(tenant, b, ControlVerification::Required)
    }

    pub(crate) fn authenticate_history(
        &self,
        tenant: &[u8; 32],
        b: &Block,
        mode: ControlVerification,
    ) -> Result<()> {
        let old = self.control()?.map(|r| r.statement);
        let mut next = None;
        for (i, e) in b.core.iter().flat_map(|stream| &stream.events).enumerate() {
            for (j, m) in e.mutations.iter().enumerate() {
                if m.header.entity_type == CUSTODIAN_CONTRIBUTION {
                    let control = next.as_ref().or(old.as_ref()).ok_or(Error::Denied)?;
                    let following = b
                        .core
                        .as_ref()
                        .unwrap()
                        .events
                        .get(i + 1)
                        .ok_or(Error::Malformed)?;
                    self.authenticate_mint(tenant, control, e, following)?;
                }
                if m.header.entity_type != CONTROL_RECORD {
                    continue;
                }
                if i != 0
                    || j != 0
                    || e.header.operation_id != APPLY_CONTROL
                    || m.header.kind != MutationKind::Create
                    || m.header.entity_id != b.epoch
                {
                    return Err(Error::Chain("misplaced control record"));
                }
                let r = ControlRecord::decode(m.body.payload.as_deref().ok_or(Error::Malformed)?)?;
                if r.id != b.epoch
                    || (e.header.author_kind, e.header.author)
                        != if old.is_none() {
                            (AuthorKind::RootKey, 0)
                        } else {
                            (AuthorKind::Node, r.statement.leader.node_id)
                        }
                    || e.header.session.is_some()
                {
                    return Err(Error::Denied);
                }
                self.check_history(tenant, old.as_ref(), &r, mode)?;
                let mut expected = BTreeMap::new();
                if upgrading(old.as_ref(), &r.statement) {
                    for change in self.retire_write_authority(b.time)? {
                        let m: datamodel::block::Mutation = change.into();
                        expected.insert((m.header.entity_type, m.header.entity_id), m);
                    }
                }
                for change in &e.mutations[1..] {
                    let h = &change.header;
                    if matches!(
                        (h.entity_type, h.kind),
                        (NODE, MutationKind::Create | MutationKind::Update)
                            | (SECRET_KEYSLOT, MutationKind::Delete)
                    ) {
                        continue;
                    }
                    if expected.remove(&(h.entity_type, h.entity_id)).as_ref() != Some(change) {
                        return Err(Error::Denied);
                    }
                }
                if !expected.is_empty() {
                    return Err(Error::Denied);
                }
                for member in members(&r.statement) {
                    let node = if let Some(change) = e.mutations.iter().find(|v| {
                        v.header.entity_type == NODE && v.header.entity_id == member.node_id
                    }) {
                        Node::decode(change.body.payload.as_deref().ok_or(Error::Malformed)?)?
                    } else {
                        self.latest::<Node>(member.node_id)?
                            .and_then(|r| r.value)
                            .ok_or(Error::Denied)?
                    };
                    if node.unredacted.status != NodeLifecycleStatus::MemberActive
                        || node.unredacted.signing_public_key != member.signing_public_key
                    {
                        return Err(Error::Denied);
                    }
                }
                next = Some(r.statement);
            }
        }
        let control = next
            .or(old)
            .ok_or(Error::Chain("missing control genesis"))?;
        if b.epoch != control.sequence.0 {
            return Err(Error::Chain("unexpected control epoch"));
        }
        if control.policy.write_trust == WriteTrust::VerifiedWrites
            && b.core.iter().flat_map(|stream| &stream.events).any(|e| {
                e.header.operation_id >> 16 != datamodel::operation_id::SYSTEM >> 16
                    && e.signature.is_none()
            })
        {
            return Err(Error::Denied);
        }
        verify_seal(
            &control,
            tenant,
            &reference(b.epoch, b.block_seq, &b.seal),
            &b.seal.signature,
        )
    }
}
