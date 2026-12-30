//! State laws for redacted core history. The subscriber supplies the
//! history in order. Replay checks every decision of the control sequence
//! and its effects. Authenticated replay also pins the cluster ID and checks
//! the authority of signed operations. It never reruns the scheduler.
use crate::Form;
use crate::{
    EntityView, Error, Result, deployments, operations::system, references, series::*, validation,
};
use datamodel::{
    block::{MutationKind, StreamHead},
    control::{BlockReference, WriteTrust},
    entities::core::*,
    operation_id::{client, cluster},
    operations::{CoreRecord, CoreView},
    views::{core::*, unredacted as visible},
    wire::{CoreEvent, CoreMutation, CoreStreamFrame},
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

mod access;
pub(crate) mod admission;
mod agent;
mod authority;
pub(crate) use authority::recovery_user;
mod chain;
mod change;
pub(crate) mod proof;
mod submit;
pub use proof::AuthorityPolicy;
mod operation;
mod origin;
mod proposal;
mod sessions;

type Key = (u32, u64);

/// A holder can compare its own report with the commitment in redacted history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InventoryPosition {
    pub id: u64,
    pub version: u32,
    pub commitment: Option<[u8; 32]>,
}

#[derive(Debug)]
struct Row {
    version: u32,
    accepted_at: i64,
    // Tombstones retain the last version.
    value: Option<CoreView>,
    // Preserve CoreMutation.commitments in order for comparisons across versions.
    parts: Vec<[u8; 32]>,
    references: BTreeSet<Key>,
    claims: Vec<proposal::Claim>,
    // Capture these from the pinned version at instance creation. Its
    // deployment may later change accounts, move or be deleted.
    account: Option<Key>,
    assignment: Option<visible::DeploymentView>,
}

#[derive(Debug)]
struct SecretVersion {
    parts: [[u8; 32]; 3],
    space: Option<SpaceNumber>,
    internal: bool,
}

#[derive(Debug, Default)]
pub struct CoreVerifier {
    pub(crate) authorisation: crate::authorisation::History,
    through: u64,
    write_seq: u64,
    replay: admission::ReplayWindow,
    policy: Option<AuthorityPolicy>,
    control: Option<::control::Verified>,
    epoch: u64,
    anchor: Option<BlockReference>,
    last_write_time: i64,
    head: Option<StreamHead>,
    rows: BTreeMap<Key, Row>,
    // Pinned workloads and reveals can refer to older secret versions.
    secret_parts: BTreeMap<(u64, u32), SecretVersion>,
    source_definitions: BTreeMap<(u64, u32), SourceView>,
    system_source_credentials: BTreeSet<(u64, u32)>,
    deployment_secrets: BTreeMap<(u64, u32), BTreeSet<(u64, u32)>>,
    incoming: BTreeSet<(Key, Key)>,
    claims: BTreeSet<(proposal::Claim, Key)>,
}

type Undo = Vec<(Key, Option<Row>)>;

impl crate::authorisation::History {
    /// Stage one event, returning the histories it depended on before it
    /// advanced them. The caller publishes this history only after the frame passes.
    pub(crate) fn apply_event(
        &mut self,
        cluster: &[u8; 32],
        block_seq: u64,
        time: i64,
        event: &CoreEvent,
    ) -> Result<Option<[u8; 32]>> {
        use crate::authorisation::{Change, relevant};
        let changes = event
            .mutations
            .iter()
            .filter(|m| relevant(m.header.entity_type))
            .map(|m| {
                let h = &m.header;
                Ok(Change::new(
                    h.entity_type,
                    h.entity_id,
                    h.version,
                    value(m)?,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        let at = datamodel::materialised::Acceptance {
            block_seq,
            write_seq: event.write_seq,
            time,
        };
        Ok(self.apply(cluster, &at, changes))
    }
}

impl CoreVerifier {
    /// A write sees earlier writes in the block. All its new records are
    /// visible together for reference and uniqueness checks. On failure
    /// restore only the rows touched since the start of the frame.
    pub fn apply(&mut self, frame: &CoreStreamFrame) -> Result<()> {
        let next = self.verify_frame(frame)?;
        let proofs = self.fresh_proofs(frame)?;
        let mut undo = vec![];
        let history = match self.apply_events(frame, &mut undo, false, next.as_ref()) {
            Ok(history) => history,
            Err(error) => {
                for (key, old) in undo.into_iter().rev() {
                    self.replace(key, old);
                }
                return Err(error);
            }
        };
        if !frame.events.is_empty() {
            self.last_write_time = frame.time;
            self.replay.advance(frame.time, proofs);
        }
        self.authorisation = history;
        self.finish_frame(frame);
        // Record only accepted frames, after the last fallible check.
        for m in frame.events.iter().flat_map(|e| &e.mutations) {
            if m.header.entity_type == SECRET
                && let [_, key, value, wrap] = m.commitments.as_slice()
            {
                let secret = stated::<Secret>(m).expect("validated secret");
                self.secret_parts.insert(
                    (m.header.entity_id, m.header.version),
                    SecretVersion {
                        parts: [*key, *value, *wrap],
                        space: secret.space_id(),
                        internal: secret
                            .purpose()
                            .is_some_and(SystemSecretPurpose::is_internal),
                    },
                );
            }
            if m.header.entity_type == DEPLOYMENT && m.unredacted.is_some() {
                let deployment = stated::<Deployment>(m).expect("validated deployment");
                let pins = deployment
                    .dependencies()
                    .secrets()
                    .map(|s| (s.secret_id(), s.version().0))
                    .collect();
                self.deployment_secrets
                    .insert((m.header.entity_id, m.header.version), pins);
            }
        }
        if next.is_some() {
            self.control = next;
        }
        self.through = frame.block_seq;
        self.write_seq = frame.write_seq;
        self.head = Some(frame.core_head.clone());
        Ok(())
    }

    pub fn control(&self) -> Option<&::control::Verified> {
        self.control.as_ref()
    }

    fn in_force<'a>(&'a self, next: Option<&'a ::control::Verified>) -> &'a ::control::Verified {
        next.or(self.control.as_ref())
            .expect("a verified frame has a control state")
    }

    fn apply_events(
        &mut self,
        frame: &CoreStreamFrame,
        undo: &mut Undo,
        admission: bool,
        next: Option<&::control::Verified>,
    ) -> Result<crate::authorisation::History> {
        let mut history = self.authorisation.clone();
        let cluster = self.in_force(next).cluster_id;
        let mut policy = self.policy.clone();
        if let Some(p) = &mut policy {
            p.set_public_origin(self.public_origin())?;
        }
        let verified =
            self.in_force(next).state.verification.value.write_trust == WriteTrust::VerifiedWrites;
        let mut revoking = false;
        for (i, event) in frame.events.iter().enumerate() {
            for m in &event.mutations {
                if reported(m.header.entity_type) {
                    change::check_reported(m)?;
                }
            }
            operation::proposal_shape(event)?;
            crate::custody::check_key_event(
                frame.block_seq,
                event.header.operation_id,
                event.mutations.iter().map(|m| &m.header),
            )?;
            let previous = history.apply_event(&cluster, frame.block_seq, frame.time, event)?;
            let event = core_only(event);
            operation::shape(&event)?;
            let control_head = self.in_force(next).control_head;
            self.check_custodial_epochs(control_head, frame, i, &event)?;
            self.check_guard_keys(&event)?;
            let op = event.header.operation_id;
            if op == crate::control::APPLY_CONTROL {
                self.check_effects(self.in_force(next), &frame.events[i])?;
            }
            proof::require(revoking == (op == system::REVOKE_PASSKEYS))?;
            if let Some(p) = &policy
                && (admission
                    || verified
                    || matches!(
                        op,
                        cluster::ACQUIRE_CUSTODY
                            | cluster::PUBLISH_CONNECTIVITY
                            | cluster::REWRAP_CUSTODY
                            | client::ROTATE_CUSTODIAL_KEYS
                            | client::ROTATE_GUARD_KEY
                            | client::ADMIT_ADMIN
                            | client::RECOVER_ROOT_ADMIN
                            | client::REWRAP_RECOVERY
                            | client::RETIRE_RECOVERY_COPIES
                    ))
            {
                self.authenticate(p, self.in_force(next), frame, i, &event, previous)?;
            }
            if matches!(
                op,
                client::REVOKE_USER_KEY
                    | client::REDEEM_RECOVERY
                    | client::RECOVER_ROOT_ADMIN
                    | system::END_SESSIONS
            ) && verified
            {
                if op == client::REVOKE_USER_KEY {
                    self.retain_signing_key(event.mutations[0].header.entity_id)?;
                } else {
                    self.check_recovery_cleanup(frame, i)?;
                }
            }
            let start = undo.len();
            self.event(&event, frame.time, undo, next)?;
            revoking = false;
            for (key, prior) in &undo[start..] {
                if *key != (SYSTEM_CONFIG, 1) {
                    continue;
                }
                let origin = self.public_origin();
                if let Some(p) = &mut policy {
                    p.set_public_origin(origin)?;
                }
                if let Some(old) = prior.as_ref().and_then(|r| r.value.as_ref())
                    && SystemConfig::visible(old).settings().auth().public_origin() != origin
                {
                    revoking = self.check_passkey_revocations(next_event(frame, i).as_deref())?;
                }
            }
        }
        Ok(history)
    }

    fn event(
        &mut self,
        event: &CoreEvent,
        time: i64,
        undo: &mut Undo,
        next: Option<&::control::Verified>,
    ) -> Result<()> {
        let op = event.header.operation_id;
        let protect_admin = event.mutations.iter().any(|m| {
            matches!(
                m.header.entity_type,
                CLUSTER_GRANT | CLUSTER_GRANT_TEMPLATE | USER
            )
        }) && self.has_admin()?;
        let first = undo.len();
        let mut changed = BTreeSet::new();
        for m in &event.mutations {
            let key = (m.header.entity_type, m.header.entity_id);
            // The scheduler records an ordered run of decisions as one
            // event. A single instance can transition more than once.
            if !changed.insert(key) && op != system::SCHEDULE_INSTANCES {
                return Err(Error::Form(Form::EntityTwice));
            }
            let row = self.change(self.in_force(next), event, m, &undo[first..], time)?;
            undo.push((key, self.replace(key, Some(row))));
            if op == system::SCHEDULE_INSTANCES {
                let control = self.in_force(next);
                self.check_row(control, control.control_head, key, None, &BTreeSet::new())?;
            }
        }
        let control = self.in_force(next);
        validation::paired_entities(event.mutations.iter().map(|m| &m.header), |i| {
            let h = &event.mutations[i].header;
            self.rows.get(&(h.entity_type, h.entity_id))?.value.clone()
        })?;
        let mut proof_head = control.control_head;
        if op == crate::control::APPLY_CONTROL {
            validation::check_control_nodes(&control.state, |principal| {
                self.bound_in(&control.state, principal)
                    .map(|id| self.get::<Node>(id).map(|node| node.status()))
                    .transpose()
            })?;
            if let Some(before) = &self.control {
                proof_head = before.control_head;
            }
        }
        if op != system::SCHEDULE_INSTANCES {
            if self.policy.is_some() {
                self.check_policies(&changed)?;
            }
            let creates = undo[first..]
                .iter()
                .filter_map(|(k, old)| (old.is_none() && op == client::ENTITY_WRITES).then_some(*k))
                .collect();
            for (key, old) in &undo[first..] {
                self.check_row(
                    control,
                    proof_head,
                    *key,
                    old.as_ref().and_then(|r| r.value.as_ref()),
                    &creates,
                )?;
            }
        }
        if protect_admin {
            crate::hold(self.has_admin()?, &crate::law::ACCESS_ADMIN_REMAINS)?;
        }
        Ok(())
    }

    fn replace(&mut self, key: Key, new: Option<Row>) -> Option<Row> {
        let old = self.rows.remove(&key);
        // A later write in this block may pin the just-staged definition.
        // Undo removes only the version introduced by the failed frame.
        if matches!(key.0, SOURCE | SECRET) {
            if let Some(row) = &old
                && new.as_ref().is_none_or(|next| next.version < row.version)
            {
                let pin = (key.1, row.version);
                if key.0 == SOURCE {
                    self.source_definitions.remove(&pin);
                } else {
                    self.system_source_credentials.remove(&pin);
                }
            } else if let Some(row) = &new {
                let pin = (key.1, row.version);
                match &row.value {
                    Some(CoreView::Whole(EntityView::Source(source))) => {
                        self.source_definitions.insert(pin, source.clone());
                    }
                    Some(CoreView::Secret(s))
                        if s.purpose() == Some(SystemSecretPurpose::SourceCredential) =>
                    {
                        self.system_source_credentials.insert(pin);
                    }
                    _ => {}
                }
            }
        }
        if let Some(row) = &old {
            for target in &row.references {
                self.incoming.remove(&(*target, key));
            }
            for claim in &row.claims {
                self.claims.remove(&(claim.clone(), key));
            }
        }
        if let Some(row) = new {
            self.incoming
                .extend(row.references.iter().map(|k| (*k, key)));
            self.claims
                .extend(row.claims.iter().cloned().map(|c| (c, key)));
            self.rows.insert(key, row);
        }
        old
    }

    /// The live entity of a key.
    fn live(&self, key: Key) -> Result<&CoreView> {
        self.rows
            .get(&key)
            .and_then(|row| row.value.as_ref())
            .ok_or(Error::Missing {
                series: key.0,
                id: key.1,
            })
    }

    fn get<T: CoreRecord>(&self, id: u64) -> Result<T::Visible<'_>> {
        Ok(T::visible(self.live((T::TYPE as u32, id))?))
    }

    fn all<T: CoreRecord>(&self) -> impl Iterator<Item = T::Visible<'_>> + Clone {
        self.versions::<T>().map(|(_, v)| v)
    }

    /// The live entities of a type in order of ID, each with its version.
    fn versions<T: CoreRecord>(&self) -> impl Iterator<Item = (u32, T::Visible<'_>)> + Clone {
        self.rows
            .range((T::TYPE as u32, 0)..=(T::TYPE as u32, u64::MAX))
            .filter_map(|(_, r)| Some((r.version, T::visible(r.value.as_ref()?))))
    }
}

/// The value that a mutation states, which a delete does not have.
pub(crate) fn value(m: &CoreMutation) -> Result<Option<CoreView>> {
    let read = |bytes: &[u8]| CoreView::validated(m.header.entity_type, bytes.to_vec().into());
    Ok(m.unredacted.as_deref().map(read).transpose()?)
}

fn stated<T: CoreRecord>(m: &CoreMutation) -> Result<T::Visible<'_>> {
    proof::require(m.header.entity_type == T::TYPE as u32)?;
    let bytes = m.unredacted.as_deref().ok_or(Error::Malformed)?;
    Ok(T::validate_visible(bytes)?)
}

fn revoked(key: &UserKeyView<&[u8]>) -> Result<UserKeyView> {
    Ok(key.with(|k| k.status(UserKeyStatus::Revoked))?)
}

// The seal covers every mutation in a mixed write. Only its core
// mutations participate in core state and authorisation checks.
fn core_only(event: &CoreEvent) -> Cow<'_, CoreEvent> {
    let mut event = Cow::Borrowed(event);
    if event
        .mutations
        .iter()
        .any(|m| reported(m.header.entity_type))
    {
        event
            .to_mut()
            .mutations
            .retain(|m| !reported(m.header.entity_type));
    }
    event
}

// Adjacent entries in a frame can have reported-only writes between them.
fn next_event(frame: &CoreStreamFrame, index: usize) -> Option<Cow<'_, CoreEvent>> {
    let next = frame.events.get(index + 1)?;
    (frame.events[index].write_seq.checked_add(1) == Some(next.write_seq)).then(|| core_only(next))
}

fn previous_event(frame: &CoreStreamFrame, index: usize) -> Option<Cow<'_, CoreEvent>> {
    let previous = frame.events.get(index.checked_sub(1)?)?;
    (previous.write_seq.checked_add(1) == Some(frame.events[index].write_seq))
        .then(|| core_only(previous))
}

/// Whether a write holds the core mutations its operation makes.
pub fn shape(event: &CoreEvent) -> Result<()> {
    operation::proposal_shape(event)?;
    operation::shape(&core_only(event))
}
