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
                Some(_) => h.author_kind == AuthorKind::Node,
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
            if let Some(stated) = changes.effects {
                let hashes: Vec<_> = e.mutations[1..]
                    .iter()
                    .map(CoreMutation::mutation_hash)
                    .collect();
                crate::hold(
                    stated == ::control::effects_commitment(&hashes),
                    &crate::law::CONTROL_WRITE_EFFECTS,
                )?;
                replacement = true;
            }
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

    /// The write of a decision can admit or bind the node of a leader or
    /// standby, so this reads the rows after the write.
    pub(super) fn check_decided(&self, control: &::control::Verified) -> Result<()> {
        let state = &control.state;
        let leader = ::control::leader(state).id;
        for principal in std::iter::once(leader).chain(::control::standbys(state).map(|p| p.id)) {
            let active = self.bound(principal).is_some_and(|node| {
                matches!(
                    self.get((NODE, node)),
                    Ok(Value::Node(n)) if n.status == NodeLifecycleStatus::MemberActive
                )
            });
            crate::hold(active, &crate::law::NODE_CONTROL_MEMBER_ACTIVE)?;
        }
        Ok(())
    }

    pub(super) fn finish_frame(&mut self, f: &CoreStreamFrame) {
        self.anchor = Some(reference(f));
        self.epoch = f.epoch;
    }

    pub(super) fn control_inventory(&self, t: Option<&::control::Transition>) -> Result<Inventory> {
        let rows = |series: u32| {
            self.rows
                .range((series, 0)..=(series, u64::MAX))
                .filter_map(|(&(_, id), row)| Some((id, row.version, row.value.as_ref()?)))
        };
        let mut inventory = Inventory {
            suite: match self.get((SYSTEM_CONFIG, 1)) {
                Ok(Value::SystemConfig(c)) => Some(c.custody_suite),
                _ => None,
            },
            nodes: BTreeMap::new(),
            next: [NODE, GUARD_KEY, CUSTODIAL_KEY, CUSTODIAN_PAIR]
                .into_iter()
                .map(|series| (series, self.next_id(series)))
                .collect(),
            spaces: rows(SPACE)
                .map(|(id, ..)| u32::try_from(id).expect("a space number"))
                .collect(),
            guard_keys: vec![],
            keys: vec![],
            pairs: vec![],
            user_keys: vec![],
            agent_keys: vec![],
            sessions: vec![],
            ca: vec![],
        };
        for (id, version, value) in rows(NODE) {
            let Value::Node(n) = value else {
                unreachable!()
            };
            inventory.nodes.insert(id, (version, (**n).clone()));
        }
        for (_, _, value) in rows(GUARD_KEY)
            .chain(rows(CUSTODIAL_KEY))
            .chain(rows(CUSTODIAN_PAIR))
        {
            match value {
                Value::Whole(Entity::GuardKey(k)) => inventory.guard_keys.push((**k).clone()),
                Value::Whole(Entity::CustodialKey(k)) => inventory.keys.push((**k).clone()),
                Value::Whole(Entity::CustodianPair(p)) => inventory.pairs.push((**p).clone()),
                _ => unreachable!(),
            }
        }
        if t.is_some_and(|t| t.trust_upgraded) {
            for (_, version, value) in rows(USER_SIGNING_KEY).chain(rows(AGENT_SIGNING_KEY)) {
                match value {
                    Value::Whole(Entity::UserSigningKey(k))
                        if k.status != UserSigningKeyStatus::Revoked =>
                    {
                        inventory.user_keys.push((version, (**k).clone()))
                    }
                    Value::Whole(Entity::AgentSigningKey(k))
                        if k.status != AgentSigningKeyStatus::Revoked =>
                    {
                        inventory.agent_keys.push((version, (**k).clone()))
                    }
                    _ => {}
                }
            }
            inventory.sessions = rows(INSTANCE_SESSION)
                .map(|(id, version, _)| (id, version))
                .collect();
        }
        if t.is_some_and(|t| t.ca_changed) {
            for slot in crate::cluster::CLUSTER_CA_SLOTS {
                let claim = proposal::Claim::Secret(None, None, slot.name().0);
                if let Some(key) = self.owner(claim) {
                    let Value::Secret(s) = self.get(key)? else {
                        unreachable!()
                    };
                    inventory.ca.push((self.rows[&key].version, (**s).clone()));
                }
            }
        }
        Ok(inventory)
    }
}
