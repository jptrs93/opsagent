use super::proof::{ed, require};
use super::*;
use datamodel::{Record, block::AuthorKind, redacted::head_digest};

impl CoreVerifier {
    pub fn authenticated(policy: AuthorityPolicy) -> Self {
        Self {
            policy: Some(policy),
            ..Default::default()
        }
    }

    pub(super) fn control(&self, epoch: u64) -> Result<&ControlStatement> {
        let Value::Whole(Entity::ControlRecord(c)) = self.get((CONTROL_RECORD, epoch))? else {
            unreachable!()
        };
        Ok(&c.statement)
    }

    /// Verify changes to block authority against the preceding epoch before
    /// trusting the incoming leader's seal. This does not establish freshness.
    pub(super) fn verify_frame(&self, p: &AuthorityPolicy, f: &CoreStreamFrame) -> Result<()> {
        let genesis = self.through == 0;
        let mut leader = None;
        for (i, e) in f.events.iter().enumerate() {
            for (j, m) in e.mutations.iter().enumerate() {
                if m.header.entity_type != CONTROL_RECORD {
                    continue;
                }
                require(
                    i == 0
                        && j == 0
                        && m.header.kind == MutationKind::Create
                        && m.header.entity_id == f.epoch
                        && e.header.operation_id == crate::control::APPLY_CONTROL
                        && e.header.session.is_none(),
                )?;
                let c = ControlRecord::decode(m.unredacted.as_deref().ok_or(Error::Malformed)?)?;
                let s = &c.statement;
                require(c.id == f.epoch && s.sequence.0 == f.epoch)?;
                let prior = if let Some(prev) = &self.anchor {
                    let ControlStatementParent::ControlSuccessor(parent) = &s.parent else {
                        return Err(Error::Denied);
                    };
                    require(
                        parent.resume_from == *prev
                            && e.header.author_kind == AuthorKind::Node
                            && e.header.author == s.leader.node_id,
                    )?;
                    Some(self.control(prev.epoch.0)?)
                } else {
                    require(e.header.author_kind == AuthorKind::RootKey && e.header.author == 0)?;
                    None
                };
                crate::control::verify_record(&p.tenant, prior, &c)?;
                leader = Some(c.statement);
            }
        }
        let control = match &leader {
            Some(k) => k,
            None => {
                require(!genesis && self.anchor.as_ref().is_some_and(|a| a.epoch.0 == f.epoch))?;
                self.control(f.epoch)?
            }
        };
        let hash = self.head.as_ref().map_or([0; 32], |h| h.hash);
        require(f.stream_hash(&hash) == f.core_head.hash)?;
        // An empty core frame has no authenticated core timestamp.
        if !f.events.is_empty() {
            require(f.time >= self.last_write_time)?;
        }
        if control.policy.write_trust == WriteTrust::TrustedPrimary && f.signature.is_empty() {
            return Ok(());
        }
        ed(
            &control.leader.signing_public_key.0,
            &f.seal_digest(&p.tenant),
            &f.signature,
        )
    }

    pub(super) fn check_control_members(&self, epoch: u64) -> Result<()> {
        let s = self.control(epoch)?;
        for member in crate::control::members(s) {
            let Value::Node(n) = self.get((NODE, member.node_id))? else {
                unreachable!()
            };
            require(
                n.status == NodeLifecycleStatus::MemberActive
                    && n.signing_public_key == member.signing_public_key,
            )?;
        }
        Ok(())
    }

    pub(super) fn finish_frame(&mut self, f: &CoreStreamFrame) {
        self.anchor = Some(BlockReference {
            epoch: PositiveU64(f.epoch),
            block_seq: PositiveU64(f.block_seq),
            core_head_hash: head_digest(&f.core_head),
            reported_head_hash: f.reported_head_hash,
        });
        if !f.events.is_empty() {
            self.last_write_time = f.time;
        }
    }
}
