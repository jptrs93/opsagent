use super::*;
use auth::custodian::Seat;
use datamodel::{operation_id::cluster, protocols::messages::AcquireCustody as Confirm};
use std::collections::{BTreeSet, VecDeque};

const RETRY: i64 = 2_000;

/// What the engine asks of a connected holder: a transfer for the
/// custodian of the leader, or the copy of a share for the custody
/// recipient.
#[derive(Debug)]
pub(crate) struct Ask {
    pub(crate) member: ConnectionId,
    pub(crate) node: u64,
    pub(crate) purpose: Purpose,
    pub(crate) query: NodeQuery,
}

#[derive(Debug)]
struct Waiting {
    recipient: custody::Receiver,
    request: AcquireRequest,
    transfer: TransferRequest,
    donor: u64,
    deadline: i64,
}

/// The leader's custodian. It takes the same offers as a
/// custodian on a worker, by a call to the coordinator in place of an
/// exchange, and keeps its shares in the vault. One key moves in a turn.
#[derive(Default, Debug)]
pub(crate) struct LocalCustodian {
    /// The principal of the leader and its entitlement.
    seat: Option<(u32, EntitlementEntry)>,
    missing: BTreeSet<u64>,
    queue: VecDeque<u64>,
    /// The keys of this pass whose holders had no place for a request.
    parked: Vec<u64>,
    retry_at: i64,
    waiting: BTreeMap<u64, Waiting>,
    arrived: VecDeque<(u64, u64, CustodyTransfer)>,
    report: bool,
    /// A reserved epoch of the leader scope, which the leader mints alone.
    leader_scope: Option<CustodialKey>,
    /// The reserved guard version that the leader establishes.
    guard: Option<GuardKey>,
}

/// The leader signs the inventory of its vault as the current leader principal.
pub fn report_inventory(
    engine: &mut Engine,
    tenant: TenantId,
    vault: &NodeKeys,
    now: i64,
) -> Result<()> {
    let Some((principal, change)) = engine.inventory_report(now, |keys, pairs, guards| {
        vault.inventory(keys, pairs, guards)
    })?
    else {
        return Ok(());
    };
    let mut write = ProposedWrite {
        signing_context_hint: None,
        header: ProposalHeader {
            author_kind: datamodel::block::AuthorKind::ControlPrincipal,
            author: u64::from(principal),
            session: None,
            author_time: now,
            operation_id: cluster::REPORT_INVENTORY,
            nonce: ProposedWrite::fresh_nonce(),
        },
        mutations: vec![change.clone().into()],
        signature: None,
    };
    crate::NodeSigner::local(tenant, vault)
        .sign(&mut write, None)
        .ok_or(Error::Unavailable)?;
    engine.submit(
        now,
        Caller::ControlPrincipal(principal),
        engine::Operation {
            signing_context_hint: None,
            header: write.header.into(),
            changes: vec![change.into()],
            signature: write.signature,
        },
    )?;
    Ok(())
}

impl LocalCustodian {
    pub(crate) fn resume(&mut self, engine: &Engine, vault: &NodeKeys) -> Result<()> {
        self.seat = seat(engine, engine.leader_route())?;
        self.leader_scope = leader::pending(engine)?;
        self.guard = engine.pending_guard_key()?;
        self.missing.clear();
        if let Some((_, entitlement)) = &self.seat {
            let wanted = auth::custodian::wanted(
                vault.suite,
                &entitlement.value,
                engine.records()?,
                engine.records()?,
            );
            for w in wanted
                .into_iter()
                .filter(|w| engine.live_scope(w.key.scope()))
            {
                if w.share
                    .is_none_or(|(_, point)| vault.share(point).is_none())
                {
                    self.missing.insert(w.key.id);
                }
            }
        }
        self.waiting.retain(|key, _| self.missing.contains(key));
        self.pass();
        // A leader without a custody entitlement still holds guard keys.
        // A TDH2a mint can create its inventory before it reports them.
        self.report |= self.seat.is_some();
        if !self.report
            && let Some(report) = engine.reported_material(engine.leader_route())?
        {
            self.report =
                report.guard_keys != vault.inventory(&[], &[], &engine.records()?).guard_keys;
        }
        Ok(())
    }

    fn pass(&mut self) {
        self.parked.clear();
        self.queue = self
            .missing
            .iter()
            .filter(|key| !self.waiting.contains_key(key))
            .copied()
            .collect();
    }

    /// A member came or left, or has a place for a request again.
    pub(crate) fn wake(&mut self) {
        self.queue.extend(self.parked.drain(..));
    }

    /// A pass over the missing keys starts when the last one has ended
    /// and its pause is over.
    pub(crate) fn ready(&mut self, now: i64) -> bool {
        if self.queue.is_empty() && !self.missing.is_empty() && now >= self.retry_at {
            self.waiting.retain(|_, w| w.deadline > now);
            self.pass();
            self.retry_at = now + RETRY;
        }
        self.report
            || self.leader_scope.is_some()
            || self.guard.is_some()
            || !self.arrived.is_empty()
            || !self.queue.is_empty()
    }

    pub(crate) fn deadline(&self) -> Option<i64> {
        (self.queue.is_empty() && !self.missing.is_empty()).then_some(self.retry_at)
    }

    pub(crate) fn published(
        &mut self,
        engine: &Engine,
        vault: &NodeKeys,
        changes: &crate::EntityChanges,
    ) -> Result<()> {
        use engine::series::{CONTROL_WRITE, CUSTODIAL_KEY, CUSTODIAN_PAIR, GUARD_KEY, SPACE};
        if changes.contains_key(&GUARD_KEY) {
            self.guard = engine.pending_guard_key()?;
            self.report = true;
        }
        if [CONTROL_WRITE, CUSTODIAL_KEY, CUSTODIAN_PAIR, SPACE]
            .iter()
            .any(|series| changes.contains_key(series))
        {
            let before = self.seat.clone();
            self.resume(engine, vault)?;
            self.report |= before != self.seat;
        }
        Ok(())
    }

    pub(crate) fn transferred(&mut self, donor: u64, key: u64, transfer: CustodyTransfer) {
        self.arrived.push_back((donor, key, transfer));
    }

    pub(crate) fn run(
        &mut self,
        engine: &mut Engine,
        context: &Context<'_, impl Host>,
        server: &mut Acquisitions,
        members: &BTreeMap<u64, ConnectionId>,
        asks: &mut VecDeque<Ask>,
    ) -> Result<()> {
        let vault = node_keys(context.host, context.tenant)?;
        if let Some(pending) = self.leader_scope.take() {
            let control = verified(engine).clone();
            leader::mint(
                engine,
                context.tenant,
                &vault,
                &control,
                pending,
                context.now,
            )?;
            self.report = true;
        }
        if let Some(pending) = self.guard.take() {
            let commitment = vault.generate_guard(pending.version)?;
            let recipient = control::guard_recipient(&verified(engine).state);
            let copy = vault
                .guard_copy(&context.tenant, pending.version, recipient)
                .ok_or(Error::Unavailable)?;
            engine.establish_guard_key(context.now, pending.id, commitment, copy)?;
            self.report = true;
        }
        let acquired = if let Some((donor, key, transfer)) = self.arrived.pop_front() {
            self.join(engine, context, server, &vault, donor, key, transfer)
        } else if let Some(key) = self.next(engine, context, server, members, &vault)? {
            self.acquire(engine, context, server, members, &vault, key, asks)
        } else {
            Ok(None)
        };
        server.release(Session::Local);
        if let Some(key) = acquired? {
            self.missing.remove(&key);
            self.report = true;
        }
        if std::mem::take(&mut self.report)
            && let Err(error) = report_inventory(engine, context.tenant, &vault, context.now)
        {
            if !crate::dispatch::refusal(&error) {
                return Err(error);
            }
            log::warn!(target: "opendeploy",
                "Refused key inventory report of the leader: tenant {}: {error}",
                hex::encode(context.tenant)
            );
        }
        Ok(())
    }

    fn next(
        &mut self,
        engine: &Engine,
        context: &Context<'_, impl Host>,
        server: &Acquisitions,
        members: &BTreeMap<u64, ConnectionId>,
        vault: &NodeKeys,
    ) -> Result<Option<u64>> {
        while let Some(id) = self.queue.pop_front() {
            let key = key(engine, context.tenant, id, vault)?;
            let minted = key.key.public_key().is_some();
            if !minted || !server.busy(engine, vault, members, engine.leader(), &key)? {
                return Ok(Some(id));
            }
            self.parked.push(id);
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn acquire(
        &mut self,
        engine: &mut Engine,
        context: &Context<'_, impl Host>,
        server: &mut Acquisitions,
        members: &BTreeMap<u64, ConnectionId>,
        vault: &NodeKeys,
        id: u64,
        asks: &mut VecDeque<Ask>,
    ) -> Result<Option<u64>> {
        let (Some((principal, entitlement)), Some(key)) = (
            &self.seat,
            engine.latest::<CustodialKey>(id)?.and_then(|v| v.value),
        ) else {
            return Ok(None);
        };
        let node = engine.leader();
        let seat = Seat {
            cluster: context.tenant,
            principal: *principal,
            suite: vault.suite,
            entitlement: entitlement.value.id,
            key: &key,
        };
        let recipient = custody::Receiver::new().ok_or(Error::Unavailable)?;
        let request = seat
            .request(&recipient, verified(engine).control_head, &vault.signer())
            .ok_or(Error::Unavailable)?;
        let offer = server.acquire(
            engine,
            context,
            members,
            Session::Local,
            node,
            request.clone(),
        );
        match offer {
            Ok(Reply::MintOffer(offer)) => {
                let (share, _, proof) = seat
                    .mint(&offer, verified(engine), context.now, &vault.signer())
                    .map_err(Error::Host)?;
                vault.keep(share)?;
                server.confirm(
                    engine,
                    Session::Local,
                    node,
                    context.now,
                    vault,
                    Confirm::ConfirmMint(proof),
                )?;
                Ok(Some(id))
            }
            Ok(Reply::Plan(plan)) => {
                let NodeQuery::Transfer(transfer) = &plan.query else {
                    unreachable!()
                };
                let donor = plan.nodes[0];
                self.waiting.insert(
                    id,
                    Waiting {
                        recipient,
                        request,
                        transfer: (**transfer).clone(),
                        donor,
                        deadline: context.now + TIMEOUT,
                    },
                );
                asks.push_back(Ask {
                    member: members[&donor],
                    node: donor,
                    purpose: Purpose::Transfer(id),
                    query: plan.query,
                });
                Ok(None)
            }
            Ok(Reply::Parked(transfer)) => {
                self.waiting.insert(
                    id,
                    Waiting {
                        recipient,
                        request,
                        transfer: *transfer,
                        donor: super::acquire::ROOT,
                        deadline: context.now + TIMEOUT,
                    },
                );
                Ok(None)
            }
            // No holder of the key is connected, or its root is not there yet.
            Ok(Reply::RetryCustody(_)) | Err(Error::Unavailable) => Ok(None),
            Ok(_) => unreachable!(),
            Err(error) => Err(error),
        }
    }

    // A holder that left, a pair that was replaced or a transfer that does
    // not open ends this attempt. The next pass asks again.
    #[allow(clippy::too_many_arguments)]
    fn join(
        &mut self,
        engine: &mut Engine,
        context: &Context<'_, impl Host>,
        server: &mut Acquisitions,
        vault: &NodeKeys,
        donor: u64,
        id: u64,
        result: CustodyTransfer,
    ) -> Result<Option<u64>> {
        let Some(w) = self.waiting.remove(&id).filter(|w| w.donor == donor) else {
            return Ok(None);
        };
        let (Some((principal, entitlement)), Some(key)) = (
            &self.seat,
            engine.latest::<CustodialKey>(id)?.and_then(|v| v.value),
        ) else {
            return Ok(None);
        };
        let node = engine.leader();
        let seat = Seat {
            cluster: context.tenant,
            principal: *principal,
            suite: vault.suite,
            entitlement: entitlement.value.id,
            key: &key,
        };
        let reply = TransferReply {
            donor,
            transfer: w.transfer,
            request: w.request.clone(),
            result,
        };
        let Ok(Reply::JoinOffer(offer)) =
            server.transferred(engine, context, Session::Local, node, vault, reply)
        else {
            return Ok(None);
        };
        let state = &verified(engine).state;
        let Ok((share, confirmation)) = seat.join(&w.recipient, &w.request, &offer, state) else {
            return Ok(None);
        };
        vault.keep(share)?;
        server.confirm(
            engine,
            Session::Local,
            node,
            context.now,
            vault,
            Confirm::ConfirmJoin(confirmation),
        )?;
        Ok(Some(id))
    }
}
