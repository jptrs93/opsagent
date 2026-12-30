//! Minting binds the public contribution and the digest of the redacted wrap.
use super::*;

impl CoreVerifier {
    pub(super) fn mint(
        &self,
        control: &::control::Verified,
        epoch: u64,
        event: &CoreEvent,
        establish: &CoreEvent,
    ) -> Result<()> {
        let h = &event.header;
        require(h.author_kind == Kind::ControlPrincipal && h.session.is_none())?;
        let mut proof = stated::<CustodianContribution>(&event.mutations[0])?.to_owned_record()?;
        crate::custody::check_offer(control, epoch, &proof.offer)?;
        let state = &control.state;
        let terms = &proof.offer.terms;
        crate::hold(
            terms.suite == self.get::<SystemConfig>(1)?.custody_suite(),
            &crate::law::CUSTODIAN_CONTRIBUTION_CURRENT_OFFER,
        )?;
        let author =
            ::control::principal(state, u32::try_from(h.author).map_err(|_| Error::Denied)?)
                .ok_or(Error::Denied)?;
        require(crate::custody::may_act(
            state,
            author.id,
            terms.holder(),
            self.get::<CustodialKey>(terms.key_id)?.scope().into(),
        ))?;
        require(establish.header.author == u64::from(::control::leader(state).id))?;
        proof.id = 0;
        let request = datamodel::protocols::ProposedWrite {
            signing_context_hint: None,
            header: datamodel::protocols::ProposalHeader {
                author_kind: h.author_kind,
                author: h.author,
                author_time: h.author_time,
                operation_id: h.operation_id,
                nonce: h.nonce.ok_or(Error::Denied)?,
                session: None,
            },
            signature: None,
            mutations: vec![crate::Mutation::Create(proof.into()).into()],
        };
        ed(
            &author.keys.signing_key.public_key,
            &request.node_digest(&control.cluster_id),
            event.signature.as_deref().ok_or(Error::Denied)?,
        )
    }
}

impl CoreVerifier {
    /// No version is pending before a reservation. The write that
    /// establishes a version holds its one recovery copy.
    pub(in crate::verifier) fn check_guard_keys(&self, event: &CoreEvent) -> Result<()> {
        let mut established = vec![];
        let mut copied = vec![];
        for m in &event.mutations {
            if m.unredacted.is_none() {
                continue;
            }
            match (m.header.entity_type, m.header.kind) {
                (GUARD_KEY, kind) => {
                    if kind == MutationKind::Create {
                        let pending = self.all::<GuardKey>().any(|k| k.commitment().is_none());
                        crate::hold(!pending, &crate::law::GUARD_KEY_NEXT_VERSION)?;
                    }
                    let key = stated::<GuardKey>(m)?;
                    if key.commitment().is_some() {
                        established.push(key.id());
                    }
                }
                (GUARD_KEY_RECOVERY, _) => {
                    copied.push(stated::<GuardKeyRecovery>(m)?.guard_key_id());
                }
                _ => {}
            }
        }
        crate::hold(
            established
                .iter()
                .all(|id| copied.iter().filter(|key| *key == id).count() == 1),
            &crate::law::GUARD_KEY_RECOVERY,
        )
    }

    fn check_mint_contribution(&self, event: &CoreEvent, next: Option<&CoreEvent>) -> Result<()> {
        let terms = stated::<CustodianContribution>(&event.mutations[0])?
            .offer()
            .terms();
        crate::custody::epochs::check_contribution(
            terms,
            self.get::<CustodialKey>(terms.key_id()).ok(),
            next.map(|e| (e.header.operation_id, e.mutations.iter().map(|m| &m.header))),
        )
    }

    fn check_establishment(
        &self,
        control_head: [u8; 32],
        event: &CoreEvent,
        previous: Option<&CoreEvent>,
    ) -> Result<()> {
        let law = &crate::law::CUSTODIAL_KEY_ATOMIC_ESTABLISHMENT;
        let of = |series| {
            event
                .mutations
                .iter()
                .filter(move |m| m.header.entity_type == series)
        };
        let mut keys = of(CUSTODIAL_KEY);
        let mut copies = of(CUSTODIAL_KEY_RECOVERY);
        let Some(key) = keys.next() else {
            for item in of(CUSTODIAN_PAIR).filter(|m| m.header.kind == MutationKind::Create) {
                let pair = stated::<CustodianPair>(item)?;
                if let Scope::Space(space) = self.get::<CustodialKey>(pair.key_id())?.scope().into()
                {
                    require(self.live((SPACE, space.0)).is_ok())?;
                }
            }
            return crate::hold(copies.next().is_none(), law);
        };
        let contribution = previous.filter(|e| e.header.operation_id == cluster::ACQUIRE_CUSTODY);
        let (Some(contribution), Some(copy), None, None) =
            (contribution, copies.next(), copies.next(), keys.next())
        else {
            return Err(Error::Law(law));
        };
        let mut pairs = of(CUSTODIAN_PAIR).filter(|m| m.header.kind == MutationKind::Create);
        let pair = pairs
            .next()
            .map(|m| Ok::<_, Error>(stated::<CustodianPair>(m)?.to_owned_record()?))
            .transpose()?;
        crate::hold(pairs.next().is_none(), law)?;
        let [_, wrap, ..] = copy.commitments.as_slice() else {
            return Err(Error::Malformed);
        };
        crate::custody::check_establishment(&crate::custody::Establishment {
            control_head,
            contribution: &stated::<CustodianContribution>(&contribution.mutations[0])?
                .to_owned_record()?,
            before: &self
                .get::<CustodialKey>(key.header.entity_id)?
                .to_owned_record()?,
            after: &stated::<CustodialKey>(key)?.to_owned_record()?,
            copy: &stated::<CustodialKeyRecovery>(copy)?.to_owned_record()?,
            wrap: *wrap,
            pair: pair.as_ref(),
        })
    }

    pub(in crate::verifier) fn check_custodial_epochs(
        &self,
        control_head: [u8; 32],
        frame: &CoreStreamFrame,
        i: usize,
        event: &CoreEvent,
    ) -> Result<()> {
        match event.header.operation_id {
            cluster::ACQUIRE_CUSTODY => {
                return self.check_mint_contribution(event, next_event(frame, i).as_deref());
            }
            system::ACQUIRE_CUSTODY => {
                self.check_establishment(control_head, event, previous_event(frame, i).as_deref())?
            }
            _ => {}
        }
        let keys = self.all::<CustodialKey>();
        let exists = |s| self.live((SPACE, s)).is_ok();
        if event.header.operation_id == client::ROTATE_CUSTODIAL_KEYS {
            let k = stated::<CustodialKey>(&event.mutations[0])?;
            crate::custody::epochs::reserve(k, keys.clone(), exists)?;
            return require(keys.into_iter().any(|old| old.scope() == k.scope()));
        }
        if event.header.operation_id == system::PREPARE_CUSTODY
            && event
                .mutations
                .iter()
                .any(|m| m.header.entity_type == CUSTODIAL_KEY)
        {
            crate::custody::epochs::prepare(event, keys, exists)?;
        }
        Ok(())
    }
}
