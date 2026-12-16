//! Custody uses only the shared, unredacted part of core history.
//! Private bytes stay in the local store.
use crate::{Result, now, store::Store};
use application::{Credential, local::persist};
use client::{ClusterClient, payload::*};
use custody::{Recipient, Share};
use datamodel::{Record, entities::core::*, operations::EntityType as T, partitions::unredacted};
use rusqlite::{OptionalExtension, params};
use std::{
    collections::BTreeMap,
    fs,
    sync::{Arc, Mutex},
};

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

struct Held {
    key: CustodyKeyContext,
    source: CustodySource,
    share: Share,
}
#[derive(Clone, Default)]
pub(crate) struct Custodian {
    held: Arc<Mutex<BTreeMap<u64, Arc<Held>>>>,
    recipients: Arc<Mutex<BTreeMap<u64, CustodyAssignment>>>,
}

impl Store {
    fn machine_key(&self) -> Result<Credential> {
        if self.custody_path.try_exists()? {
            return Ok(Credential(fs::read(&self.custody_path)?));
        }
        let key = Credential::generate().map_err(|_| "custody storage key generation failed")?;
        persist(&self.custody_path, &key.0)?;
        Ok(key)
    }
    fn restore(
        &self,
        machine: &[u8; 32],
        suite: CustodySuite,
        key: &CustodialKey,
        source: CustodySource,
        point: [u8; 32],
    ) -> Result<Option<Held>> {
        let row: Option<(Vec<u8>, Vec<u8>)> = self
            .db
            .query_row(
                "SELECT context,sealed FROM custody_material WHERE node=? AND id=?",
                params![self.node, key.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((context, sealed)) = row else {
            return Ok(None);
        };
        let context =
            CustodyKeyContext::decode(&context).map_err(|_| "invalid local custody context")?;
        if &context.key != key || context.suite != suite {
            return Ok(None);
        }
        let Some(share) = Share::open_local(machine, &context, &sealed) else {
            return Ok(None);
        };
        Ok((share.public() == point).then_some(Held {
            key: context,
            source,
            share,
        }))
    }
    fn prune_material(&self, keys: &BTreeMap<u64, Arc<Held>>) -> Result<()> {
        let mut q = self
            .db
            .prepare("SELECT id FROM custody_material WHERE node=?")?;
        let ids = q
            .query_map([self.node], |r| r.get::<_, u64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            if !keys.contains_key(&id) {
                self.db.execute(
                    "DELETE FROM custody_material WHERE node=? AND id=?",
                    params![self.node, id],
                )?;
            }
        }
        Ok(())
    }
}

impl Custodian {
    pub(crate) async fn reconcile(
        &self,
        client: &ClusterClient,
        store: &mut Store,
        state: &State,
    ) -> Result<State> {
        let member = store
            .custody_records::<unredacted::Node>(T::Node)?
            .into_iter()
            .any(|n| {
                matches!(
                    n.status,
                    NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
                )
            });
        let assignments = store.custody_records::<CustodyAssignment>(T::CustodyAssignment)?;
        let assignment = assignments
            .iter()
            .find(|a| member && a.holder == CustodyAssignmentHolder::NodeId(store.node))
            .cloned();
        *self.recipients.lock().unwrap() = assignments.into_iter().map(|a| (a.id, a)).collect();
        let mut report = KeyMaterialStatus {
            private_keys: vec![],
            custodian_shares: vec![],
            primary_shares: vec![],
            machine_slots: vec![],
        };
        let Some(a) = assignment else {
            self.held.lock().unwrap().clear();
            store.prune_material(&BTreeMap::new())?;
            store.inventory = Some(report);
            if store.custody_path.try_exists()? {
                fs::remove_file(&store.custody_path)?;
            }
            return Ok(State::Unassigned);
        };
        let suite = store
            .custody_records::<unredacted::SystemConfig>(T::SystemConfig)?
            .first()
            .ok_or("missing custody configuration")?
            .custody_suite;
        let pairs: BTreeMap<_, _> = store
            .custody_records::<CustodianPair>(T::CustodianPair)?
            .into_iter()
            .filter(|p| p.assignment_id == a.id)
            .map(|p| (p.key_id, p))
            .collect();
        let secret = store.machine_key()?;
        let machine = secret.0.as_slice().try_into()?;
        // Stop using all retired pairs before starting any network I/O.
        let mut retained = BTreeMap::new();
        let mut missing = vec![];
        for key in store.custody_records::<CustodialKey>(T::CustodialKey)? {
            if !a.covers(key.space_id) {
                continue;
            }
            let expected = match suite {
                CustodySuite::Standard => key
                    .public_key()
                    .map(|p| (CustodySource::CustodyAssignmentId(a.id), p)),
                CustodySuite::Tdh2a => pairs
                    .get(&key.id)
                    .map(|p| (CustodySource::CustodianPairId(p.id), p.custodian_point)),
            };
            if let Some((source, point)) = expected {
                if let Some(h) = self.held.lock().unwrap().get(&key.id).cloned()
                    && h.source == source
                    && h.key.key == key
                {
                    retained.insert(key.id, h);
                    continue;
                }
                if let Some(h) = store.restore(machine, suite, &key, source, point)? {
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
            store.prune_material(&active)?;
        }
        use client::msg::AcquireCustody as M;
        let mut retry_ms = 2_000;
        state.batch(&mut missing);
        for key in &missing {
            let recipient = Recipient::new().ok_or("custody recipient generation failed")?;
            let mut request = recipient
                .join(a.id, key.id, suite)
                .ok_or("acquisition request failed")?;
            let jitter = u32::from(request.recipient.public_key[0]);
            let mut exchange = client.acquire_custody(request.clone())?;
            let (share, context, proof) = match exchange.next().await? {
                M::Mint(offer)
                    if offer.terms.key_id == key.id
                        && offer.terms.suite == suite
                        && offer.terms.assignment_id == a.id
                        && offer.terms.key_epoch == key.epoch
                        && offer.terms.space_id == key.space_id =>
                {
                    let root = store
                        .custody_records::<RootKey>(T::RootKey)?
                        .into_iter()
                        .find(|r| r.id == offer.terms.root_id)
                        .ok_or("missing mint recovery root")?;
                    let controls = store.custody_records::<ControlRecord>(T::ControlRecord)?;
                    let current = &controls
                        .last()
                        .ok_or("missing control statement")?
                        .statement;
                    if current.sequence.0 != offer.terms.leadership_epoch
                        || current.leader.node_id != offer.terms.leader
                        || controls[0].statement.digest() != offer.terms.cluster
                        || !auth::vault::valid_offer(&offer, &current.leader)
                    {
                        return Err("invalid mint authority".into());
                    }
                    let seed =
                        Credential(fs::read(store.custody_path.with_file_name("signing.key"))?);
                    let (share, context, proof) = auth::vault::accept_mint(
                        &offer,
                        &root,
                        store.node,
                        now(),
                        &auth::vault::node_signer(&seed),
                    )
                    .ok_or("invalid custody mint")?;
                    (share, context, M::ConfirmMint(proof))
                }
                M::Join(offer) if offer.custody.suite == suite => {
                    // An earlier participant may have just won the mint.
                    // A pending record still binds the reserved ID, space and epoch.
                    let established = &offer.custody.key;
                    if established.space_id != key.space_id
                        || established.epoch != key.epoch
                        || key.public_key().is_some() && established != key
                    {
                        return Err("custody key changed during acquisition".into());
                    }
                    let (share, confirmation) = recipient
                        .accept(store.node, &request, &offer)
                        .ok_or("invalid custody offer")?;
                    (share, offer.custody, M::ConfirmJoin(confirmation))
                }
                M::RetryAfter(delay) => {
                    retry_ms = delay + jitter;
                    continue;
                }
                M::Refused(f) if matches!(f.reason, Reason::Unavailable | Reason::Busy) => {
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
                .seal_local(machine, &context)
                .ok_or("cannot persist custody")?;
            store.db.execute(
                "INSERT OR REPLACE INTO custody_material VALUES (?,?,?,?)",
                params![store.node, key.id, context.encoded(), sealed],
            )?;
            exchange.send(proof)?;
            let source = match exchange.next().await? {
                M::Acquired(source) => source,
                M::Refused(f) if matches!(f.reason, Reason::Unavailable | Reason::Busy) => {
                    continue;
                }
                M::Refused(f) => return Err(client::Error::from(f).into()),
                _ => return Err("expected custody receipt".into()),
            };
            self.held.lock().unwrap().insert(
                key.id,
                Arc::new(Held {
                    key: context,
                    source,
                    share,
                }),
            );
        }
        let active = self.held.lock().unwrap();
        for (&id, held) in active.iter() {
            match held.source {
                CustodySource::CustodyAssignmentId(_) => report.private_keys.push(id),
                CustodySource::CustodianPairId(pair) => report.custodian_shares.push(pair),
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
        ctx: ReleaseContext,
        input: LocalInput,
    ) -> Option<Vec<u8>> {
        if ctx.expires_at <= now() {
            return None;
        }
        let h = self.held(&input.parts.custody, input.source)?;
        recipient.open_input(ctx, input, &h.share)
    }
    pub(crate) fn transfer(&self, call: &TransferRequest) -> Option<CustodyTransfer> {
        let holder = self.held(&call.custody, call.source)?;
        let assignments = self.recipients.lock().unwrap();
        let recipient = assignments.get(&call.assignment_id)?;
        if recipient.holder != CustodyAssignmentHolder::NodeId(call.node)
            || !recipient.covers(call.custody.key.space_id)
        {
            return None;
        }
        holder.share.transfer(call)
    }

    pub(crate) fn contribute(&self, call: &ContributionRequest) -> Option<EncryptedContribution> {
        let ctx = &call.request.context;
        if ctx.expires_at <= now()
            || ctx.purpose != ReleasePurpose::SessionReveal
            || ctx.requester == Requester::Node
        {
            return None;
        }
        let h = self.held(&call.parts.custody, call.source)?;
        h.share
            .contribute(ShareRole::Custodian, h.source, &call.request, &call.parts)
    }
}

#[test]
fn offline_donors_do_not_starve_later_keys() {
    let n = client::MAX_BUFFERED_MESSAGES as u64 / 2;
    let mut keys: Vec<_> = (1..=n + 1)
        .map(|id| CustodialKey {
            id,
            space_id: Some(SpaceNumber(id)),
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
