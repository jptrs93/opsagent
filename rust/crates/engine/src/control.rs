//! The control sequence in the engine. A decision is write 0 of its block:
//! the leader, a replica and the redacted verifier accept it against the
//! verified state before it, and that state governs the rest of the block
//! and its seal.
use crate::{
    Engine, Error, Mutation, Result, WriteContext, cluster::Slot, custody, hold, law, permit,
    series::*,
};
use ::control::{Verified, leader, leadership_epoch, transition};
use datamodel::{
    Record,
    block::{self, AuthorKind, Block, BlockSeal, EventHeader, MutationKind, WriteEvent},
    block_codec::mutation_hash,
    control::{
        BlockReference, ControlChanges, ControlCheckpoint, SignatureScheme, SigningKey, WriteTrust,
    },
    entities::core::{
        ControlWrite, CustodialSealed, CustodianPair, Node, NodeSignatureScheme, NodeSigningKey,
        NonEmptyBytes, Secret,
    },
    protocols::ControlProposal,
    redacted::head_digest,
    wire::CoreEvent,
};
use effects::Supplied;
use ring::signature::{ECDSA_P256_SHA256_FIXED, ED25519, UnparsedPublicKey, VerificationAlgorithm};

pub use datamodel::operation_id::system::APPLY_CONTROL;

pub(crate) mod effects;

/// The keys of the incoming machine of a leader replacement. Its signing
/// key is in the decision.
#[derive(Debug, Clone)]
pub struct LeaderMaterial {
    pub tls_key_fingerprint: [u8; 32],
    pub wg_public_key: [u8; 32],
    /// Fresh TDH2a pairs in place of every live pair. Their proofs bind the
    /// control head before the decision. None keeps every pair.
    pub pairs: Option<Vec<CustodianPair>>,
}

/// What the host supplies to a decision beside the decision.
pub struct ControlInput<'a> {
    /// The records of the control-only nodes that the decision admits. At
    /// genesis also the node of the leader.
    pub nodes: Vec<Node>,
    /// Present exactly when the decision states `effects`.
    pub leader: Option<LeaderMaterial>,
    /// Present exactly when the decision changes the cluster CA.
    pub seal: Option<&'a mut dyn FnMut(Slot, u64) -> Result<CustodialSealed>>,
}

impl std::fmt::Debug for ControlInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ControlInput")
            .field("nodes", &self.nodes)
            .field("leader", &self.leader)
            .field("seal", &self.seal.is_some())
            .finish()
    }
}

pub fn reference(block_seq: u64, seal: &BlockSeal) -> BlockReference {
    BlockReference {
        block_seq,
        write_seq: seal.write_seq,
        core_head_hash: head_digest(&seal.core),
        reported_head_hash: head_digest(&seal.reported),
    }
}

/// What the leader signs to seal a block of a leadership epoch.
pub fn seal_digest(cluster: &[u8; 32], epoch: u64, block: &BlockReference) -> [u8; 32] {
    datamodel::redacted::seal_digest(
        cluster,
        epoch,
        block.block_seq,
        block.write_seq,
        &block.core_head_hash,
        &block.reported_head_hash,
    )
}

pub fn verify(key: &NonEmptyBytes, message: &[u8], signature: &NonEmptyBytes) -> Result<()> {
    verify_bytes(&key.0, message, &signature.0)
}

pub(crate) fn verify_bytes(key: &[u8], message: &[u8], signature: &[u8]) -> Result<()> {
    UnparsedPublicKey::new(&ED25519, key)
        .verify(message, signature)
        .map_err(|_| Error::Denied)
}

/// One signature of a principal, by the scheme of its key.
pub fn verify_signing_key(key: &SigningKey, message: &[u8; 32], signature: &[u8]) -> bool {
    let algorithm: &dyn VerificationAlgorithm = match key.scheme {
        SignatureScheme::Ed25519 => &ED25519,
        SignatureScheme::EcdsaP256 => &ECDSA_P256_SHA256_FIXED,
    };
    UnparsedPublicKey::new(algorithm, &key.public_key)
        .verify(message, signature)
        .is_ok()
}

/// The seal of a block under the control state that governs it. The leader
/// may leave it unsigned under `TrustedLeader`, except on the block of a
/// leader replacement.
pub fn verify_seal(
    control: &Verified,
    epoch: u64,
    block: &BlockReference,
    replacement: bool,
    signature: &[u8],
) -> Result<()> {
    let trusted = control.state.verification.value.write_trust == WriteTrust::TrustedLeader;
    if trusted && !replacement && signature.is_empty() {
        return Ok(());
    }
    verify_bytes(
        &leader(&control.state).signing_key.public_key,
        &seal_digest(&control.cluster_id, epoch, block),
        signature,
    )
}

/// The decision of a write of `System.ApplyControl` with the sequence
/// number that its mutation states.
fn decision(event: &WriteEvent) -> Result<(u32, ControlWrite)> {
    let first = event.mutations.first().ok_or(Error::Malformed)?;
    let h = &first.header;
    hold(
        h.entity_type == CONTROL_WRITE
            && matches!(h.kind, MutationKind::Create | MutationKind::Update),
        &law::BLOCK_BLOCK_APPLY_CONTROL,
    )?;
    let payload = first.body.payload.as_deref().ok_or(Error::Malformed)?;
    Ok((h.version, ControlWrite::decode(payload)?))
}

/// True for the write that may hold a decision: the first write of a
/// block, by `System.ApplyControl`. Any other write that states the
/// operation or touches `ControlWrite` is refused.
fn decides(index: usize, event: &WriteEvent) -> Result<bool> {
    let decides = event.header.operation_id == APPLY_CONTROL;
    hold(index == 0 || !decides, &law::BLOCK_BLOCK_CONTROL_BOUNDARY)?;
    let mut rest = event.mutations.iter().skip(usize::from(decides));
    hold(
        !rest.any(|m| m.header.entity_type == CONTROL_WRITE),
        &law::BLOCK_BLOCK_APPLY_CONTROL,
    )?;
    Ok(decides)
}

/// The write that opens the next leadership epoch is alone in its block.
fn check_boundary(changes: &ControlChanges, writes: usize) -> Result<()> {
    hold(
        ::control::resume_from(changes).is_none() || writes == 1,
        &law::BLOCK_BLOCK_CONTROL_BOUNDARY,
    )
}

pub(crate) fn replaces(writes: &[WriteEvent]) -> bool {
    writes.first().is_some_and(|event| {
        event.header.operation_id == APPLY_CONTROL
            && decision(event).is_ok_and(|(_, write)| write.changes.effects.is_some())
    })
}

/// True for the block of a leader replacement.
pub fn replaces_leader(block: &Block) -> bool {
    replaces(&block.writes)
}

/// The control form of the signing key of a node.
pub(crate) fn principal_key(key: &NodeSigningKey) -> SigningKey {
    SigningKey {
        scheme: match key.scheme {
            NodeSignatureScheme::Ed25519 => SignatureScheme::Ed25519,
        },
        public_key: key.public_key.0.clone(),
    }
}

/// The key of a principal as a node states it. None for a key that no
/// node can have.
pub(crate) fn node_key(key: &SigningKey) -> Option<NodeSigningKey> {
    match key.scheme {
        SignatureScheme::Ed25519 => Some(NodeSigningKey::ed25519(&key.public_key)),
        SignatureScheme::EcdsaP256 => None,
    }
}

/// A standby proposes its own promotion from the block it has. Under
/// `VerifiedWrites` the proposal carries the seal of that block. Under
/// `TrustedLeader` the controller establishes the accepted head apart
/// from it.
pub fn verify_proposal(control: &Verified, epoch: u64, proposal: &ControlProposal) -> Result<()> {
    if control.control_seq.checked_add(1) != Some(proposal.control_seq.0) {
        return Err(Error::Stale);
    }
    let candidate = ::control::prepare(control, &proposal.changes)?;
    let Some(resume_from) = ::control::resume_from(&proposal.changes) else {
        return Err(Error::Law(&law::CONTROL_WRITE_LEADERSHIP));
    };
    let incoming = leader(&candidate.state).id;
    permit(
        ::control::standby_assignment(&control.state, incoming).is_some(),
        &law::CONTROL_WRITE_PROMOTION,
    )?;
    verify_seal(
        control,
        epoch,
        resume_from,
        false,
        &proposal.resume_signature,
    )
}

fn accepted_hash(change: &Mutation) -> [u8; 32] {
    mutation_hash(&change.clone().into())
}

impl Engine {
    pub fn leader(&self) -> u64 {
        self.scheduler.as_ref().expect("running leader").leader
    }

    /// The leadership epoch this leader writes in.
    pub fn epoch(&self) -> u64 {
        self.scheduler.as_ref().expect("running leader").epoch
    }

    /// The node that states the principal, in a block being built too.
    pub fn bound_node(&self, principal: u32) -> Option<u64> {
        self.indexes().laws.names.principal(principal)
    }

    /// The node of the leader. Unlike `leader` it needs no running scheduler.
    pub fn leader_node(&self) -> u64 {
        self.bound_node(leader(&self.verified().state).id)
            .expect("the leader is bound to a node")
    }

    pub fn block_reference(&self) -> Option<BlockReference> {
        self.head().map(|h| reference(h.block_seq.0, &h.seal))
    }

    /// The position after the stored decisions up to a sequence number.
    pub(crate) fn stored_control(&self, through: u32) -> Result<Option<Verified>> {
        let mut position: Option<Verified> = None;
        for version in self.history::<ControlWrite>(1)? {
            let control_seq = version.metadata.authorship.version.0;
            if control_seq > through {
                break;
            }
            let write = version.value.expect("every decision is retained");
            position = Some(match &position {
                None => ::control::genesis(&write.changes, &write.signatures)?,
                Some(previous) => ::control::accept(
                    previous,
                    control_seq,
                    &write.changes,
                    &write.signatures,
                    verify_signing_key,
                )?,
            });
        }
        Ok(position)
    }

    /// The block that holds a decision.
    pub fn control_block(&self, control_seq: u32) -> Result<u64> {
        let version = self.version::<ControlWrite>(1, control_seq)?;
        let missing = Error::Missing {
            series: CONTROL_WRITE,
            id: 1,
        };
        Ok(version.ok_or(missing)?.metadata.acceptance.block_seq)
    }

    /// The decisions after a sequence number, in order.
    pub fn control_sequence(&self, after: u32) -> Result<Vec<ControlWrite>> {
        let mut writes = Vec::new();
        for version in self.history::<ControlWrite>(1)? {
            if version.metadata.authorship.version.0 > after {
                writes.push(version.value.expect("every decision is retained"));
            }
        }
        Ok(writes)
    }

    /// The checkpoint of a decision, rebuilt by replay. `block` is the
    /// reference of `control_block(control_seq)`.
    pub fn control_checkpoint(
        &self,
        control_seq: u32,
        block: BlockReference,
    ) -> Result<ControlCheckpoint> {
        let position = self
            .stored_control(control_seq)?
            .filter(|position| position.control_seq == control_seq)
            .ok_or(Error::Missing {
                series: CONTROL_WRITE,
                id: 1,
            })?;
        Ok(::control::checkpoint(&position, block))
    }

    fn head_replaces_leader(&self) -> Result<bool> {
        let Some(head) = self.head() else {
            return Ok(false);
        };
        let latest = self.latest::<ControlWrite>(1)?;
        Ok(latest.is_some_and(|version| {
            version.metadata.acceptance.block_seq == head.block_seq.0
                && version
                    .value
                    .is_some_and(|write| write.changes.effects.is_some())
        }))
    }

    /// The seal of the head under the committed control state.
    pub(crate) fn verify_head_seal(&self) -> Result<()> {
        let head = self.head().ok_or(Error::Chain("missing control genesis"))?;
        verify_seal(
            self.verified(),
            head.epoch,
            &reference(head.block_seq.0, &head.seal),
            self.head_replaces_leader()?,
            &head.seal.signature,
        )
    }

    /// A handover names the exact head, which the outgoing leader sealed.
    fn check_handover(&self, changes: &ControlChanges) -> Result<()> {
        let Some(resume_from) = ::control::resume_from(changes) else {
            return Ok(());
        };
        hold(
            self.block_reference().as_ref() == Some(resume_from),
            &law::CONTROL_WRITE_LEADERSHIP,
        )?;
        self.verify_head_seal()
    }

    fn derive_effects(
        &self,
        t: Option<&::control::Transition>,
        after: &datamodel::control::ControlState,
        replacement: bool,
        input: &ControlInput<'_>,
    ) -> Result<(effects::Inventory, Vec<effects::Effect>)> {
        let inventory = self.control_inventory(t)?;
        let nodes: Vec<_> = input
            .nodes
            .iter()
            .map(|node| node.unredacted.clone())
            .collect();
        let supplied = Supplied {
            nodes: &nodes,
            leader: input.leader.as_ref(),
        };
        let effects = effects::derive(t, after, replacement, &inventory, &supplied)?;
        Ok((inventory, effects))
    }

    /// The value of `ControlChanges.effects` for the changes of a leader
    /// replacement on the current head. IDs come from that head, so the
    /// value holds for it alone.
    pub fn control_effects(
        &self,
        changes: &ControlChanges,
        input: &mut ControlInput<'_>,
    ) -> Result<[u8; 32]> {
        let previous = self.verified();
        let mut changes = changes.clone();
        changes.effects.get_or_insert([0; 32]);
        let candidate = ::control::prepare(previous, &changes)?;
        let t = transition(&previous.state, &candidate.state);
        let (_, effects) = self.derive_effects(Some(&t), &candidate.state, true, input)?;
        let seal = match &mut input.seal {
            Some(seal) => Some(&mut **seal as &mut dyn FnMut(Slot, u64) -> _),
            None => None,
        };
        let changes = self.fill(effects, &input.nodes, seal)?;
        let hashes: Vec<_> = changes.iter().map(accepted_hash).collect();
        Ok(::control::effects_commitment(&hashes))
    }

    /// Apply a decision as the first write of a new block, with its
    /// effects. A handover stops admission and drains the old writer
    /// first. The new writer commits this write alone before it starts
    /// its operators.
    pub fn apply_control(
        &mut self,
        now: i64,
        control_seq: u32,
        write: ControlWrite,
        mut input: ControlInput<'_>,
    ) -> Result<()> {
        if self.has_pending_writes() {
            return Err(Error::Busy);
        }
        let previous = self.control();
        let next = match previous {
            None if control_seq != 1 => return Err(Error::Stale),
            None => ::control::genesis(&write.changes, &write.signatures)?,
            Some(previous) => ::control::accept(
                previous,
                control_seq,
                &write.changes,
                &write.signatures,
                verify_signing_key,
            )?,
        };
        self.check_handover(&write.changes)?;
        let t = previous.map(|previous| transition(&previous.state, &next.state));
        hold(
            input.seal.is_some() == t.as_ref().is_some_and(|t| t.ca_changed),
            &law::CONTROL_EFFECTS_CLUSTER_CA,
        )?;
        let replacement = write.changes.effects.is_some();
        let (inventory, effects) =
            self.derive_effects(t.as_ref(), &next.state, replacement, &input)?;
        let leader = effects::leader_node(&next.state, &inventory, &effects)
            .expect("the effects leave the leader bound to a node");
        if self.scheduler.as_ref().is_some_and(|s| s.leader != leader) {
            return Err(Error::Denied);
        }
        let seal = match &mut input.seal {
            Some(seal) => Some(&mut **seal as &mut dyn FnMut(Slot, u64) -> _),
            None => None,
        };
        let changes = self.fill(effects, &input.nodes, seal)?;
        effects::check_commitment(&write.changes, changes.iter().map(accepted_hash))?;
        let epoch = u64::from(leadership_epoch(&next.state));
        let mut writer = self.open_block(epoch, now)?;
        writer.stage_control(next);
        let (author_kind, author, decision) = match t {
            None => (AuthorKind::Root, 0, Mutation::Create(write.into())),
            Some(_) => (
                AuthorKind::Node,
                leader,
                Mutation::Update {
                    entity: write.into(),
                    version: control_seq,
                },
            ),
        };
        let delta = writer.prepare_changes(std::iter::once(decision).chain(changes))?;
        writer.apply(
            EventHeader {
                author_kind,
                author,
                session: None,
                author_time: now,
                nonce: None,
                operation_id: APPLY_CONTROL,
            },
            None,
            delta,
        )?;
        writer.retain();
        Ok(())
    }

    /// Verify a proposed block before replaying any of its writes: the
    /// decision it opens with against the pinned cluster ID, the place and
    /// the epoch of that decision, the owner of each key record, each mint
    /// and the seal.
    pub fn authenticate(&self, tenant: &[u8; 32], b: &Block) -> Result<()> {
        let committed = self.control();
        if let Some(control) = committed {
            hold(
                control.cluster_id == *tenant,
                &law::CONTROL_WRITE_COMMITMENT,
            )?;
        }
        let mut next = None;
        for (i, e) in b.writes.iter().enumerate() {
            custody::check_key_event(
                b.block_seq.0,
                e.header.operation_id,
                e.mutations.iter().map(|m| &m.header),
            )?;
            if decides(i, e)? {
                let (control_seq, write) = decision(e)?;
                next = Some(match committed {
                    None => ::control::genesis_pinned(&write.changes, &write.signatures, tenant)?,
                    Some(previous) => ::control::accept(
                        previous,
                        control_seq,
                        &write.changes,
                        &write.signatures,
                        verify_signing_key,
                    )?,
                });
                self.check_handover(&write.changes)?;
                check_boundary(&write.changes, b.writes.len())?;
            }
            if e.mutations
                .iter()
                .any(|m| m.header.entity_type == CUSTODIAN_CONTRIBUTION)
            {
                let control = next.as_ref().or(committed).ok_or(Error::Denied)?;
                let following = b.writes.get(i + 1).ok_or(Error::Malformed)?;
                self.authenticate_mint(control, b.epoch, e, following)?;
            }
        }
        let control = next
            .as_ref()
            .or(committed)
            .ok_or(Error::Chain("missing control genesis"))?;
        hold(
            b.epoch == u64::from(leadership_epoch(&control.state)),
            &law::BLOCK_BLOCK_CONTROL_BOUNDARY,
        )?;
        if control.state.verification.value.write_trust == WriteTrust::VerifiedWrites
            && b.writes.iter().filter(|w| w.touches_core()).any(|e| {
                e.header.operation_id >> 16 != datamodel::operation_id::SYSTEM >> 16
                    && e.signature.is_none()
            })
        {
            return Err(Error::Denied);
        }
        verify_seal(
            control,
            b.epoch,
            &reference(b.block_seq.0, &b.seal),
            replaces_leader(b),
            &b.seal.signature,
        )
    }
}

impl WriteContext<'_> {
    /// Full replay of a decision: the state it results in, the effects that
    /// the same write must hold and the author of that write. `verify` is
    /// false for a restated history, which states decisions that nothing
    /// authorised: their laws hold and the control state still advances.
    pub(crate) fn replay_control(
        &mut self,
        index: usize,
        writes: &[WriteEvent],
        verify: bool,
    ) -> Result<()> {
        let event = &writes[index];
        if verify {
            custody::check_key_event(
                self.block_seq(),
                event.header.operation_id,
                event.mutations.iter().map(|m| &m.header),
            )?;
        }
        if !decides(index, event)? {
            return match self.engine.control() {
                None if index == 0 => Err(Error::Chain("missing control genesis")),
                _ => Ok(()),
            };
        }
        let (control_seq, write) = decision(event)?;
        check_boundary(&write.changes, writes.len())?;
        let next = match self.engine.control() {
            None => ::control::genesis(&write.changes, &write.signatures)?,
            Some(previous) if verify => ::control::accept(
                previous,
                control_seq,
                &write.changes,
                &write.signatures,
                verify_signing_key,
            )?,
            Some(previous) => {
                let candidate = ::control::prepare(previous, &write.changes)?;
                Verified {
                    cluster_id: previous.cluster_id,
                    control_seq: candidate.control_seq,
                    control_head: candidate.control_head,
                    state: candidate.state,
                    history: candidate.history,
                }
            }
        };
        if verify {
            self.replay_effects(&next, &write, event)?;
        }
        self.stage_control(next);
        Ok(())
    }

    fn replay_effects(
        &self,
        next: &Verified,
        write: &ControlWrite,
        event: &WriteEvent,
    ) -> Result<()> {
        let engine = &*self.engine;
        let previous = engine.control();
        let t = previous.map(|previous| transition(&previous.state, &next.state));
        let replacement = write.changes.effects.is_some();
        let inventory = engine.control_inventory(t.as_ref())?;
        let core = CoreEvent::from_full(event);
        let (nodes, material) =
            effects::supplied(&next.state, replacement, &inventory, &core.mutations[1..])?;
        let supplied = Supplied {
            nodes: &nodes,
            leader: material.as_ref(),
        };
        let expected =
            effects::derive(t.as_ref(), &next.state, replacement, &inventory, &supplied)?;
        effects::check(&expected, &core.mutations[1..])?;

        let h = &event.header;
        let author = match previous {
            None => Some((AuthorKind::Root, 0)),
            Some(_) => effects::leader_node(&next.state, &inventory, &expected)
                .map(|node| (AuthorKind::Node, node)),
        };
        permit(
            author == Some((h.author_kind, h.author))
                && h.session.is_none()
                && h.nonce.is_none()
                && event.signature.is_none(),
            &law::CONTROL_WRITE_APPLY_CONTROL,
        )?;

        let written = &event.mutations[1..];
        effects::check_commitment(&write.changes, written.iter().map(mutation_hash))?;

        // Only a reader of the full history can check the hidden parts. The
        // effects commitment covers them for a redacted reader of a leader
        // replacement.
        let mut admitted = Vec::new();
        for m in written {
            if (m.header.entity_type, m.header.kind) == (NODE, MutationKind::Create) {
                admitted.push(Node::decode(
                    m.body.payload.as_deref().ok_or(Error::Malformed)?,
                )?);
            }
        }
        let mut seal = |_: Slot, id: u64| {
            let stated = written
                .iter()
                .find(|m| (m.header.entity_type, m.header.entity_id) == (SECRET, id))
                .and_then(|m| m.body.payload.as_deref())
                .ok_or(Error::Law(&law::CONTROL_EFFECTS_COMPLETE))?;
            let sealed = Secret::decode(stated)?.redacted.sealed;
            sealed.ok_or(Error::Law(&law::CONTROL_EFFECTS_CLUSTER_CA))
        };
        let whole = engine.fill(expected, &admitted, Some(&mut seal))?;
        hold(
            whole
                .into_iter()
                .map(block::Mutation::from)
                .eq(written.iter().cloned()),
            &law::CONTROL_EFFECTS_COMPLETE,
        )
    }
}
