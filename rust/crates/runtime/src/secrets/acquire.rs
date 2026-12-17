//! Negotiate one committed epoch. The session owns any tentative primary
//! material. Disconnect and timeout drop it without editing the key record.
use super::*;
use crate::RequestId;
use datamodel::protocols::messages::AcquireCustody as Confirm;
use std::collections::BTreeSet;

const TIMEOUT: i64 = 30_000;
const RETRY: u32 = 2_000;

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
    assignment: u64,
    deadline: i64,
    offer: Offer,
    primary: Option<custody::Share>,
}

#[derive(Debug, Default)]
pub(crate) struct Acquisitions {
    pub(crate) replicas: BTreeMap<Session, (i64, PrimaryMaterialRequest)>,
    active: BTreeMap<Session, Attempt>,
    minting: BTreeSet<u64>,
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
            .chain(self.replicas.values().map(|v| v.0))
            .min()
    }
    pub(crate) fn expire(&mut self, now: i64) {
        self.replicas.retain(|_, (deadline, _)| *deadline > now);
        self.retain(|_, a| a.deadline > now);
    }
    pub(crate) fn disconnect(&mut self, id: ConnectionId) {
        self.replicas
            .retain(|s, _| !matches!(s,Session::Member(c,_) if *c==id));
        self.retain(|s, _| !matches!(s, Session::Member(c, _) if *c == id));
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
        let vault = master(context.host, context.tenant)?;
        let master = vault.as_ref();
        let key = key(engine, context.tenant, request.key_id, master)?;
        let assignment = assigned(engine, node, &key)?.id;
        if assignment != request.assignment_id
            || (key.suite == CustodySuite::Tdh2a) != request.offset_seed.is_some()
        {
            return Err(Error::Denied);
        }
        let deadline = context.now + TIMEOUT;
        if key.key.public_key().is_none() {
            if self.minting.contains(&key.key.id) {
                return Ok(Reply::RetryCustody(RETRY));
            }
            let root_id = *engine
                .indexes()
                .laws
                .access
                .root_keys
                .first()
                .ok_or(Error::Unavailable)?;
            let root = engine.latest::<RootKey>(root_id)?.unwrap().value.unwrap();
            let (primary, mut offer) = custody::mint_offer(
                key,
                &root,
                engine.leader(),
                engine.head().unwrap().epoch,
                assignment,
            )
            .ok_or(Error::Unavailable)?;
            offer.signature = Some(NonEmptyBytes(
                master
                    .signer()
                    .sign(&offer.terms.digest())
                    .as_ref()
                    .to_vec(),
            ));
            self.minting.insert(offer.terms.key_id);
            self.active.insert(
                session,
                Attempt {
                    node,
                    assignment,
                    deadline,
                    offer: Offer::Mint(offer.clone()),
                    primary,
                },
            );
            return Ok(Reply::MintOffer(Box::new(offer)));
        }

        // The existing holder contributes only the encrypted transfer and
        // a fresh mask. Its private key never travels to the coordinator.
        if node != engine.leader()
            && let Some(h) = Holder::load(engine, master, engine.leader(), &key, None)?
            && let Some(share) = master.share(h.public)
        {
            let transfer = custody::transfer_request(key, node, &request, h.source);
            let result = share
                .transfer(&transfer)
                .ok_or(Error::Request("invalid transfer recipient"))?;
            return self.join(session, deadline, request, transfer, h, result);
        }
        // A stale report from one donor must not strand all later joins.
        // The requester uses a fresh recipient on every retry.
        let start = u64::from_le_bytes(request.recipient.public_key[..8].try_into().unwrap());
        let donors = members
            .keys()
            .copied()
            .filter(|&n| n != node && n != engine.leader());
        let count = donors.clone().count();
        for donor in donors
            .cycle()
            .skip(start as usize % count.max(1))
            .take(count)
        {
            if let Some(h) = Holder::remote(engine, master, donor, &key)? {
                let transfer = custody::transfer_request(key, node, &request, h.source);
                let query = NodeQuery::Transfer(Box::new(transfer));
                return Ok(Reply::Plan(Box::new(Plan {
                    nodes: vec![donor],
                    query,
                    completion: crate::observability::Completion::Acquisition(request),
                })));
            }
        }
        Ok(Reply::RetryCustody(RETRY))
    }

    pub(crate) fn transferred(
        &mut self,
        engine: &Engine,
        context: &Context<'_, impl Host>,
        session: Session,
        node: u64,
        master: &Master,
        reply: TransferReply,
    ) -> Result<Reply> {
        let TransferReply {
            donor,
            transfer,
            request,
            result,
        } = reply;
        let key = key(engine, context.tenant, request.key_id, master)?;
        if key != transfer.custody || assigned(engine, node, &key)?.id != request.assignment_id {
            return Err(Error::Denied);
        }
        let h = Holder::remote(engine, master, donor, &key)?.ok_or(Error::Unavailable)?;
        if h.source != transfer.source {
            return Err(Error::Denied);
        }
        self.join(session, context.now + TIMEOUT, request, transfer, h, result)
    }

    fn join(
        &mut self,
        session: Session,
        deadline: i64,
        request: AcquireRequest,
        transfer: TransferRequest,
        h: Holder,
        result: CustodyTransfer,
    ) -> Result<Reply> {
        let node = transfer.node;
        let (primary, offer) = custody::join_offer(
            h.primary.as_deref(),
            transfer.custody,
            node,
            &request,
            result,
        )
        .ok_or(Error::Request("invalid custody transfer"))?;
        self.active.insert(
            session,
            Attempt {
                node,
                assignment: request.assignment_id,
                deadline,
                offer: Offer::Join(offer.clone()),
                primary,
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
        vault: &Master,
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
            assignment,
            offer,
            primary,
            ..
        } = attempt;
        let (key, pair, recovery) = match (offer, proof) {
            (Offer::Mint(m), Confirm::ConfirmMint(proof)) => {
                let evidence = proof.evidence().ok_or(Error::Denied)?;
                if evidence.offer != m
                    || engine.head().unwrap().epoch != m.terms.leadership_epoch
                    || m.terms.leader != engine.leader()
                {
                    return Err(Error::Denied);
                }
                let c = evidence.confirmation();
                let root = engine
                    .latest::<RootKey>(m.terms.root_id)?
                    .and_then(|v| v.value)
                    .ok_or(Error::Unavailable)?;
                let (ctx, pair) = custody::confirm_mint(&m, primary.as_ref(), assignment, &c)
                    .ok_or(Error::Denied)?;
                let recovery = auth::vault::mint_recovery(
                    &m,
                    &root,
                    &ctx,
                    proof.recovery,
                    pair.as_ref(),
                    primary.as_ref(),
                )
                .ok_or(Error::Unavailable)?;
                (ctx.key, pair, Some((recovery, proof.write)))
            }
            (Offer::Join(j), Confirm::ConfirmJoin(c)) => {
                if !custody::accepts(&j, assignment, &c) {
                    return Err(Error::Denied);
                }
                let pair = j.primary.map(|p| CustodianPair {
                    id: 0,
                    key_id: j.custody.key.id,
                    assignment_id: assignment,
                    primary_point: p.point,
                    primary_proof: p.proof,
                    custodian_point: c.custodian.point,
                    custodian_proof: c.custodian.proof,
                });
                (j.custody.key, pair, None)
            }
            _ => return Err(Error::Denied),
        };
        let point = primary.as_ref().map(custody::Share::public);
        if let Some(p) = primary {
            vault.keep(p)?;
        }
        let source = match engine.acquire_custody(now, node, assignment, key, recovery, pair) {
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
