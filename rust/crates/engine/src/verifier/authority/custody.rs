//! Minting binds the public contribution and the digest of the hidden wrap.
//! Standby replacement signs the new machine slot and implies its predecessors.
use super::*;

impl CoreVerifier {
    pub(super) fn mint(
        &self,
        policy: &AuthorityPolicy,
        frame: &CoreStreamFrame,
        i: usize,
    ) -> Result<()> {
        let event = &frame.events[i];
        let h = &event.header;
        require(h.author_kind == Kind::Node && h.session.is_none())?;
        let Value::Whole(Entity::CustodianContribution(mut proof)) = body(&event.mutations[0])?
        else {
            return Err(Error::Denied);
        };
        let control = self.control(frame.epoch)?;
        crate::control::verify_offer(&policy.tenant, control, &proof.offer)?;
        let terms = &proof.offer.terms;
        let Value::Whole(Entity::CustodyAssignment(a)) =
            self.get((CUSTODY_ASSIGNMENT, terms.assignment_id))?
        else {
            return Err(Error::Denied);
        };
        require(a.holder == CustodyAssignmentHolder::NodeId(h.author) && a.covers(terms.space_id))?;
        let establish = frame.events.get(i + 1).ok_or(Error::Denied)?;
        require(
            establish.header.operation_id == system::ACQUIRE_CUSTODY
                && establish.header.author == control.leader.node_id,
        )?;
        let mut recovery = establish
            .mutations
            .iter()
            .filter(|m| m.header.entity_type == CUSTODIAL_KEY_RECOVERY);
        let Value::CustodialKeyRecovery(r) = body(recovery.next().ok_or(Error::Denied)?)? else {
            return Err(Error::Denied);
        };
        require(
            recovery.next().is_none() && r.key_id == terms.key_id && r.root_key_id == terms.root_id,
        )?;
        // The public reader cannot compare the hidden recovery ciphertext
        // to recovery_hash. Full replay performs that additional check.
        proof.id = 0;
        let request = datamodel::protocols::AuthoredWrite {
            author_kind: h.author_kind,
            author: h.author,
            author_time: h.author_time,
            session: None,
            signature: None,
            mutations: vec![crate::Mutation::Create((*proof).into()).into()],
        };
        ed(
            &self.member(h.author)?.signing_public_key.0,
            &request.node_digest(&policy.tenant, h.operation_id),
            event.signature.as_deref().ok_or(Error::Denied)?,
        )
    }

    pub(super) fn machine_slot(&self, event: &CoreEvent, epoch: u64) -> Result<()> {
        let author = event.header.author;
        let control = self.control(epoch)?;
        require(control.standbys.iter().any(|m| m.node_id == author))?;
        let (create, deletes) = event.mutations.split_last().ok_or(Error::Denied)?;
        let Value::SecretKeyslot(slot) = body(create)? else {
            return Err(Error::Denied);
        };
        require(
            matches!(&slot.recipient,public::SecretKeyslotRecipient::Machine(m) if m.node_id==author),
        )?;
        let mut retired = BTreeSet::new();
        for node in [control.leader.node_id, author] {
            let mut found = false;
            for key in self
                .referring((NODE, node))
                .filter(|k| k.0 == SECRET_KEYSLOT)
            {
                let Value::SecretKeyslot(s) = self.get(key)? else {
                    return Err(Error::Denied);
                };
                if s.purpose == slot.purpose && s.key_version == slot.key_version {
                    found = true;
                    if node == author {
                        retired.insert(s.id);
                    }
                }
            }
            if node == control.leader.node_id {
                require(found)?;
            }
        }
        require(
            deletes.len() == retired.len()
                && deletes.iter().all(|m| retired.remove(&m.header.entity_id)),
        )
    }
}
