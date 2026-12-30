use super::*;
use crate::control::effects::Inventory;
use datamodel::{Record, block::AuthorKind, redacted::head_digest};

fn reference(f: &CoreStreamFrame) -> BlockReference {
    BlockReference {
        block_seq: f.block_seq,
        write_seq: f.write_seq,
        core_head_hash: head_digest(&f.core_head),
        reported_head_hash: f.reported_head_hash,
    }
}

impl CoreVerifier {
    pub fn authenticated(policy: AuthorityPolicy) -> Self {
        Self {
            policy: Some(policy),
            ..Default::default()
        }
    }

    /// The caller installs the control state that the frame results in
    /// only after the last fallible check of the frame.
    pub(super) fn verify_frame(&self, f: &CoreStreamFrame) -> Result<Option<::control::Verified>> {
        // Every block contains at least one write. Missing blocks and gaps
        // between core writes can account only for reported-only writes.
        if f.block_seq <= self.through || self.through == 0 && f.block_seq != 1 {
            return Err(Error::Chain("invalid core block position"));
        }
        let blocks = f.block_seq - self.through;
        let first = self.write_seq.checked_add(blocks).ok_or(Error::Malformed)?;
        if f.write_seq < first {
            return Err(Error::Chain("invalid final write position"));
        }
        let mut previous = first - 1;
        for event in &f.events {
            if event.write_seq <= previous || event.write_seq > f.write_seq {
                return Err(Error::Chain("invalid core write position"));
            }
            if event.header.operation_id == crate::control::APPLY_CONTROL
                && (blocks != 1 || event.write_seq != first)
            {
                return Err(Error::Chain("control must follow its exact predecessor"));
            }
            previous = event.write_seq;
        }
        // A reported-only frame does not authenticate a core timestamp
        // and must not cause any replay markers to expire.
        if f.events.is_empty() {
            if self.head.as_ref().is_some_and(|h| h != &f.core_head) {
                return Err(Error::Chain("inconsistent core head"));
            }
        } else if f.time < self.last_write_time {
            return Err(Error::Chain("core write time went backwards"));
        }
        let hash = self.head.as_ref().map_or([0; 32], |h| h.hash);
        if f.history_hash(&hash) != f.core_head.hash {
            return Err(Error::Chain("inconsistent core hash"));
        }
        self.verify_control(f)
    }

    /// Verify the decision of a block under the control state before it,
    /// then the epoch and the seal of the block under the state that
    /// results. This does not establish freshness.
    fn verify_control(&self, f: &CoreStreamFrame) -> Result<Option<::control::Verified>> {
        let decision = f
            .events
            .first()
            .filter(|e| e.header.operation_id == crate::control::APPLY_CONTROL);
        for (i, e) in f.events.iter().enumerate() {
            for (j, m) in e.mutations.iter().enumerate() {
                crate::hold(
                    (m.header.entity_type == CONTROL_WRITE)
                        == (decision.is_some() && i == 0 && j == 0),
                    &crate::law::BLOCK_BLOCK_APPLY_CONTROL,
                )?;
            }
        }
        let mut next = None;
        let mut replacement = false;
        if let Some(e) = decision {
            let m = e.mutations.first().ok_or(Error::Malformed)?;
            let write = ControlWrite::decode(m.unredacted.as_deref().ok_or(Error::Malformed)?)?;
            let changes = &write.changes;
            let h = &e.header;
            let candidate = match (&self.control, &self.policy) {
                (Some(before), _) => ::control::accept(
                    before,
                    m.header.version,
                    changes,
                    &write.signatures,
                    crate::control::verify_signing_key,
                )?,
                (None, Some(p)) => {
                    ::control::genesis_pinned(changes, &write.signatures, &p.tenant)?
                }
                (None, None) => ::control::genesis(changes, &write.signatures)?,
            };
            let author = match &self.control {
                Some(_) => {
                    h.author_kind == AuthorKind::ControlPrincipal
                        && h.author == u64::from(::control::leader(&candidate.state).id)
                }
                None => (h.author_kind, h.author) == (AuthorKind::Root, 0),
            };
            crate::permit(
                author && h.session.is_none() && h.nonce.is_none() && e.signature.is_none(),
                &crate::law::CONTROL_WRITE_APPLY_CONTROL,
            )?;
            if let Some(resume_from) = ::control::resume_from(changes) {
                crate::hold(
                    self.anchor.as_ref() == Some(resume_from),
                    &crate::law::CONTROL_WRITE_LEADERSHIP,
                )?;
                // The final position counts the reported-only writes that
                // the frame leaves out.
                crate::hold(
                    f.write_seq == e.write_seq,
                    &crate::law::BLOCK_BLOCK_CONTROL_BOUNDARY,
                )?;
            }
            crate::control::effects::check_commitment(
                changes,
                e.mutations[1..].iter().map(CoreMutation::mutation_hash),
            )?;
            replacement = changes.effects.is_some();
            next = Some(candidate);
        }
        let control = next
            .as_ref()
            .or(self.control.as_ref())
            .ok_or(Error::Chain("missing control genesis"))?;
        crate::hold(
            f.epoch == u64::from(::control::leadership_epoch(&control.state)),
            &crate::law::BLOCK_BLOCK_CONTROL_BOUNDARY,
        )?;
        crate::control::verify_seal(control, f.epoch, &reference(f), replacement, &f.signature)?;
        Ok(next)
    }

    pub(super) fn finish_frame(&mut self, f: &CoreStreamFrame) {
        self.anchor = Some(reference(f));
        self.epoch = f.epoch;
    }

    pub(super) fn control_inventory(&self, t: Option<&::control::Transition>) -> Result<Inventory> {
        Inventory::read(
            self.control().map(|c| &c.state),
            t,
            |s| {
                self.rows
                    .range((s, 0)..=(s, u64::MAX))
                    .filter_map(|(&(_, id), r)| r.value.as_ref().map(|_| (id, r.version)))
            },
            |s, id| self.live((s, id)),
            |s| self.next_id(s),
        )
    }
}
