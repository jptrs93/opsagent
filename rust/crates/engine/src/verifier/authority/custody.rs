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
        require(h.author_kind == Kind::Node && h.session.is_none())?;
        let Value::Whole(Entity::CustodianContribution(mut proof)) = body(&event.mutations[0])?
        else {
            return Err(Error::Denied);
        };
        crate::custody::check_offer(control, epoch, &proof.offer)?;
        let state = &control.state;
        let terms = &proof.offer.terms;
        let Value::SystemConfig(config) = self.get((SYSTEM_CONFIG, 1))? else {
            unreachable!()
        };
        crate::hold(
            terms.suite == config.custody_suite,
            &crate::law::CUSTODIAN_CONTRIBUTION_CURRENT_OFFER,
        )?;
        let author = self
            .member(h.author)?
            .principal_id
            .and_then(|id| ::control::principal(state, id))
            .ok_or(Error::Denied)?;
        let Value::Whole(Entity::CustodialKey(key)) = self.get((CUSTODIAL_KEY, terms.key_id))?
        else {
            unreachable!()
        };
        require(crate::custody::may_act(
            state,
            author.id,
            terms.holder(),
            key.scope(),
        ))?;
        require(establish.header.author == self.principal_node(::control::leader(state).id)?.id)?;
        proof.id = 0;
        let request = datamodel::protocols::ProposedWrite {
            header: datamodel::protocols::ProposalHeader {
                author_kind: h.author_kind,
                author: h.author,
                author_time: h.author_time,
                operation_id: h.operation_id,
                nonce: h.nonce.ok_or(Error::Denied)?,
                session: None,
            },
            signature: None,
            mutations: vec![crate::Mutation::Create((*proof).into()).into()],
        };
        ed(
            &author.signing_key.public_key,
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
                        let pending = self.series_values(GUARD_KEY).any(
                            |v| matches!(v, Value::Whole(Entity::GuardKey(k)) if k.commitment.is_none()),
                        );
                        crate::hold(!pending, &crate::law::GUARD_KEY_NEXT_VERSION)?;
                    }
                    if let Value::Whole(Entity::GuardKey(key)) = body(m)?
                        && key.commitment.is_some()
                    {
                        established.push(key.id);
                    }
                }
                (GUARD_KEY_RECOVERY, _) => {
                    if let Value::GuardKeyRecovery(copy) = body(m)? {
                        copied.push(copy.guard_key_id);
                    }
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
        let Value::Whole(Entity::CustodianContribution(contribution)) = body(&event.mutations[0])?
        else {
            return Err(Error::Denied);
        };
        let t = &contribution.offer.terms;
        crate::hold(
            matches!(
                self.get((CUSTODIAL_KEY, t.key_id)),
                Ok(Value::Whole(Entity::CustodialKey(k)))
                    if k.public_key().is_none() && k.epoch == t.key_epoch && k.scope == t.scope
            ),
            &crate::law::CUSTODIAN_CONTRIBUTION_PENDING_EPOCH,
        )?;
        crate::hold(
            next.is_some_and(|e| {
                e.header.operation_id == system::ACQUIRE_CUSTODY
                    && e.mutations.iter().any(|m| {
                        (m.header.entity_type, m.header.entity_id) == (CUSTODIAL_KEY, t.key_id)
                    })
            }),
            &crate::law::CUSTODIAN_CONTRIBUTION_ESTABLISHMENT,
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
            return crate::hold(copies.next().is_none(), law);
        };
        let contribution = previous.filter(|e| e.header.operation_id == cluster::ACQUIRE_CUSTODY);
        let (Some(contribution), Some(copy), None, None) =
            (contribution, copies.next(), copies.next(), keys.next())
        else {
            return Err(Error::Law(law));
        };
        let Value::Whole(Entity::CustodianContribution(contribution)) =
            body(&contribution.mutations[0])?
        else {
            return Err(Error::Denied);
        };
        let Value::Whole(Entity::CustodialKey(before)) =
            self.get((CUSTODIAL_KEY, key.header.entity_id))?
        else {
            unreachable!()
        };
        let (Value::Whole(Entity::CustodialKey(after)), Value::CustodialKeyRecovery(visible)) =
            (body(key)?, body(copy)?)
        else {
            return Err(Error::Denied);
        };
        let mut pairs = of(CUSTODIAN_PAIR).filter(|m| m.header.kind == MutationKind::Create);
        let pair = match pairs.next().map(body).transpose()? {
            Some(Value::Whole(Entity::CustodianPair(pair))) => Some(pair),
            _ => None,
        };
        crate::hold(pairs.next().is_none(), law)?;
        let [_, wrap, ..] = copy.commitments.as_slice() else {
            return Err(Error::Malformed);
        };
        crate::custody::check_establishment(&crate::custody::Establishment {
            control_head,
            contribution: &contribution,
            before,
            after: &after,
            copy: &visible,
            wrap: *wrap,
            pair: pair.as_deref(),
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
        let keys = || {
            self.series_values(CUSTODIAL_KEY)
                .map(|value| {
                    let Value::Whole(Entity::CustodialKey(k)) = value else {
                        unreachable!()
                    };
                    datamodel::views::of(k.as_ref())
                })
                .collect::<Vec<_>>()
        };
        let exists = |s| self.get((SPACE, s)).is_ok();
        if event.header.operation_id == client::ROTATE_CUSTODIAL_KEYS {
            let Value::Whole(Entity::CustodialKey(k)) = body(&event.mutations[0])? else {
                return Err(Error::Denied);
            };
            let keys = keys();
            crate::custody::epochs::reserve(
                datamodel::views::of(k.as_ref()).as_ref(),
                keys.iter().map(|k| k.as_ref()),
                exists,
            )?;
            return require(
                keys.iter()
                    .any(|old| Scope::from(old.as_ref().scope()) == k.scope()),
            );
        }
        if event.header.operation_id == system::PREPARE_CUSTODY
            && event
                .mutations
                .iter()
                .any(|m| m.header.entity_type == CUSTODIAL_KEY)
        {
            let keys = keys();
            let keys = keys.iter().map(|k| k.as_ref());
            crate::custody::epochs::prepare(event, keys, exists)?;
        }
        Ok(())
    }
}
