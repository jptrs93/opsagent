use crate::law;
use std::{collections::BTreeMap, io, mem};

use crate::{
    Engine, Entity, EntityRecord, Error, Mutation, Result, Version, View,
    delta::{Delta, Item},
    series::{self, reported},
    store::Group,
};
use datamodel::{
    block::{self, *},
    block_codec::{CORE_FIELD, REPORTED_FIELD, stream_hash},
    entities::core::{ControlRecord, NonEmptyBytes, PositiveU32, PositiveU64, WriteTrust},
    materialised::{Acceptance, Authorship, AuthorshipSession, WriteMetadata},
    storage::EntitySeriesFacts,
};
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub struct Operation {
    pub header: EventHeader,
    pub changes: Vec<Mutation>,
    pub signature: Option<NonEmptyBytes>,
}

impl Operation {
    /// Reconstruct an incoming signed proposal before assigning IDs.
    pub fn proposal(&self) -> datamodel::block::WriteEvent {
        datamodel::block::WriteEvent {
            header: self.header.clone(),
            mutations: self.changes.iter().cloned().map(Into::into).collect(),
            signature: self.signature.clone(),
        }
    }

    pub fn custody_origin(&self) -> Option<[u8; 32]> {
        let first = self.changes.first()?.clone().into();
        Some(datamodel::signing::custody_origin(&self.header, &first))
    }
}

#[derive(Debug)]
pub struct Proposal {
    pub block_seq: PositiveU64,
    pub epoch: u64,
    pub time: i64,
    pub core: StreamHead,
    pub reported: StreamHead,
}

impl Proposal {
    pub fn seal_digest(&self, tenant: &[u8; 32]) -> [u8; 32] {
        datamodel::redacted::seal_digest(
            tenant,
            self.epoch,
            self.block_seq.0,
            &self.core,
            &datamodel::redacted::head_digest(&self.reported),
        )
    }
}

/// Prepared on the engine thread. Keep the MatDB batch local until the
/// shared log confirms the matching tenant block.
#[derive(Debug)]
pub(crate) struct Sealed {
    pub block: Block,
    pub groups: BTreeMap<u32, Group>,
}

/// Synchronous path for tools and tests. The caller owns keys and the durable log.
/// Successful append means the whole block is recoverable.
pub trait BlockLog {
    fn sign(&mut self, proposal: &Proposal) -> io::Result<NonEmptyBytes>;
    fn append(&mut self, block: &Block) -> io::Result<()>;
}

#[derive(Debug, Default)]
pub(crate) struct PendingBlock {
    pub epoch: u64,
    pub time: i64,
    core: Vec<WriteEvent>,
    nonces: std::collections::BTreeSet<crate::verifier::admission::Marker>,
    reported: Vec<WriteEvent>,
    versions: BTreeMap<(u32, u64, u32), Version<Entity>>,
    next: BTreeMap<u32, u64>,
}

impl PendingBlock {
    pub(crate) fn genesis_control_only(&self) -> bool {
        self.reported.is_empty()
            && self.core.len() == 1
            && self.core[0].header.operation_id == crate::control::APPLY_CONTROL
    }
}

/// Exclusive operation context. The engine owns the accepted batch between calls.
#[derive(Debug)]
pub struct WriteContext<'a> {
    pub(crate) engine: &'a mut Engine,
    /// Local WebAuthn pins for this submission only, never supplied by the client.
    pub(crate) user_key_policy: Option<crate::verifier::AuthorityPolicy>,
    pub(crate) seq: u64,
    pub(crate) epoch: u64,
    pub(crate) now: i64,
    pending: PendingBlock,
    discard_on_drop: bool,
    pub(crate) abort_on_error: bool,
}

impl<'a> WriteContext<'a> {
    pub(crate) fn new(engine: &'a mut Engine, epoch: u64, now: i64) -> Self {
        let seq = engine.head().map_or(1, |b| b.block_seq.0 + 1);
        let pending = engine.pending.take().unwrap_or_else(|| PendingBlock {
            epoch,
            time: now,
            ..Default::default()
        });
        Self {
            engine,
            user_key_policy: None,
            seq,
            epoch: pending.epoch,
            now,
            pending,
            discard_on_drop: true,
            abort_on_error: false,
        }
    }

    pub(crate) fn retain(mut self) {
        if !self.is_empty() {
            self.engine.pending = Some(mem::take(&mut self.pending));
        }
        self.discard_on_drop = false;
    }

    pub fn block_seq(&self) -> u64 {
        self.seq
    }
    pub fn time(&self) -> i64 {
        self.pending.time
    }

    pub(crate) fn prepared_core(&self) -> &[WriteEvent] {
        &self.pending.core
    }

    pub fn is_empty(&self) -> bool {
        self.pending.versions.is_empty()
    }

    pub fn view(&self) -> View<'_> {
        static EMPTY: std::sync::LazyLock<Delta> = std::sync::LazyLock::new(Delta::default);
        View {
            open: self,
            operation: &EMPTY,
        }
    }

    pub(crate) fn staged(&self, s: u32, id: u64) -> Option<&Version<Entity>> {
        self.pending
            .versions
            .range((s, id, 0)..=(s, id, u32::MAX))
            .next_back()
            .map(|(_, v)| v)
    }

    pub(crate) fn space_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.live_ids(series::SPACE)
    }

    pub(crate) fn live_ids(&self, s: u32) -> impl Iterator<Item = u64> + '_ {
        let spaces = self.engine.indexes().entities.ids(s);
        let created = self
            .pending
            .versions
            .range((s, 0, 0)..=(s, u64::MAX, u32::MAX))
            .filter_map(|(&(_, id, version), _)| (version == 1).then_some(id));
        spaces.chain(created).filter(move |&id| self.exists(s, id))
    }

    pub(crate) fn current_entity(&self, series: u32, id: u64) -> Result<Option<Entity>> {
        if let Some(v) = self.staged(series, id) {
            return Ok(v.value.clone());
        }
        if !self.engine.indexes().entities.live(series, id) {
            return Ok(None);
        }
        self.engine.previous(series, id).map(Some)
    }

    pub fn exists(&self, s: u32, id: u64) -> bool {
        match self.staged(s, id) {
            Some(v) => v.value.is_some(),
            None => self.engine.indexes().entities.live(s, id),
        }
    }

    pub fn latest<T: EntityRecord>(&self, id: u64) -> Result<Option<Version<T>>> {
        match self.staged(T::TYPE as u32, id) {
            Some(v) => Ok(Some(typed(v))),
            None => self.engine.latest(id),
        }
    }

    pub fn version<T: EntityRecord>(&self, id: u64, version: u32) -> Result<Option<Version<T>>> {
        match self.pending.versions.get(&(T::TYPE as u32, id, version)) {
            Some(v) => Ok(Some(typed(v))),
            None => self.engine.version(id, version),
        }
    }

    pub fn next_id(&self, series: u32) -> u64 {
        self.pending.next.get(&series).copied().unwrap_or_else(|| {
            self.engine
                .series_facts(series)
                .next_entity_id
                .map_or(first_id(series), |n| n.0)
        })
    }

    pub(crate) fn view_of<'b>(&'b self, delta: &'b Delta) -> View<'b> {
        View {
            open: self,
            operation: delta,
        }
    }

    /// Resolve a typed batch. Each handler decides which IDs to assign
    /// and whether multiple versions of a subject are permitted.
    pub(crate) fn prepare_changes(
        &self,
        changes: impl IntoIterator<Item = Mutation>,
    ) -> Result<Delta> {
        let mut delta = Delta::default();
        for change in changes {
            use MutationKind::*;
            let (kind, series, id, version, source_id, value) = match change {
                Mutation::Create(v) => (Create, v.series(), v.id(), 1, 0, Some(v)),
                Mutation::Update { entity: v, version } => {
                    (Update, v.series(), v.id(), version, 0, Some(v))
                }
                Mutation::Delete {
                    entity_type,
                    id,
                    version,
                } => (Delete, entity_type as u32, id, version, 0, None),
                Mutation::Clone {
                    entity: v,
                    source_id,
                } => (Clone, v.series(), v.id(), 1, source_id, Some(v)),
            };
            if kind == Clone && (source_id == 0 || !self.exists(series, source_id)) {
                return Err(Error::Missing {
                    series,
                    id: source_id,
                });
            }
            let h = MutationHeader {
                kind,
                entity_type: series,
                entity_id: id,
                version,
                source_id,
            };
            let first = !delta.last.contains_key(&(series, id));
            let item = self.push(&mut delta, h, value)?;
            if first && matches!(kind, Update | Delete) {
                item.before = Some(match self.staged(series, id) {
                    Some(v) => v.value.clone().unwrap(),
                    None => self.engine.previous(series, id)?,
                });
            }
        }
        Ok(delta)
    }

    pub(crate) fn push<'b>(
        &self,
        delta: &'b mut Delta,
        header: MutationHeader,
        value: Option<Entity>,
    ) -> Result<&'b mut Item> {
        let MutationHeader {
            entity_type: s,
            entity_id: id,
            ..
        } = header;
        let key = (s, id);
        let staged = self.staged(s, id);
        let earlier = delta.last.get(&key).map(|&pos| &delta.items[pos]);
        let current = earlier
            .map(|v| v.header.version)
            .or_else(|| staged.map(|v| v.metadata.authorship.version.0))
            .or_else(|| self.engine.indexes().entities.versions.get(&key).copied());
        let live = earlier.map_or_else(|| self.exists(s, id), |v| v.value.is_some());
        check_version(&header, current, live)?;
        if current.is_none() {
            let next = delta.next.entry(s).or_insert_with(|| self.next_id(s));
            *next = (*next).max(id + 1);
        }
        delta.last.insert(key, delta.items.len());
        delta.items.push(Item {
            header,
            before: None,
            value,
        });
        Ok(delta.items.last_mut().unwrap())
    }

    /// Validate and record the entire proposal. The operation that prepared
    /// it decides which operators to call once this returns successfully.
    pub(crate) fn apply(
        &mut self,
        header: EventHeader,
        signature: Option<NonEmptyBytes>,
        delta: Delta,
    ) -> Result<Vec<MutationHeader>> {
        if signature.as_ref().is_some_and(|s| s.0.is_empty()) {
            return Err(Error::Law(&law::NON_EMPTY_BYTES_NOT_EMPTY));
        }
        self.check_session_signature(&header, signature.as_ref(), &delta)?;
        let nonce =
            crate::verifier::admission::marker(&header, signature.as_ref().map(|s| s.0.as_slice()));
        if let Some(k) = nonce {
            self.engine
                .replay
                .check(&k, header.author_time, self.time())?;
            if self.pending.nonces.contains(&k) {
                return Err(Error::Denied);
            }
        }
        self.accept_delta(&delta)?;
        self.pending.nonces.extend(nonce);
        let publications = self.changed_publications(&delta)?;
        let accepted = self.record_operation(header, signature, delta);
        self.refresh_publications(publications)?;
        Ok(accepted)
    }

    /// The link endpoint has already verified the deferred issuer signature.
    /// Permanent key uniqueness takes the place of the short nonce window.
    pub(crate) fn record_copy_key(
        &mut self,
        header: EventHeader,
        signature: NonEmptyBytes,
        key: &datamodel::authority::CopyKey,
    ) -> Result<u64> {
        use datamodel::authority::CopyKey;
        let id = self.next_id(match key {
            CopyKey::Invite(_) => series::USER_INVITE_KEY,
            CopyKey::Node(_) => series::NODE_INVITE_KEY,
            CopyKey::Recovery(_) => series::USER_RECOVERY_KEY,
        });
        let delta = self.prepare_changes([Mutation::Create(key.assigned(id))])?;
        self.accept_delta(&delta)?;
        self.record_operation(header, Some(signature), delta);
        Ok(id)
    }

    fn accept_delta(&mut self, delta: &Delta) -> Result<()> {
        for item in &delta.items {
            crate::validation::validate_change(item)?;
        }
        let protect_admin = delta.affects(&[series::GRANT, series::GRANT_TEMPLATE])
            && crate::permissions::grants::has_admin(&self.view())?;
        self.engine.db.indexes.laws.stage_operation(delta);
        if let Err(error) =
            crate::validation::validate_proposal(&self.view_of(delta), protect_admin)
        {
            self.engine.db.indexes.laws.discard_operation();
            return Err(error);
        }
        self.engine.db.indexes.laws.accept_operation();
        // A subsequent failure in this call is a failed consequence. The
        // original operation has already been accepted into the pending block.
        self.abort_on_error = true;
        Ok(())
    }

    // Apply each decision to the open view immediately. All decisions in
    // this pass share a single primary event and hence a write sequence.
    pub(crate) fn schedule_instance(
        &mut self,
        event: &mut WriteEvent,
        change: Mutation,
    ) -> Result<()> {
        let delta = self.prepare_changes([change])?;
        self.accept_delta(&delta)?;
        self.pending.next.extend(delta.next);
        for item in delta.items {
            event.mutations.push(self.record_item(&event.header, item));
        }
        Ok(())
    }

    pub(crate) fn finish_schedule(&mut self, event: WriteEvent) {
        if !event.mutations.is_empty() {
            self.pending.core.push(event);
        }
    }

    fn record_item(&mut self, event: &EventHeader, item: Item) -> block::Mutation {
        let body = MutationBody {
            payload: item.value.as_ref().map(Entity::encoded),
        };
        self.record(event, &item.header, item.value);
        block::Mutation {
            header: item.header,
            body,
        }
    }

    fn record_operation(
        &mut self,
        header: EventHeader,
        signature: Option<NonEmptyBytes>,
        delta: Delta,
    ) -> Vec<MutationHeader> {
        self.pending.next.extend(delta.next);
        let mut headers = Vec::with_capacity(delta.items.len());
        let mut core = vec![];
        let mut reports = vec![];
        for item in delta.items {
            let stream = if reported(item.header.entity_type) {
                &mut reports
            } else {
                &mut core
            };
            headers.push(item.header.clone());
            stream.push(self.record_item(&header, item));
        }
        for (stream, mutations) in [
            (&mut self.pending.core, core),
            (&mut self.pending.reported, reports),
        ] {
            if !mutations.is_empty() {
                stream.push(WriteEvent {
                    header: header.clone(),
                    mutations,
                    signature: signature.clone(),
                });
            }
        }
        headers
    }

    fn record(&mut self, event: &EventHeader, h: &MutationHeader, value: Option<Entity>) {
        let s = h.entity_type;
        let r = reported(s);
        let count = if r {
            self.pending.reported.len()
        } else {
            self.pending.core.len()
        };
        let seq = self.engine.stream(r).write_seq + count as u64 + 1;
        let metadata = metadata(event, h.version, self.seq, seq, self.pending.time);
        self.pending
            .versions
            .insert((s, h.entity_id, h.version), Version { metadata, value });
    }

    pub(crate) fn replay_event(&mut self, event: &WriteEvent, reported: bool, delta: Delta) {
        // Replay never stages live claims, even when verification fails.
        self.discard_on_drop = false;
        self.pending.next.extend(delta.next);
        for item in delta.items {
            self.record(&event.header, &item.header, item.value);
        }
        let stream = if reported {
            &mut self.pending.reported
        } else {
            &mut self.pending.core
        };
        stream.push(event.clone());
    }

    fn head(&self, is_report: bool, groups: &BTreeMap<u32, Group>) -> StreamHead {
        let mut head = self.engine.stream(is_report);
        let (field, events) = if is_report {
            (REPORTED_FIELD, &self.pending.reported)
        } else {
            (CORE_FIELD, &self.pending.core)
        };
        if events.is_empty() {
            return head;
        }
        head.write_seq += events.len() as u64;
        head.hash = stream_hash(&head.hash, field, self.seq, self.pending.time, events);
        let mut hash = Sha256::new();
        for spec in series::series()
            .into_iter()
            .filter(|s| reported(s.id) == is_report)
        {
            let stored;
            let facts = match groups.get(&spec.id) {
                Some(group) => &group.facts,
                None => {
                    stored = self.engine.series_facts(spec.id);
                    &stored
                }
            };
            if let Some(digest) = series_hash(facts) {
                hash.update(spec.id.to_be_bytes());
                hash.update(digest);
            }
        }
        head.state_root = hash.finalize().into();
        head
    }

    fn prepare(&mut self) -> Result<(Proposal, BTreeMap<u32, Group>)> {
        assert!(
            !self.pending.versions.is_empty(),
            "seal a block with writes"
        );
        let mut groups = BTreeMap::new();
        for event in self.pending.core.iter().chain(&self.pending.reported) {
            for mutation in &event.mutations {
                let h = &mutation.header;
                let s = h.entity_type;
                let version = &self.pending.versions[&(s, h.entity_id, h.version)];
                let group = groups
                    .entry(s)
                    .or_insert_with(|| Group::new(self.engine.series_facts(s)));
                group.add(
                    h.entity_id,
                    &version.metadata,
                    mutation.body.payload.as_deref(),
                );
            }
        }
        Ok((
            Proposal {
                block_seq: PositiveU64(self.seq),
                epoch: self.epoch,
                time: self.pending.time,
                core: self.head(false, &groups),
                reported: self.head(true, &groups),
            },
            groups,
        ))
    }

    pub(crate) fn seal(
        &mut self,
        sign: impl FnOnce(&Proposal) -> io::Result<NonEmptyBytes>,
    ) -> Result<Sealed> {
        let (proposal, groups) = self.prepare()?;
        let signature = if self
            .view()
            .latest::<ControlRecord>(self.epoch)?
            .is_some_and(|c| c.statement.policy.write_trust == WriteTrust::TrustedPrimary)
        {
            Vec::new()
        } else {
            sign(&proposal)?.0
        };
        let block = Block {
            block_seq: proposal.block_seq,
            epoch: proposal.epoch,
            time: proposal.time,
            core: take_stream(&mut self.pending.core),
            reported: take_stream(&mut self.pending.reported),
            seal: BlockSeal {
                core: proposal.core,
                reported: proposal.reported,
                signature,
            },
        };
        Ok(Sealed { block, groups })
    }

    pub(crate) fn submitted(mut self) {
        self.discard_on_drop = false;
    }

    pub(crate) fn commit(self, log: &mut impl BlockLog) -> Result<Block> {
        self.commit_checked(log, |_| Ok(()))
    }

    pub(crate) fn commit_checked(
        mut self,
        log: &mut impl BlockLog,
        check: impl FnOnce(&Block) -> Result<()>,
    ) -> Result<Block> {
        let Sealed { block, groups } = self.seal(|p| log.sign(p))?;
        if let Some(c) = self.view().latest::<ControlRecord>(block.epoch)? {
            let tenant = self.view().require::<ControlRecord>(1)?.statement.digest();
            let reference = crate::control::reference(block.epoch, block.block_seq, &block.seal);
            crate::control::verify_seal(&c.statement, &tenant, &reference, &block.seal.signature)?;
        }
        check(&block)?;
        self.engine.recovery_required = true;
        log.append(&block)?;
        self.engine.publish(&block, groups)?;
        self.submitted();
        Ok(block)
    }

    pub(crate) fn finish_restated(mut self) -> Result<Block> {
        let Sealed { block, groups } = self.seal(|_| {
            Err(io::Error::other(
                "a restated history takes the trusted-primary policy",
            ))
        })?;
        self.engine.publish(&block, groups)?;
        self.engine.scheduler = None;
        Ok(block)
    }

    pub(crate) fn finish_replay(mut self, block: &Block, apply: bool) -> Result<()> {
        let (proposal, groups) = self.prepare()?;
        if proposal.core != block.seal.core || proposal.reported != block.seal.reported {
            return Err(Error::Chain("block does not reproduce its stream heads"));
        }
        if apply {
            self.engine.publish(block, groups)?;
            // A new live writer must adopt the recovered head after catch-up.
            self.engine.scheduler = None;
        }
        Ok(())
    }
}

impl Drop for WriteContext<'_> {
    fn drop(&mut self) {
        // A successful commit already cleared staging inside MatDB's callback.
        if self.discard_on_drop && (!self.is_empty() || self.abort_on_error) {
            self.engine.discard_staging(self.now);
        }
    }
}

fn typed<T: EntityRecord>(v: &Version<Entity>) -> Version<T> {
    Version {
        metadata: v.metadata.clone(),
        value: v.value.as_ref().map(|v| T::borrow(v).clone()),
    }
}

fn take_stream(events: &mut Vec<WriteEvent>) -> Option<StreamBlock> {
    (!events.is_empty()).then(|| StreamBlock {
        events: mem::take(events),
    })
}

fn metadata(
    header: &EventHeader,
    version: u32,
    block_seq: u64,
    write_seq: u64,
    time: i64,
) -> WriteMetadata {
    let session = header.session.as_ref().map(|session| match *session {
        EventHeaderSession::UserSessionId(id) => AuthorshipSession::UserSessionId(id),
        EventHeaderSession::AgentSessionId(id) => AuthorshipSession::AgentSessionId(id),
        EventHeaderSession::InstanceSessionId(id) => AuthorshipSession::InstanceSessionId(id),
    });
    WriteMetadata {
        acceptance: Acceptance {
            block_seq,
            write_seq,
            time,
        },
        authorship: Authorship {
            author_kind: header.author_kind,
            author: header.author,
            session,
            version: PositiveU32(version),
            time: header.author_time,
        },
    }
}

/// The set sum covers retained versions. Allocation and retention facts
/// survive the last row. Omit only a series with no information at all.
fn series_hash(facts: &EntitySeriesFacts) -> Option<[u8; 32]> {
    let next = facts.next_entity_id.map_or(0, |n| n.0);
    let counts = &facts.pruned;
    if facts.group_hash.is_none() && next == 0 && counts.entities == 0 && counts.versions == 0 {
        return None;
    }
    let mut hash = Sha256::new();
    // The optional sum adds exactly 32 bytes, so a present zero sum and
    // an empty group have different encodings. Allocated IDs start at 1.
    if let Some(sum) = &facts.group_hash {
        hash.update(&sum.0);
    }
    hash.update(next.to_be_bytes());
    hash.update(counts.entities.to_be_bytes());
    hash.update(counts.versions.to_be_bytes());
    Some(hash.finalize().into())
}

pub(crate) fn first_id(series: u32) -> u64 {
    // The proxy on every node uses deployment and instance ID 1.
    match series {
        series::DEPLOYMENT | series::INSTANCE => 2,
        _ => 1,
    }
}

/// Common lifecycle for authored writes, full replay and redacted replay.
pub(crate) fn check_version(
    header: &MutationHeader,
    current: Option<u32>,
    live: bool,
) -> Result<()> {
    let MutationHeader {
        entity_type: s,
        entity_id: id,
        version,
        kind,
        ..
    } = *header;
    let valid = match kind {
        MutationKind::Create | MutationKind::Clone => current.is_none() && version == 1,
        MutationKind::Update | MutationKind::Delete => {
            current.and_then(|n| n.checked_add(1)) == Some(version) && live
        }
    };
    if !valid {
        return Err(Error::Version {
            series: s,
            id,
            current,
            proposed: version,
        });
    }
    if current.is_none() {
        if id == 0 && s != series::SPACE
            || id == 1 && matches!(s, series::INSTANCE | series::DEPLOYMENT)
        {
            return Err(Error::Form(crate::Form::Header));
        }
        id.checked_add(1)
            .ok_or(Error::Exhausted("ID space exhausted"))?;
    }
    Ok(())
}
