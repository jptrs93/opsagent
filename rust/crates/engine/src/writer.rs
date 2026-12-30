use crate::law;
use datamodel::views::ViewRecord;
use std::{collections::BTreeMap, io, mem};

use crate::{
    Change, Engine, Entity, EntityRecord, EntityView, Error, Mutation, Result, Version, View,
    delta::{Delta, Item},
    series::{self, reported},
    store::Group,
};
use datamodel::{
    block::{self, *},
    block_codec::{CORE_TAG, REPORTED_TAG, history_hash},
    control::WriteTrust,
    entities::core::{NonEmptyBytes, PositiveU32, PositiveU64},
    materialised::{Acceptance, Authorship, AuthorshipSession, WriteMetadata},
    storage::EntitySeriesFacts,
    views::core::NodeView,
};
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub struct Operation {
    pub signing_context_hint: Option<[u8; 32]>,
    pub header: EventHeader,
    pub changes: Vec<Change>,
    pub signature: Option<NonEmptyBytes>,
}

impl TryFrom<datamodel::protocols::ProposedWrite> for Operation {
    type Error = Error;

    fn try_from(write: datamodel::protocols::ProposedWrite) -> Result<Self> {
        let changes = write.mutations.into_iter().map(Change::try_from);
        Ok(Self {
            signing_context_hint: write.signing_context_hint,
            header: write.header.into(),
            changes: crate::body(changes.collect())?,
            signature: write.signature,
        })
    }
}

impl Operation {
    /// Reconstruct an incoming signed proposal before assigning IDs.
    pub fn proposal(&self) -> datamodel::block::WriteEvent {
        datamodel::block::WriteEvent {
            header: self.header.clone(),
            mutations: self.changes.iter().map(Into::into).collect(),
            signature: self.signature.clone(),
        }
    }

    pub fn custody_origin(&self) -> Option<[u8; 32]> {
        let first = self.changes.first()?.into();
        let second = self.changes.get(1).map(Into::into);
        Some(datamodel::signing::custody_origin(
            &self.header,
            &first,
            second.as_ref(),
        ))
    }
}

#[derive(Debug)]
pub struct Proposal {
    pub block_seq: PositiveU64,
    pub epoch: u64,
    pub time: i64,
    pub write_seq: u64,
    pub core: StreamHead,
    pub reported: StreamHead,
}

impl Proposal {
    pub fn seal_digest(&self, tenant: &[u8; 32]) -> [u8; 32] {
        datamodel::redacted::seal_digest(
            tenant,
            self.epoch,
            self.block_seq.0,
            self.write_seq,
            &datamodel::redacted::head_digest(&self.core),
            &datamodel::redacted::head_digest(&self.reported),
        )
    }
}

/// Prepared on the engine thread. Keep the MatDB batch local until the
/// shared log confirms the matching tenant block.
#[derive(Debug)]
pub(crate) struct Sealed {
    pub authorisation: crate::authorisation::History,
    pub block: Block,
    pub groups: BTreeMap<u32, Group>,
    /// The control state that the block results in, where it holds a decision.
    pub control: Option<::control::Verified>,
}

/// Synchronous path for tools and tests. The caller owns keys and the durable log.
/// Successful append means the whole block is recoverable.
pub trait BlockLog {
    fn sign(&mut self, proposal: &Proposal) -> io::Result<NonEmptyBytes>;
    fn append(&mut self, block: &Block) -> io::Result<()>;
}

#[derive(Debug, Default)]
pub(crate) struct PendingBlock {
    authorisation: crate::authorisation::History,
    pub epoch: u64,
    pub time: i64,
    writes: Vec<WriteEvent>,
    nonces: std::collections::BTreeSet<crate::verifier::admission::Marker>,
    versions: BTreeMap<(u32, u64, u32), Version<Location>>,
    next: BTreeMap<u32, u64>,
    /// Present exactly when the first write of the block is a control decision.
    pub(crate) control: Option<::control::Verified>,
}

/// Stable positions in the append-only batch. The write owns the only
/// copy of an accepted entity, including during a scheduling pass.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Location {
    write: usize,
    mutation: usize,
}

impl PendingBlock {
    fn body(&self, location: Location) -> &[u8] {
        self.writes[location.write].mutations[location.mutation]
            .body
            .payload
            .as_deref()
            .expect("live staged version")
    }

    pub(crate) fn genesis_control_only(&self) -> bool {
        self.writes.len() == 1
            && self.writes[0].header.operation_id == crate::control::APPLY_CONTROL
    }
}

/// Exclusive operation context. The engine owns the accepted batch between calls.
#[derive(Debug)]
pub struct WriteContext<'a> {
    pub(crate) engine: &'a mut Engine,
    /// Fresh WebAuthn challenge prefix issued to this live connection.
    pub(crate) passkey_prefix: Option<[u8; 16]>,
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
            authorisation: engine.authorisation.clone(),
            epoch,
            time: now,
            ..Default::default()
        });
        Self {
            engine,
            passkey_prefix: None,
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

    pub(crate) fn prepared_writes(&self) -> &[WriteEvent] {
        &self.pending.writes
    }

    /// The control state that governs the block being built.
    pub(crate) fn verified(&self) -> &::control::Verified {
        match &self.pending.control {
            Some(control) => control,
            None => self.engine.verified(),
        }
    }

    pub(crate) fn stage_control(&mut self, next: ::control::Verified) {
        self.pending.control = Some(next);
    }

    /// Resolve the connection that can speak for this principal in the staged state.
    pub fn participant_route(&self, id: u32) -> u64 {
        self.bound_node(id)
            .unwrap_or_else(|| crate::hosting::principal_route(id))
    }

    pub fn member_principal(&self, route: u64) -> Option<u32> {
        let state = &self.verified().state;
        if crate::hosting::standalone(route) {
            let principal = ::control::principal(state, route as u32)?;
            return (self.participant_route(principal.id) == route).then_some(principal.id);
        }
        let node = self
            .latest_view::<datamodel::entities::core::Node>(route)
            .ok()??
            .value?;
        crate::validation::node_principal(state, &node.unredacted())
    }

    // Replay stages no law index, so a node written in this block is read
    // from the block and the index answers for the others.
    pub(crate) fn bound_node(&self, principal: u32) -> Option<u64> {
        let nodes = (series::NODE, 0, 0)..=(series::NODE, u64::MAX, u32::MAX);
        let binds = |id: u64| {
            let slot = self.staged(series::NODE, id)?.value?;
            let node = NodeView::trusted_ref(self.pending.body(slot)).expect("staged node");
            (crate::validation::node_principal(&self.verified().state, &node.unredacted())
                == Some(principal))
            .then_some(id)
        };
        let mut written = self.pending.versions.range(nodes);
        written.find_map(|(&(_, id, _), _)| binds(id)).or_else(|| {
            let bound = self
                .engine
                .indexes()
                .laws
                .names
                .principal(&self.verified().state, principal);
            bound.filter(|&id| self.staged(series::NODE, id).is_none())
        })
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

    pub(crate) fn staged(&self, s: u32, id: u64) -> Option<&Version<Location>> {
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
        self.engine
            .indexes()
            .entities
            .ids(s)
            .chain(self.created_ids(s))
            .filter(move |&id| self.exists(s, id))
    }

    // During replay the reverse index only reflects committed blocks.
    pub(crate) fn created_ids(&self, s: u32) -> impl Iterator<Item = u64> + '_ {
        self.pending
            .versions
            .range((s, 0, 0)..=(s, u64::MAX, u32::MAX))
            .filter_map(|(&(_, id, version), _)| (version == 1).then_some(id))
    }

    fn staged_entity(&self, series: u32, slot: Location) -> Result<EntityView> {
        let body = self.pending.body(slot).to_vec();
        Ok(EntityView::trusted(series, body.into())?)
    }

    pub(crate) fn current_entity(&self, series: u32, id: u64) -> Result<Option<Entity>> {
        Ok(self.current_view(series, id)?.map(|v| v.to_entity()))
    }

    pub(crate) fn current_view(&self, series: u32, id: u64) -> Result<Option<EntityView>> {
        if let Some(v) = self.staged(series, id) {
            return v
                .value
                .map(|slot| self.staged_entity(series, slot))
                .transpose();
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

    fn staged_view<T: EntityRecord + ViewRecord>(
        &self,
        v: &Version<Location>,
    ) -> Result<Version<T::View>> {
        let value = v
            .value
            .map(|slot| T::trusted(self.pending.body(slot).to_vec().into()))
            .transpose()?;
        Ok(Version {
            metadata: v.metadata.clone(),
            value,
        })
    }

    fn typed<T: EntityRecord>(&self, v: &Version<Location>) -> Result<Version<T>> {
        let value = v
            .value
            .map(|slot| T::decode(self.pending.body(slot)))
            .transpose()?;
        Ok(Version {
            metadata: v.metadata.clone(),
            value,
        })
    }

    pub fn latest_view<T: EntityRecord + ViewRecord>(
        &self,
        id: u64,
    ) -> Result<Option<Version<T::View>>> {
        match self.staged(T::TYPE as u32, id) {
            Some(v) => self.staged_view::<T>(v).map(Some),
            None => self.engine.latest_view::<T>(id),
        }
    }

    pub fn version_view<T: EntityRecord + ViewRecord>(
        &self,
        id: u64,
        version: u32,
    ) -> Result<Option<Version<T::View>>> {
        match self.pending.versions.get(&(T::TYPE as u32, id, version)) {
            Some(v) => self.staged_view::<T>(v).map(Some),
            None => self.engine.version_view::<T>(id, version),
        }
    }

    pub fn latest<T: EntityRecord>(&self, id: u64) -> Result<Option<Version<T>>> {
        match self.staged(T::TYPE as u32, id) {
            Some(v) => self.typed(v).map(Some),
            None => self.engine.latest(id),
        }
    }

    pub fn version<T: EntityRecord>(&self, id: u64, version: u32) -> Result<Option<Version<T>>> {
        match self.pending.versions.get(&(T::TYPE as u32, id, version)) {
            Some(v) => self.typed(v).map(Some),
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
        changes: impl IntoIterator<Item = impl Into<Change>>,
    ) -> Result<Delta> {
        let mut delta = Delta::default();
        for change in changes {
            use MutationKind::*;
            let change = change.into();
            let h = change.header();
            let MutationHeader {
                kind,
                entity_type: series,
                entity_id: id,
                source_id,
                ..
            } = h;
            if kind == Clone && (source_id == 0 || !self.exists(series, source_id)) {
                return Err(Error::Missing {
                    series,
                    id: source_id,
                });
            }
            let value = match change {
                Change::Create(v) | Change::Update { entity: v, .. } => Some(v),
                Change::Clone { entity: v, .. } => Some(v),
                Change::Delete { .. } => None,
            };
            let first = !delta.last.contains_key(&(series, id));
            let item = self.push(&mut delta, h, value)?;
            if first && matches!(kind, Update | Delete) {
                let old = match self.staged(series, id) {
                    Some(v) => self.staged_entity(series, v.value.unwrap())?,
                    None => self.engine.previous(series, id)?,
                };
                item.before = Some(old);
            }
        }
        Ok(delta)
    }

    pub(crate) fn push<'b>(
        &self,
        delta: &'b mut Delta,
        header: MutationHeader,
        value: Option<EntityView>,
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
        self.apply_submitted(header, signature, None, delta)
    }

    pub(crate) fn apply_submitted(
        &mut self,
        header: EventHeader,
        signature: Option<NonEmptyBytes>,
        hint: Option<[u8; 32]>,
        delta: Delta,
    ) -> Result<Vec<MutationHeader>> {
        if signature.as_ref().is_some_and(|s| s.0.is_empty()) {
            return Err(Error::Law(&law::NON_EMPTY_BYTES_NOT_EMPTY));
        }
        let (next, previous) = self.next_authorisation(&delta);
        let context = if signature.is_some() {
            self.signing_context(&header, &delta, previous)?
        } else {
            None
        };
        if hint.is_some() && hint != context {
            return Err(Error::Stale);
        }
        self.check_write_signature(&header, signature.as_ref(), &delta, context)?;
        if header.requires_nonce() && header.nonce.is_none() {
            return Err(Error::Malformed);
        }
        let nonce = crate::verifier::admission::marker(&header);
        if let Some(k) = nonce {
            self.engine.replay.check(&k, self.time())?;
            if self.pending.nonces.contains(&k) {
                return Err(Error::Denied);
            }
        }
        self.check_seal_versions(&delta)?;
        self.accept_delta(&delta)?;
        self.pending.authorisation = next;
        self.pending.nonces.extend(nonce);
        let publications = self.changed_publications(&delta)?;
        let accepted = self.record_operation(header, signature, delta);
        self.refresh_publications(publications)?;
        Ok(accepted)
    }

    /// Record a write as a leader that checks nothing would, for a test of
    /// what a replica refuses.
    #[cfg(test)]
    pub(crate) fn apply_unchecked(
        &mut self,
        header: EventHeader,
        signature: Option<NonEmptyBytes>,
        delta: Delta,
    ) {
        self.engine.db.indexes.laws.stage_operation(&delta);
        self.engine.db.indexes.laws.accept_operation();
        self.abort_on_error = true;
        self.record_operation(header, signature, delta);
    }

    pub(crate) fn next_authorisation(
        &self,
        delta: &Delta,
    ) -> (crate::authorisation::History, Option<[u8; 32]>) {
        use crate::authorisation::{Change, relevant};
        let mut history = self.pending.authorisation.clone();
        let changes = delta
            .items
            .iter()
            .filter(|i| relevant(i.header.entity_type))
            .map(|i| {
                let h = &i.header;
                Change::new(
                    h.entity_type,
                    h.entity_id,
                    h.version,
                    i.value.as_ref().and_then(EntityView::core),
                )
            });
        let at = Acceptance {
            block_seq: self.seq,
            write_seq: self.last_write_seq() + 1,
            time: self.pending.time,
        };
        let cluster = self
            .pending
            .control
            .as_ref()
            .or(self.engine.control())
            .map_or([0; 32], |c| c.cluster_id);
        let previous = history.apply(&cluster, &at, changes);
        (history, previous)
    }

    pub(crate) fn replay_authorisation(&mut self, history: crate::authorisation::History) {
        self.pending.authorisation = history;
    }

    fn accept_delta(&mut self, delta: &Delta) -> Result<()> {
        crate::validation::paired_delta(delta)?;
        for item in &delta.items {
            crate::validation::validate_change(item)?;
            if item.header.entity_type == series::SYSTEM_CONFIG {
                crate::validation::discovery_change(item)?;
            }
        }
        let protect_admin = delta.affects(&[
            series::CLUSTER_GRANT,
            series::CLUSTER_GRANT_TEMPLATE,
            series::USER,
        ]) && crate::permissions::grants::has_admin(&self.view())?;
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

    // Keep the active event in the batch so every new instance is visible to
    // subsequent decisions, even before the scheduling pass is complete.
    pub(crate) fn begin_schedule(&mut self, header: EventHeader) {
        self.pending.writes.push(WriteEvent {
            header,
            signature: None,
            mutations: vec![],
        });
    }

    pub(crate) fn schedule_len(&self) -> usize {
        self.pending.writes.last().unwrap().mutations.len()
    }

    pub(crate) fn schedule_instance(&mut self, change: Mutation) -> Result<()> {
        let delta = self.prepare_changes([change])?;
        self.accept_delta(&delta)?;
        let publications = self.changed_publications(&delta)?;
        self.pending.next.extend(delta.next);
        for item in delta.items {
            self.record_item(item);
        }
        self.refresh_publications(publications)
    }

    pub(crate) fn finish_schedule(&mut self) {
        if self.schedule_len() == 0 {
            self.pending.writes.pop();
        }
    }

    fn record_item(&mut self, item: Item) {
        let mutation = block::Mutation {
            header: item.header,
            body: MutationBody {
                payload: item.value.as_ref().map(|v| v.as_bytes().to_vec()),
            },
        };
        let event = self.pending.writes.last_mut().unwrap();
        let index = event.mutations.len();
        event.mutations.push(mutation);
        self.index_mutation(index);
    }

    fn record_operation(
        &mut self,
        header: EventHeader,
        signature: Option<NonEmptyBytes>,
        delta: Delta,
    ) -> Vec<MutationHeader> {
        self.pending.next.extend(delta.next);
        let mut headers = Vec::with_capacity(delta.items.len());
        self.pending.writes.push(WriteEvent {
            header,
            mutations: Vec::with_capacity(delta.items.len()),
            signature,
        });
        for item in delta.items {
            headers.push(item.header.clone());
            self.record_item(item);
        }
        headers
    }

    fn last_write_seq(&self) -> u64 {
        self.engine.head().map_or(0, |b| b.seal.write_seq) + self.pending.writes.len() as u64
    }

    fn index_mutation(&mut self, index: usize) {
        let write = self.pending.writes.len() - 1;
        let event = &self.pending.writes[write];
        let m = &event.mutations[index];
        let h = &m.header;
        let metadata = metadata(
            &event.header,
            h.version,
            self.seq,
            self.last_write_seq(),
            self.pending.time,
        );
        let value = m.body.payload.as_ref().map(|_| Location {
            write,
            mutation: index,
        });
        self.pending.versions.insert(
            (h.entity_type, h.entity_id, h.version),
            Version { metadata, value },
        );
    }

    pub(crate) fn replay_event(&mut self, event: &WriteEvent, delta: Delta) {
        // Replay never stages live claims, even when verification fails.
        self.discard_on_drop = false;
        self.pending.next.extend(delta.next);
        self.pending.writes.push(event.clone());
        for i in 0..event.mutations.len() {
            self.index_mutation(i);
        }
    }

    fn head(&self, is_report: bool, groups: &BTreeMap<u32, Group>) -> StreamHead {
        let mut head = self.engine.stream(is_report);
        if !groups.keys().any(|&ty| reported(ty) == is_report) {
            return head;
        }
        let field = if is_report { REPORTED_TAG } else { CORE_TAG };
        head.hash = history_hash(
            &head.hash,
            field,
            self.seq,
            self.pending.time,
            self.last_write_seq(),
            &self.pending.writes,
        );
        let retained = self.engine.retained_root(is_report, groups);
        head.state_root = if is_report {
            retained
        } else {
            self.pending.authorisation.root(retained)
        };
        head
    }

    fn prepare(&mut self) -> Result<(Proposal, BTreeMap<u32, Group>)> {
        assert!(
            !self.pending.versions.is_empty(),
            "seal a block with writes"
        );
        let mut groups = BTreeMap::new();
        for event in &self.pending.writes {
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
                write_seq: self.last_write_seq(),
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
        let trusted =
            self.verified().state.verification.value.write_trust == WriteTrust::TrustedLeader;
        let signature = if trusted && !crate::control::replaces(&self.pending.writes) {
            Vec::new()
        } else {
            sign(&proposal)?.0
        };
        let block = Block {
            block_seq: proposal.block_seq,
            epoch: proposal.epoch,
            time: proposal.time,
            writes: mem::take(&mut self.pending.writes),
            seal: BlockSeal {
                write_seq: proposal.write_seq,
                core: proposal.core,
                reported: proposal.reported,
                signature,
            },
        };
        Ok(Sealed {
            authorisation: mem::take(&mut self.pending.authorisation),
            block,
            groups,
            control: self.pending.control.take(),
        })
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
        let Sealed {
            authorisation,
            block,
            groups,
            control,
        } = self.seal(|p| log.sign(p))?;
        crate::control::verify_seal(
            control.as_ref().unwrap_or_else(|| self.engine.verified()),
            block.epoch,
            &crate::control::reference(block.block_seq.0, &block.seal),
            crate::control::replaces_leader(&block),
            &block.seal.signature,
        )?;
        check(&block)?;
        self.engine.recovery_required = true;
        log.append(&block)?;
        self.engine
            .publish(&block, groups, control, authorisation)?;
        self.submitted();
        Ok(block)
    }

    pub(crate) fn finish_restated(mut self) -> Result<Block> {
        let Sealed {
            authorisation,
            block,
            groups,
            control,
        } = self.seal(|_| {
            Err(io::Error::other(
                "a restated history trusts its leader and replaces none",
            ))
        })?;
        self.engine
            .publish(&block, groups, control, authorisation)?;
        self.engine.scheduler = None;
        Ok(block)
    }

    pub(crate) fn finish_replay(mut self, block: &Block, apply: bool) -> Result<()> {
        let (proposal, groups) = self.prepare()?;
        if proposal.write_seq != block.seal.write_seq
            || proposal.core != block.seal.core
            || proposal.reported != block.seal.reported
        {
            return Err(Error::Chain("block does not reproduce its stream heads"));
        }
        if apply {
            self.engine.publish(
                block,
                groups,
                self.pending.control.take(),
                mem::take(&mut self.pending.authorisation),
            )?;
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

impl Engine {
    /// Test fixtures may sign the initial administrator admission in the
    /// founding block, before its authorisation history is published.
    #[cfg(any(test, feature = "runtime-fixtures"))]
    pub fn pending_authorisation_head(
        &self,
        scope: u64,
    ) -> datamodel::protocols::AuthorisationHead {
        self.pending.as_ref().map_or_else(
            || self.authorisation_head(scope),
            |p| p.authorisation.head(scope),
        )
    }

    pub(crate) fn retained_root(&self, is_report: bool, groups: &BTreeMap<u32, Group>) -> [u8; 32] {
        let mut hash = Sha256::new();
        for spec in series::series()
            .into_iter()
            .filter(|s| reported(s.id) == is_report)
        {
            let stored;
            let facts = match groups.get(&spec.id) {
                Some(group) => &group.facts,
                None => {
                    stored = self.series_facts(spec.id);
                    &stored
                }
            };
            if let Some(digest) = series_hash(facts) {
                hash.update(spec.id.to_be_bytes());
                hash.update(digest);
            }
        }
        hash.finalize().into()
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
    let singleton = match s {
        series::SYSTEM_CONFIG => Some(&law::SYSTEM_CONFIG_SINGLETON),
        series::CONTROL_WRITE => Some(&law::CONTROL_WRITE_SINGLETON),
        _ => None,
    };
    if let Some(law) = singleton
        && matches!(kind, MutationKind::Create | MutationKind::Clone)
    {
        crate::hold(id == 1 && current.is_none(), law)?;
    }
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
