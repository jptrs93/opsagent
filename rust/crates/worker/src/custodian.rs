//! Custody reads the unredacted fields of core mutations.
//! Private bytes stay in the local store.
use crate::{Result, now, session::author_time, store::Store};
use client::{ClusterClient, payload::*};
use custody::{Receiver, Recipient, Share};
use datamodel::{
    Record,
    entities::core::*,
    operations::{EntityType as T, Mutation},
    partitions::unredacted,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock},
};
use worker_store::{Batch, series::MATERIAL};

#[derive(PartialEq)]
pub(crate) enum State {
    Unassigned,
    Missing {
        retry_at: tokio::time::Instant,
        after: u64,
    },
    Ready,
}

impl State {
    // An unavailable donor for older keys must not block new mints.
    // The store returns keys in ID order. Resume after the last attempt
    // and wrap once we reach the end of the outstanding keys.
    fn batch(&self, missing: &mut Vec<CustodialKey>) {
        if let Self::Missing { after, .. } = self {
            let start = missing.partition_point(|k| k.id <= *after);
            missing.rotate_left(start);
        }
        // A mint or threshold join publishes a block before its receipt.
        // Leave room for other updates on Connect until we drain it again.
        missing.truncate(client::MAX_BUFFERED_MESSAGES / 2);
    }
}

fn nothing() -> KeyMaterialStatus {
    KeyMaterialStatus {
        guard_keys: vec![],
        private_keys: vec![],
        leader_shares: vec![],
        custodian_shares: vec![],
    }
}

struct Held {
    key: CustodyKeyContext,
    source: CustodySource,
    /// The principal of the entitlement that the share is held by.
    author: u32,
    share: Share,
}
#[derive(Clone, Default)]
pub(crate) struct Custodian {
    // The live subscription and reverse exchanges consult the same state.
    // The session sets it once the replay has reached the control that the
    // store verified.
    pub(crate) history: Arc<OnceLock<(u64, crate::subscription::SharedVerifier)>>,
    held: Arc<Mutex<BTreeMap<u64, Arc<Held>>>>,
    signer: Arc<OnceLock<auth::node::Signer>>,
}

impl Store {
    /// The key and the sealed share of a stored row.
    fn material(row: &[u8]) -> Result<(CustodyKeyContext, &[u8])> {
        let (len, body) = row
            .split_first_chunk::<4>()
            .ok_or("missing custody context length")?;
        let (context, sealed) = body
            .split_at_checked(u32::from_be_bytes(*len) as usize)
            .ok_or("truncated custody context")?;
        let context =
            CustodyKeyContext::decode(context).map_err(|_| "invalid local custody context")?;
        Ok((context, sealed))
    }
    fn restore(
        &self,
        machine: &[u8; 32],
        suite: CustodySuite,
        key: &CustodialKey,
        (source, author): (CustodySource, u32),
        point: [u8; 32],
    ) -> Result<Option<Held>> {
        let Some(row) = self.db.get(MATERIAL, &key.id.to_be_bytes())? else {
            return Ok(None);
        };
        let (context, sealed) = Self::material(&row)?;
        if &context.key != key || context.suite != suite {
            return Ok(None);
        }
        let Some(share) = Share::open_local(machine, &context, sealed) else {
            return Ok(None);
        };
        Ok((share.public() == point).then_some(Held {
            key: context,
            source,
            author,
            share,
        }))
    }
    fn prune_material(&self, keep: impl Fn(u64) -> bool) -> Result<()> {
        let mut tx = Batch::default();
        for key in self.db.keys(MATERIAL, &[])? {
            let id = u64::from_be_bytes(key.as_slice().try_into()?);
            if !keep(id) {
                tx.delete(MATERIAL, key);
            }
        }
        self.db.commit(tx)?;
        Ok(())
    }
}

impl Custodian {
    /// Drops the keys that the verified decisions let this node no longer
    /// hold. A node with no custody records does so too, which follows its
    /// decisions and no key. Returns true when the record of the node still
    /// states material that a node with no entitlement does not hold.
    pub(crate) fn withdraw(
        &self,
        store: &mut Store,
        stated: Option<KeyMaterialStatus>,
    ) -> Result<bool> {
        let state = &store.control()?.state;
        let selectors = control::principal_by_key(state, &store.seed.principal_key())
            .and_then(|principal| control::entitlement(state, principal.id))
            .map_or(&[][..], |entry| &entry.value.selectors);
        let covers = |key: &CustodyKeyContext| control::covers(selectors, &key.key.scope.kind);
        self.held.lock().unwrap().retain(|_, h| covers(&h.key));
        let mut tx = Batch::default();
        for id in store.db.keys(MATERIAL, &[])? {
            let row = store.db.get(MATERIAL, &id)?.expect("a listed key");
            if !covers(&Store::material(&row)?.0) {
                tx.delete(MATERIAL, id);
            }
        }
        store.db.commit(tx)?;
        let none = nothing();
        let stale = selectors.is_empty() && stated.is_some_and(|stated| stated != none);
        if stale {
            store.inventory = Some(none);
        }
        Ok(stale)
    }

    pub(crate) async fn reconcile(
        &self,
        client: &ClusterClient,
        store: &mut Store,
        state: &State,
    ) -> Result<State> {
        let control = store.control()?.clone();
        let bound = store
            .custody_records::<unredacted::Node>(T::Node)?
            .into_iter()
            .find(|n| {
                matches!(
                    n.status,
                    NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
                )
            })
            .and_then(|n| n.principal_id);
        let seat = control::principal_by_key(&control.state, &store.seed.principal_key())
            .filter(|principal| bound == Some(principal.id))
            .and_then(|principal| control::entitlement(&control.state, principal.id));
        let signer = self.signer.get_or_init(|| store.seed.signer());
        let mut report = nothing();
        let Some(entitlement) = seat.map(|entry| &entry.value) else {
            self.held.lock().unwrap().clear();
            store.prune_material(|_| false)?;
            store.inventory = Some(report);
            return Ok(State::Unassigned);
        };
        let principal = entitlement.principal_id;
        let suite = store
            .custody_records::<unredacted::SystemConfig>(T::SystemConfig)?
            .first()
            .ok_or("missing custody configuration")?
            .custody_suite;
        let machine = store.seed.machine_key();
        // Stop using all retired pairs before starting any network I/O.
        let mut retained = BTreeMap::new();
        let mut missing = vec![];
        let keys = store.custody_records::<CustodialKey>(T::CustodialKey)?;
        let pairs = store.custody_records::<CustodianPair>(T::CustodianPair)?;
        for auth::custodian::Wanted { key, share } in
            auth::custodian::wanted(suite, entitlement, keys, pairs)
        {
            if let Some((source, point)) = share {
                if let Some(h) = self.held.lock().unwrap().get(&key.id).cloned()
                    && h.source == source
                    && h.key.key == key
                {
                    retained.insert(key.id, h);
                    continue;
                }
                if let Some(h) = store.restore(&machine, suite, &key, (source, principal), point)? {
                    retained.insert(key.id, Arc::new(h));
                    continue;
                }
            }
            missing.push(key);
        }
        let count = retained.len() + missing.len();
        {
            let mut active = self.held.lock().unwrap();
            *active = retained;
            // The proof of a mint can be on its way to the leader, and the
            // next block then establishes the key of this row.
            let pending = |id| {
                missing
                    .iter()
                    .any(|key| key.id == id && key.public_key().is_none())
            };
            store.prune_material(|id| active.contains_key(&id) || pending(id))?;
        }
        use client::msg::AcquireCustody as M;
        let mut retry_ms = 2_000;
        state.batch(&mut missing);
        for key in &missing {
            let seat = auth::custodian::Seat {
                cluster: control.cluster_id,
                principal,
                node: store.node,
                suite,
                entitlement: entitlement.id,
                key,
            };
            let receiver = Receiver::new().ok_or("custody recipient generation failed")?;
            let mut request = seat
                .request(&receiver, control.control_head, signer)
                .ok_or("acquisition request failed")?;
            let jitter = u32::from(request.request.recipient.0[0]);
            let mut exchange = client.acquire_custody(request.clone())?;
            let (share, context, proof) = match exchange.next().await? {
                M::Mint(offer) => {
                    let (share, context, proof) =
                        seat.mint(&offer, &control, author_time(), signer)?;
                    (share, context, M::ConfirmMint(proof))
                }
                // The establishment by another holder has not reached the
                // replay of this node. The next pass reads the key.
                M::Join(_) if key.public_key().is_none() => continue,
                M::Join(offer) => {
                    let (share, confirmation) =
                        seat.join(&receiver, &request, &offer, &control.state)?;
                    (share, offer.custody, M::ConfirmJoin(confirmation))
                }
                M::RetryAfter(delay) => {
                    retry_ms = delay + jitter;
                    continue;
                }
                // A stale request names a control head that the leader has
                // moved past. The next pass signs under the new one.
                M::Refused(f)
                    if matches!(
                        f.reason,
                        Reason::Unavailable | Reason::Busy | Reason::Conflict | Reason::Stale
                    ) =>
                {
                    continue;
                }
                M::Refused(f) => return Err(client::Error::from(f).into()),
                _ => return Err("unexpected acquisition negotiation".into()),
            };
            if let Some(seed) = &mut request.offset_seed {
                seed.fill(0);
            }
            // A lost receipt is resolved by comparing the persisted point with
            // the committed key or pair during the next reconciliation.
            let sealed = share
                .seal_local(&machine, &context)
                .ok_or("cannot persist custody")?;
            let encoded = context.encoded();
            let mut row = u32::try_from(encoded.len())?.to_be_bytes().to_vec();
            row.extend(encoded);
            row.extend_from_slice(&sealed);
            store.db.put(MATERIAL, key.id.to_be_bytes(), row)?;
            exchange.send(proof)?;
            let source = match exchange.next().await? {
                M::Acquired(source) => source,
                // The next pass makes other proofs. They are over the control
                // head that the node holds then.
                M::Refused(f) => {
                    log::warn!(
                        target: "opendeploy",
                        "The leader refused custody of key {}: {:?} {}", key.id, f.reason, f.detail
                    );
                    continue;
                }
                _ => return Err("expected custody receipt".into()),
            };
            self.held.lock().unwrap().insert(
                key.id,
                Arc::new(Held {
                    key: context,
                    source,
                    author: principal,
                    share,
                }),
            );
        }
        let active = self.held.lock().unwrap();
        for (&id, held) in active.iter() {
            match held.source.holder {
                CustodySourceHolder::CustodyEntitlementId(_) => report.private_keys.push(id),
                CustodySourceHolder::CustodianPairId(pair) => report.custodian_shares.push(pair),
                CustodySourceHolder::LeaderAndStandbys(_) => {
                    unreachable!("a worker holds its keys by its entitlement")
                }
            }
        }
        report.custodian_shares.sort_unstable();
        store.inventory = Some(report);
        Ok(if active.len() == count {
            State::Ready
        } else {
            State::Missing {
                after: missing.last().unwrap().id,
                retry_at: tokio::time::Instant::now()
                    + std::time::Duration::from_millis(retry_ms.into()),
            }
        })
    }

    fn held(&self, key: &CustodyKeyContext, source: CustodySource) -> Option<Arc<Held>> {
        self.held
            .lock()
            .unwrap()
            .get(&key.key.id)
            .filter(|h| h.source == source && &h.key == key)
            .cloned()
    }

    pub(crate) fn input(
        &self,
        recipient: &Recipient,
        request: &ReleaseRequest,
        input: LocalInput,
    ) -> Option<Vec<u8>> {
        let (node, verifier) = self.history.get()?;
        if request.context.requester != Requester::Node || request.context.requester_id != *node {
            return None;
        }
        let h = self.held(&input.parts.custody, input.source)?;
        let state = {
            let verifier = verifier.lock().unwrap();
            verifier
                .check_contribution(*node, now(), request, input.source, &input.parts)
                .ok()?;
            verifier.control()?.state.clone()
        };
        recipient.open_input(
            request.context.clone(),
            input,
            &h.share,
            |key, c, digest| auth::custodian::signed_contribution(&state, key, c, digest, None),
        )
    }

    pub(crate) fn transfer(&self, call: &TransferRequest) -> Option<CustodyTransfer> {
        let holder = self.held(&call.custody, call.source)?;
        let (_, verifier) = self.history.get()?;
        let verifier = verifier.lock().unwrap();
        verifier.transfer_admission(&call.request).ok()?;
        let control = verifier.control()?;
        let admission = auth::custodian::Admission {
            control_head: control.control_head,
            state: &control.state,
            key: &holder.key,
        };
        auth::custodian::transfer(
            &holder.share,
            call,
            &admission,
            holder.author,
            self.signer.get()?,
        )
    }

    pub(crate) fn contribute(&self, call: &ContributionRequest) -> Option<ReleaseContribution> {
        if call.request.context.purpose != ReleasePurpose::SessionReveal {
            return None;
        }
        let h = self.held(&call.parts.custody, call.source)?;
        let (node, verifier) = self.history.get()?;
        verifier
            .lock()
            .unwrap()
            .check_contribution(*node, now(), &call.request, call.source, &call.parts)
            .ok()?;
        let signer = self.signer.get()?;
        h.share.contribute(
            ShareRole::Custodian,
            h.source,
            h.author,
            &call.request,
            &call.parts,
            |digest| signer.sign(digest).as_ref().try_into().unwrap(),
        )
    }

    pub(crate) fn rewrap(
        &self,
        store: &Store,
        request: &RewrapRequest,
    ) -> std::result::Result<ProposedWrite, Failure> {
        let decline = |reason, detail: &str| Failure {
            reason,
            detail: detail.into(),
        };
        let control = store
            .control()
            .map_err(|_| decline(Reason::Unavailable, "no verified control state"))?;
        let recipient = control::custody_recipient(&control.state);
        if request.recipient != WrappingKeyRef::from(recipient) {
            return Err(decline(
                Reason::Stale,
                "not the custody recipient of the control state of this node",
            ));
        }
        let missing = || decline(Reason::Missing, "this node does not hold the key");
        let held = self
            .held
            .lock()
            .unwrap()
            .get(&request.custody.key.id)
            .filter(|h| h.key == request.custody)
            .cloned()
            .ok_or_else(missing)?;
        let pair = match &request.pair {
            Some(asked) => Some(
                store
                    .custody_records::<CustodianPair>(T::CustodianPair)
                    .map_err(|_| decline(Reason::Unavailable, "custody records unavailable"))?
                    .into_iter()
                    .find(|pair| pair.id == asked.pair_id)
                    .ok_or_else(missing)?,
            ),
            None => None,
        };
        let leader_share = request
            .pair
            .as_ref()
            .map(|p| p.wrapped_leader_share.clone());
        let copy = custody::recovery_copy(
            recipient,
            &held.key,
            &held.share,
            pair.as_ref().zip(leader_share),
        )
        .ok_or_else(missing)?;
        let mut write = crate::session::write(
            store.node,
            datamodel::operation_id::cluster::REWRAP_CUSTODY,
            Mutation::Create(copy.into()),
        );
        auth::authority::NodeSigner::new(control.cluster_id, &store.seed)
            .sign(&mut write, None)
            .expect("a write of the node with no session");
        Ok(write)
    }
}

#[test]
fn offline_donors_do_not_starve_later_keys() {
    let n = client::MAX_BUFFERED_MESSAGES as u64 / 2;
    let mut keys: Vec<_> = (1..=n + 1)
        .map(|id| CustodialKey {
            id,
            scope: datamodel::custody::Scope::Space(SpaceNumber(id)).into(),
            epoch: PositiveU64(1),
            state: CustodialKeyState::Pending(Pending {}),
        })
        .collect();
    let mut first = keys.clone();
    State::Ready.batch(&mut first);
    assert_eq!(first.len() as u64, n);
    State::Missing {
        after: first.last().unwrap().id,
        retry_at: tokio::time::Instant::now(),
    }
    .batch(&mut keys);
    assert_eq!(keys[0].id, n + 1);
    assert_eq!(keys[1].id, 1);
}
