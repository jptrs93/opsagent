//! Negotiate one committed epoch. The session owns any tentative leader
//! material. Disconnect and timeout drop it without editing the key record.
use super::*;
use crate::{Message, RequestId};
use datamodel::protocols::messages::AcquireCustody as Confirm;
use std::collections::BTreeSet;

pub(crate) const RETRY_CUSTODY: Reply = Reply::RetryCustody(2_000);
/// A request waits for the root this long after the root last called.
const ROOT_PRESENCE: i64 = 10_000;
/// The root as a donor. No node has this ID.
pub(super) const ROOT: u64 = 0;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum Session {
    Local,
    Member(ConnectionId, RequestId),
}

#[derive(Debug)]
enum Offer {
    Mint(MintOffer),
    Join(JoinOffer),
}

#[derive(Debug)]
struct Attempt {
    node: u64,
    entitlement: u32,
    /// What the principal signed. It is checked again at the confirmation.
    request: KeyRequest,
    deadline: i64,
    offer: Offer,
    leader: Option<custody::Share>,
}

#[derive(Debug, Default)]
pub(crate) struct Acquisitions {
    active: BTreeMap<Session, Attempt>,
    minting: BTreeSet<u64>,
    /// The principal the root restores, and the end of the root's presence.
    restoring: Option<(u32, i64)>,
    parked: BTreeMap<[u8; 32], Parked>,
    pub(crate) requests: Requests,
}

/// A request that no holder can serve, by the join ID of its transfer.
#[derive(Debug)]
struct Parked {
    session: Session,
    request: AcquireRequest,
    transfer: TransferRequest,
}

#[derive(Debug)]
pub(crate) struct TransferReply {
    pub(crate) donor: u64,
    pub(crate) transfer: TransferRequest,
    pub(crate) request: AcquireRequest,
    pub(crate) result: CustodyTransfer,
}

impl Acquisitions {
    pub(crate) fn deadline(&self) -> Option<i64> {
        self.active
            .values()
            .map(|a| a.deadline)
            .chain(self.restoring.map(|(_, until)| until))
            .chain(self.requests.deadline())
            .min()
    }
    /// The member requests to refuse for now, because the root has left.
    pub(crate) fn expire(&mut self, now: i64) -> Vec<(ConnectionId, RequestId)> {
        self.retain(|_, a| a.deadline > now);
        if self.restoring.is_some_and(|(_, until)| until <= now) {
            self.restoring = None;
            return self.unpark();
        }
        vec![]
    }
    fn unpark(&mut self) -> Vec<(ConnectionId, RequestId)> {
        std::mem::take(&mut self.parked)
            .into_values()
            .filter_map(|p| match p.session {
                Session::Local => None,
                Session::Member(connection, id) => Some((connection, id)),
            })
            .collect()
    }
    pub(crate) fn disconnect(&mut self, id: ConnectionId) {
        self.retain(|s, _| !matches!(s, Session::Member(c, _) if *c == id));
        self.parked
            .retain(|_, p| !matches!(p.session, Session::Member(c, _) if c == id));
    }
    /// The custodian of the leader drops what its turn left open.
    pub(crate) fn release(&mut self, session: Session) {
        self.retain(|s, _| *s != session);
    }
    fn retain(&mut self, keep: impl Fn(&Session, &Attempt) -> bool) {
        self.active.retain(|s, a| {
            let keep = keep(s, a);
            if !keep && let Offer::Mint(m) = &a.offer {
                self.minting.remove(&m.terms.key_id);
            }
            keep
        });
    }

    /// Whether the connected holders of a key have no place for a request.
    pub(super) fn busy(
        &self,
        engine: &Engine,
        vault: &NodeKeys,
        members: &BTreeMap<u64, ConnectionId>,
        node: u64,
        key: &CustodyKeyContext,
    ) -> Result<bool> {
        let mut busy = false;
        for (&donor, &member) in members {
            if donor != node
                && donor != engine.leader()
                && Holder::remote(engine, vault, donor, key)?.is_some()
            {
                if self.requests.place(member) {
                    return Ok(false);
                }
                busy = true;
            }
        }
        Ok(busy)
    }

    pub(crate) fn acquire(
        &mut self,
        engine: &Engine,
        context: &Context<'_, impl Host>,
        members: &BTreeMap<u64, ConnectionId>,
        session: Session,
        node: u64,
        request: AcquireRequest,
    ) -> Result<Reply> {
        if node == engine.leader() && session != Session::Local {
            return Err(Error::Denied);
        }
        // The leader relays only a request that the principal of the node
        // signed under the control head in effect, for its entitlement.
        engine.check_key_request(node, &request.request)?;
        let wanted = request.scope_share().ok_or(Error::Denied)?;
        let entitlement = wanted.entitlement_id;
        let principal = request.request.principal_id;
        let vault = node_keys(context.host, context.tenant)?;
        let node_keys = vault.as_ref();
        let key = key(engine, context.tenant, wanted.key_id, node_keys)?;
        if (key.suite == CustodySuite::Tdh2a) != request.offset_seed.is_some() {
            return Err(Error::Denied);
        }
        let control = verified(engine);
        let state = &control.state;
        let deadline = context.now + TIMEOUT;
        if key.key.public_key().is_none() {
            if self.minting.contains(&key.key.id) {
                return Ok(RETRY_CUSTODY);
            }
            let (leader, mut offer) = custody::mint_offer(
                key,
                control::custody_recipient(state),
                control::leader(state).id,
                EntityVersion(control::leadership_epoch(state)),
                Held::Entitlement(entitlement),
            )
            .ok_or(Error::Unavailable)?;
            offer.signature = sign(node_keys, &offer.terms.digest());
            self.minting.insert(offer.terms.key_id);
            self.active.insert(
                session,
                Attempt {
                    node,
                    entitlement,
                    request: request.request,
                    deadline,
                    offer: Offer::Mint(offer.clone()),
                    leader,
                },
            );
            return Ok(Reply::MintOffer(Box::new(offer)));
        }

        // The existing holder contributes only the encrypted transfer and
        // a fresh mask. Its private key never travels to the coordinator.
        // The custodian of the leader answers by a call.
        if node != engine.leader()
            && let Some((h, share)) = Holder::local(engine, node_keys, &key)?
        {
            let transfer = custody::transfer_request(key, principal, &request, h.source);
            let admission = auth::custodian::Admission {
                control_head: control.control_head,
                state,
                key: &transfer.custody,
            };
            let result = auth::custodian::transfer(
                &share,
                &transfer,
                &admission,
                control::leader(state).id,
                &node_keys.signer(),
            )
            .ok_or(Error::Request("invalid transfer recipient"))?;
            return self.join(session, node, deadline, request, transfer, h, result);
        }
        if self.busy(engine, node_keys, members, node, &key)? {
            return Ok(RETRY_CUSTODY);
        }
        // A stale report from one donor must not strand all later joins.
        // The requester uses a fresh recipient on every retry.
        let start = u64::from_le_bytes(
            request
                .request
                .recipient
                .0
                .first_chunk()
                .copied()
                .ok_or(Error::Denied)?,
        );
        let donors = members
            .iter()
            .map(|(&donor, &member)| (donor, member))
            .filter(|&(donor, member)| {
                donor != node && donor != engine.leader() && self.requests.place(member)
            });
        let count = donors.clone().count();
        for (donor, member) in donors
            .cycle()
            .skip(start as usize % count.max(1))
            .take(count)
        {
            if let Some(h) = Holder::remote(engine, node_keys, donor, &key)? {
                let transfer = custody::transfer_request(key, principal, &request, h.source);
                let purpose = match session {
                    Session::Local => Purpose::Transfer(wanted.key_id),
                    Session::Member(..) => Purpose::Relay(transfer.join_id),
                };
                if !self.requests.open(member, purpose, context.now) {
                    return Ok(RETRY_CUSTODY);
                }
                let query = NodeQuery::Transfer(Box::new(transfer));
                return Ok(Reply::Plan(Box::new(Plan {
                    nodes: vec![donor],
                    query,
                    completion: crate::observability::Completion::Acquisition(request),
                })));
            }
        }
        if self.restoring.is_some_and(|(p, _)| p == principal) {
            let source = CustodySource {
                holder: CustodySourceHolder::CustodyEntitlementId(entitlement),
            };
            let transfer = custody::transfer_request(key, principal, &request, source);
            // The leader's custodian asks again after its own pause.
            if session == Session::Local {
                let id = wanted.key_id;
                self.parked.retain(|_, p| {
                    p.session != session || p.request.scope_share().is_none_or(|s| s.key_id != id)
                });
            }
            self.parked.insert(
                transfer.join_id,
                Parked {
                    session,
                    request,
                    transfer: transfer.clone(),
                },
            );
            return Ok(Reply::Parked(Box::new(transfer)));
        }
        Ok(RETRY_CUSTODY)
    }

    /// One call of the root for one designated principal. It answers
    /// requests of earlier calls and learns which wait now.
    pub(crate) fn restore(
        &mut self,
        engine: &Engine,
        context: &Context<'_, impl Host>,
        local: &mut LocalCustodian,
        input: CustodyRestoreRequest,
        replies: &mut crate::engine_thread::Batch,
    ) -> Result<CustodyRestoreStatus> {
        let control = verified(engine);
        if input.control_head != control.control_head {
            return Err(Error::Stale);
        }
        crate::root::signed_by_root(
            &control.state,
            input.signer_id,
            &input.digest(&context.tenant),
            &input.signature,
        )?;
        let principal = input.principal_id;
        let node = engine.bound_node(principal).ok_or(Error::Denied)?;
        let entitlement = control::entitlement(&control.state, principal).ok_or(Error::Denied)?;
        let vault = node_keys(context.host, context.tenant)?;
        if self.restoring.is_some_and(|(p, _)| p != principal) {
            for (connection, id) in self.unpark() {
                let result = Ok(RETRY_CUSTODY);
                replies.push((connection, Message::Reply { id, result }));
            }
        }
        self.restoring = Some((principal, context.now + ROOT_PRESENCE));
        for answer in input.transfers {
            let Some(p) = self.parked.remove(&answer.join_id) else {
                continue;
            };
            match p.session {
                Session::Local => {
                    local.transferred(ROOT, p.transfer.custody.key.id, answer.transfer)
                }
                Session::Member(connection, id) => {
                    let reply = TransferReply {
                        donor: ROOT,
                        transfer: p.transfer,
                        request: p.request,
                        result: answer.transfer,
                    };
                    let result = self.transferred(engine, context, p.session, node, &vault, reply);
                    replies.push((connection, Message::Reply { id, result }));
                }
            }
        }
        let held = engine
            .latest::<Node>(node)?
            .and_then(|n| n.value)
            .and_then(|n| n.redacted.reported.key_material)
            .map(|report| match vault.suite {
                CustodySuite::Standard => report.private_keys,
                CustodySuite::Tdh2a => report.custodian_shares,
            })
            .unwrap_or_default();
        let wanted = auth::custodian::wanted(
            vault.suite,
            &entitlement.value,
            engine.records()?,
            engine.records()?,
        );
        let mut missing: Vec<_> = wanted
            .into_iter()
            .filter(|w| {
                w.key.public_key().is_some()
                    && !w.share.is_some_and(|(source, _)| match source.holder {
                        CustodySourceHolder::CustodyEntitlementId(_)
                        | CustodySourceHolder::LeaderAndStandbys(_) => held.contains(&w.key.id),
                        CustodySourceHolder::CustodianPairId(pair) => held.contains(&pair),
                    })
            })
            .map(|w| w.key.id)
            .collect();
        missing.sort_unstable();
        Ok(CustodyRestoreStatus {
            waiting: self.parked.values().map(|p| p.transfer.clone()).collect(),
            missing,
        })
    }

    pub(crate) fn transferred(
        &mut self,
        engine: &Engine,
        context: &Context<'_, impl Host>,
        session: Session,
        node: u64,
        node_keys: &NodeKeys,
        reply: TransferReply,
    ) -> Result<Reply> {
        let TransferReply {
            donor,
            transfer,
            request,
            result,
        } = reply;
        // A decision since the request may have moved the control head or
        // the entitlement of the principal.
        engine.check_key_request(node, &request.request)?;
        let wanted = request.scope_share().ok_or(Error::Denied)?;
        let key = key(engine, context.tenant, wanted.key_id, node_keys)?;
        if key != transfer.custody {
            return Err(Error::Denied);
        }
        // Only the answer of the root to a restore names no sender. A holder
        // names the principal of its node.
        let (h, sender) = if donor == ROOT {
            let h = Holder {
                source: transfer.source,
                public: key.key.public_key().ok_or(Error::Unavailable)?,
                pair: None,
                leader: None,
            };
            (h, None)
        } else {
            let h = Holder::remote(engine, node_keys, donor, &key)?.ok_or(Error::Unavailable)?;
            (h, seat(engine, donor)?.map(|(principal, _)| principal))
        };
        if h.source != transfer.source
            || result.transfer.sender != sender
            || result.transfer.signature.is_some() != sender.is_some()
        {
            return Err(Error::Denied);
        }
        let deadline = context.now + TIMEOUT;
        self.join(session, node, deadline, request, transfer, h, result)
    }

    #[allow(clippy::too_many_arguments)]
    fn join(
        &mut self,
        session: Session,
        node: u64,
        deadline: i64,
        request: AcquireRequest,
        transfer: TransferRequest,
        h: Holder,
        result: CustodyTransfer,
    ) -> Result<Reply> {
        let entitlement = request.scope_share().ok_or(Error::Denied)?.entitlement_id;
        let (leader, offer) = custody::join_offer(
            h.leader.as_deref(),
            transfer.custody,
            request.request.principal_id,
            &request,
            result,
        )
        .ok_or(Error::Request("invalid custody transfer"))?;
        self.active.insert(
            session,
            Attempt {
                node,
                entitlement,
                request: request.request,
                deadline,
                offer: Offer::Join(offer.clone()),
                leader,
            },
        );
        Ok(Reply::JoinOffer(Box::new(offer)))
    }

    pub(crate) fn confirm(
        &mut self,
        engine: &mut Engine,
        session: Session,
        node: u64,
        now: i64,
        vault: &NodeKeys,
        proof: Confirm,
    ) -> Result<Reply> {
        let attempt = self.active.remove(&session).ok_or(Error::Unavailable)?;
        if let Offer::Mint(m) = &attempt.offer {
            self.minting.remove(&m.terms.key_id);
        }
        if attempt.node != node || attempt.deadline <= now {
            return Err(Error::Denied);
        }
        let Attempt {
            entitlement,
            request,
            offer,
            leader,
            ..
        } = attempt;
        // The offer holds for the control head that the principal signed.
        // After a decision the principal signs again.
        engine.check_key_request(node, &request)?;
        let (key, pair, recovery) = match (offer, proof) {
            (Offer::Mint(m), Confirm::ConfirmMint(proof)) => {
                let evidence = proof.evidence().ok_or(Error::Denied)?;
                if evidence.offer != m {
                    return Err(Error::Denied);
                }
                let c = evidence.confirmation();
                let control = verified(engine);
                let recipient = control::custody_recipient(&control.state);
                let head = control.control_head;
                let (ctx, pair) =
                    custody::confirm_mint(&m, leader.as_ref(), &c, head).ok_or(Error::Denied)?;
                let recovery = auth::vault::mint_recovery(
                    &m,
                    recipient,
                    &ctx,
                    proof.recovery,
                    pair.as_ref(),
                    leader.as_ref(),
                )
                .ok_or(Error::Unavailable)?;
                (ctx.key, pair, Some((recovery, proof.write)))
            }
            (Offer::Join(j), Confirm::ConfirmJoin(c)) => {
                if !custody::accepts(&j, entitlement, &c, verified(engine).control_head) {
                    return Err(Error::Denied);
                }
                let pair = j.leader.map(|l| CustodianPair {
                    id: 0,
                    key_id: j.custody.key.id,
                    holder: Held::Entitlement(entitlement).into(),
                    leader_point: l.point,
                    leader_proof: l.proof,
                    custodian_point: c.custodian.point,
                    custodian_proof: c.custodian.proof,
                });
                (j.custody.key, pair, None)
            }
            _ => return Err(Error::Denied),
        };
        let point = leader.as_ref().map(custody::Share::public);
        if let Some(share) = leader {
            vault.keep(share)?;
        }
        let holder = Held::Entitlement(entitlement);
        let source = match engine.acquire_custody(now, node, holder, key, recovery, pair) {
            Ok(source) => source,
            Err(error) => {
                if let Some(point) = point {
                    vault.retire(point)?;
                }
                return Err(error);
            }
        };
        Ok(Reply::ConfirmedCustody(source))
    }
}
