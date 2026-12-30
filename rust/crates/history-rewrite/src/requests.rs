//! The old header carried no request nonce. Assign one monotonically per
//! tenant in log order, without any dependence on the machine or wall clock.
use crate::Result;
use datamodel::{
    block::{AuthorKind, EventHeader, MutationKind, WriteEvent},
    operation_id::{client, cluster},
    operations::EntityType,
};
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Default)]
pub struct Requests {
    pub assigned: u64,
    pub retimed: u64,
    pub links: u64,
    previous_time: Option<i64>,
    custody: BTreeSet<(i64, AuthorKind, u64)>,
}

impl Requests {
    /// Assign one request identity per submitted write, after merging.
    pub(crate) fn translate(&mut self, time: i64, writes: &mut [WriteEvent]) -> Result<()> {
        if self.previous_time.is_some_and(|prior| time < prior) {
            return Err("legacy block time went backwards".into());
        }
        self.previous_time = Some(time);
        while self
            .custody
            .first()
            .is_some_and(|key| time.saturating_sub(key.0) > 300_000)
        {
            self.custody.pop_first();
        }
        for event in writes {
            self.header(time, event)?;
        }
        Ok(())
    }

    fn header(&mut self, time: i64, event: &mut WriteEvent) -> Result<()> {
        let h = &mut event.header;
        if h.nonce.is_some() {
            return Err("unexpected request nonce in a format 4 event".into());
        }
        if h.operation_id == client::ENTITY_WRITES
            && let [m] = event.mutations.as_slice()
            && m.header.kind == MutationKind::Create
            && matches!(
                EntityType::from_tag(m.header.entity_type),
                Some(
                    EntityType::UserInviteKey
                        | EntityType::NodeInviteKey
                        | EntityType::AgentSessionInviteKey
                        | EntityType::UserRecoveryKey
                )
            )
        {
            h.operation_id = client::REGISTER_LINK_KEY;
            self.links += 1;
        }
        if !h.requires_nonce() {
            return Ok(());
        }
        self.assigned = self
            .assigned
            .checked_add(1)
            .ok_or("request count overflow")?;
        if !(0..=300_000).contains(&time.saturating_sub(h.author_time)) {
            if event.signature.is_some() {
                return Err("signed request outside the admission window".into());
            }
            self.retimed += 1;
            h.author_time = time;
        }
        h.nonce = Some(
            if h.operation_id == cluster::ACQUIRE_CUSTODY && event.signature.is_some() {
                // The all-zero default leaves the signed bytes unchanged.
                if !self
                    .custody
                    .insert((h.author_time, h.author_kind, h.author))
                {
                    return Err("duplicate custody request for one author and timestamp".into());
                }
                [0; 8]
            } else {
                self.assigned.to_be_bytes()
            },
        );
        Ok(())
    }
}

/// A split write copied its header and signature to each stream. An
/// unpaired header may repeat in one stream. When it occurs in both,
/// identifying the halves requires exactly one occurrence in each.
pub(crate) fn merge(core: Vec<WriteEvent>, reported: Vec<WriteEvent>) -> Result<Vec<WriteEvent>> {
    if core.is_empty() {
        return Ok(reported);
    }
    if reported.is_empty() {
        return Ok(core);
    }
    let mut positions = HashMap::<EventHeader, Option<usize>>::new();
    for (i, event) in reported.iter().enumerate() {
        positions
            .entry(event.header.clone())
            .and_modify(|at| *at = None)
            .or_insert(Some(i));
    }
    let mut writes = Vec::with_capacity(core.len() + reported.len());
    let mut reports = reported.into_iter();
    let mut next = 0;
    for mut event in core {
        if let Some(position) = positions.get_mut(&event.header) {
            let at = position
                .take()
                .ok_or("ambiguous repeated header across legacy streams")?;
            if at < next {
                return Err("legacy split writes have conflicting stream order".into());
            }
            // Drain preceding reports before their shared successor. All
            // other unrelated writes use core order first, then reports.
            writes.extend(reports.by_ref().take(at - next));
            let report = reports.next().unwrap();
            next = at + 1;
            if report.signature != event.signature {
                return Err("legacy split write has different signatures".into());
            }
            event.mutations.extend(report.mutations);
        }
        writes.push(event);
    }
    writes.extend(reports);
    Ok(writes)
}
