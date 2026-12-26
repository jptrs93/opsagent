use crate::{
    Config, PROTOCOL, Result, VERSION, desired,
    enrollment::{self, Identity},
    machine::{Event, Machine},
    now,
    state::SelfState,
    status,
    store::Store,
    subscription::{Changes, Subscription},
};
use client::{http2::Member, msg, payload as p};
use datamodel::{
    block::AuthorKind,
    control::{VerificationLevel, WriteTrust},
    operations::Mutation,
};
use serde_json::{Value, json};
use std::{future::pending, time::Duration};

// The primary refuses a signed write that states a time after its own, and
// the clocks of two machines differ. A node states a time just before now.
const CLOCK_ALLOWANCE: i64 = 2_000;

pub(crate) fn author_time() -> i64 {
    now() - CLOCK_ALLOWANCE
}

pub(crate) fn write(node: u64, operation_id: u32, change: Mutation) -> p::ProposedWrite {
    p::ProposedWrite {
        header: p::ProposalHeader {
            author_kind: AuthorKind::Node,
            author: node,
            session: None,
            author_time: author_time(),
            operation_id,
            nonce: p::ProposedWrite::fresh_nonce(),
        },
        mutations: vec![change.into()],
        signature: None,
    }
}

pub(crate) async fn connect(
    cfg: &Config,
    identity: &Identity,
    store: &mut Store,
    machine: &mut Machine,
    logs: &worker_logs::Store,
    recovery: &mut crate::recovery::Recovery,
) -> Result<()> {
    recovery.before_connect(cfg, store).await?;
    let custody = crate::custodian::Custodian::default();
    let holder = custody.clone();
    let queries = logs.clone();
    // A rewrap reads the store, which only the session loop holds.
    let (rewraps, asked) = tokio::sync::mpsc::unbounded_channel();
    let connection = client::http2::connect(
        &cfg.cluster,
        "primary",
        enrollment::tls(cfg, &identity.key, Some(&store.db))?,
        move |request| {
            if let client::cluster::ReverseRequest::Transfer(call, response) = request {
                let holder = holder.clone();
                tokio::spawn(async move {
                    let result = match holder.transfer(&call) {
                        Some(v) => msg::TransferCustody::Result(v),
                        None => msg::TransferCustody::Refused(p::Failure {
                            reason: p::Reason::Unavailable,
                            detail: "custody transfer unavailable".into(),
                        }),
                    };
                    let _ = response.send(result);
                });
                return;
            }
            if let client::cluster::ReverseRequest::Contribute(call, response) = request {
                let holder = holder.clone();
                tokio::spawn(async move {
                    let result = match holder.contribute(&call) {
                        Some(c) => msg::Contribute::Result(c),
                        None => msg::Contribute::Refused(p::Failure {
                            reason: p::Reason::Unavailable,
                            detail: "contribution unavailable".into(),
                        }),
                    };
                    let _ = response.send(result);
                });
                return;
            }
            if let client::cluster::ReverseRequest::Rewrap(call, response) = request {
                let _ = rewraps.send((call, response));
                return;
            }
            if let client::cluster::ReverseRequest::Rewrapped(result) = request {
                if let Err(refused) = result {
                    log::warn!(target: "opendeploy", "The leader refused a recovery copy of this node: {refused:?}");
                }
                return;
            }
            let logs = queries.clone();
            tokio::spawn(async move {
                if let Err(e) = logs.respond(request).await {
                    log::warn!(target: "opendeploy", "Worker query failed: {e}")
                }
            });
        },
    )
    .await;
    let (member, driver) = match connection {
        Ok(pair) => pair,
        Err(err) if client::http2::is_evicted(&err) => return evict(cfg, store, machine).await,
        Err(err) => {
            recovery.failed(cfg, store, &err).await?;
            return Err(err.into());
        }
    };
    recovery.connected();
    let db = store.db.clone();
    let run = session(
        cfg,
        identity,
        member.clone(),
        store,
        machine,
        logs,
        (custody, asked),
    );
    let archive = logs.archive(&member.client);
    let renew = async {
        loop {
            tokio::time::sleep(Duration::from_secs(24 * 60 * 60)).await;
            let v = member.renew_certificate().await?;
            enrollment::update(
                cfg,
                &identity.key,
                Some(&db),
                application::pki::Certificate {
                    ca_pem: v.ca_pem,
                    certificate_pem: v.certificate_pem,
                    not_after: v.not_after,
                },
            )?;
        }
    };
    tokio::pin!(driver);
    tokio::pin!(run);
    tokio::select! {
        result=&mut run=>result,
        result=&mut driver=>{
            // Drain a terminal eviction already delivered before HTTP/2 EOF.
            if result.is_ok(){return run.await}
            Err(format!("member transport ended: {result:?}").into())
        },
        result=renew,if cfg.primary.is_none() => result,
        ()=archive=>unreachable!(),
    }
}

/// The leader states an eviction and signs no proof of it. The engine
/// evicts no node whose principal has an appointment, so a node whose own
/// verified state appoints it deletes nothing.
pub(crate) async fn evict(cfg: &Config, store: &mut Store, machine: &mut Machine) -> Result<()> {
    if let Ok(position) = store.control()
        && let state = &position.state
        && let Some(principal) = control::principal_by_key(state, &store.seed.principal_key())
        && (control::is_member(state, principal.id)
            || control::entitlement(state, principal.id).is_some())
    {
        return Err(format!(
            "the leader states that this node is evicted, but the control state that this node \
             verified still appoints its principal {}, so it deletes nothing. A node that was \
             offline while its appointment ended and it was evicted cannot verify either: if the \
             eviction is real, stop the worker and remove its data directory {}",
            principal.id,
            cfg.data.display()
        )
        .into());
    }
    let dir = cfg.data.join("member");
    application::local::persist(&dir.join("evicted"), b"evicted\n")?;
    let held = match store.kept_self()? {
        Some(leaves) => SelfState::resolve(&leaves, true)?.containers(),
        None => store.dropped_self()?,
    };
    let teardown = machine.evict(cfg, store, held).await;
    store.evict()?;
    for name in [
        "recovery-endpoint",
        "ca.pem",
        "cert.pem",
        "authority",
        "genesis",
        "checkpoint",
        "node.id",
    ] {
        let path = dir.join(name);
        if path.try_exists()? {
            std::fs::remove_file(path)?;
        }
    }
    std::fs::remove_file(cfg.data.join(auth::node::Seed::FILE))?;
    teardown
}

type Rewraps = tokio::sync::mpsc::UnboundedReceiver<(
    Box<p::RewrapRequest>,
    client::cluster::Responder<msg::RewrapCustody>,
)>;

pub(crate) fn check_minimum(cfg: &Config, store: &Store, mode: p::SubscriptionMode) -> Result<()> {
    if cfg.primary.is_some() {
        return Ok(());
    }
    let own = match mode {
        p::SubscriptionMode::Projection => VerificationLevel::Projection,
        p::SubscriptionMode::Redacted => VerificationLevel::Redacted,
        p::SubscriptionMode::Entities if store.authority.is_some() => {
            VerificationLevel::AuthenticatedReplay
        }
        p::SubscriptionMode::Entities => VerificationLevel::Entities,
        p::SubscriptionMode::Full => unreachable!("a worker is no full replica"),
    };
    let state = &store.control()?.state;
    let policy = &state.verification.value;
    let custodian = control::principal_by_key(state, &store.seed.principal_key())
        .filter(|principal| control::entitlement(state, principal.id).is_some());
    let (role, minimum) = match (custodian, policy.write_trust) {
        // Only a replay of the signed history checks a contribution.
        (Some(_), WriteTrust::VerifiedWrites) => {
            ("custodian", VerificationLevel::AuthenticatedReplay)
        }
        (Some(_), WriteTrust::TrustedLeader)
            if policy.custodian_minimum > policy.worker_minimum =>
        {
            ("custodian", policy.custodian_minimum)
        }
        _ => ("worker", policy.worker_minimum),
    };
    if own >= minimum {
        return Ok(());
    }
    let required = format!(
        "the cluster requires verification level {minimum:?} of a {role}, this node verifies at \
         {own:?}"
    );
    if store.trust.checkpoint.is_none() {
        return Err(format!("{required}: start it with --verify-history").into());
    }
    let end = custodian.map_or(String::new(), |principal| {
        format!(", or end the entitlement of principal {}", principal.id)
    });
    Err(format!(
        "{required}. It was enrolled with --trusted-checkpoint, which excludes --verify-history: \
         enrol the machine again with the cluster ID and --verify-history{end}"
    )
    .into())
}

/// Takes one message of the stream. Each position of the control state
/// that the store reaches limits the custody of this node and the level it
/// may follow at, before the node acts on it.
pub(crate) fn receive(
    cfg: &Config,
    store: &mut Store,
    custody: &crate::custodian::Custodian,
    subscription: &mut Subscription,
    message: msg::Connect,
) -> Result<Changes> {
    let was_live = subscription.live;
    let before = store.control().ok().map(|position| position.control_seq);
    let mut changes = subscription.receive(store, message)?;
    if !was_live && subscription.live {
        store.prepare_signer()?;
    }
    if subscription.live && (!was_live || before != Some(store.control()?.control_seq)) {
        if cfg.primary.is_none() {
            let node = desired::self_node(&subscription.projection, store.node)?.node;
            changes.desired |= custody.withdraw(store, node.redacted.reported.key_material)?;
        }
        check_minimum(cfg, store, subscription.mode)?;
    }
    Ok(changes)
}

async fn session(
    cfg: &Config,
    identity: &Identity,
    member: Member,
    store: &mut Store,
    machine: &mut Machine,
    logs: &worker_logs::Store,
    (custody, mut rewraps): (crate::custodian::Custodian, Rewraps),
) -> Result<()> {
    let client = &member.client;
    let mut control = client.connect(p::NodeHello {
        software_version: VERSION.into(),
        cluster_protocol_version: PROTOCOL,
        redacted_through: store.redacted_cursor()?,
        full_through: None,
        entities: store.entities,
        checkpoint: store.trust.checkpoint.clone(),
    })?;
    let welcome = match control.next().await? {
        msg::Connect::Rebase(sequence) => {
            store.rebase(&sequence)?;
            return Err(
                "the leader does not hold the history of this worker, which loads it again".into(),
            );
        }
        msg::Connect::Welcome(w) => w,
        msg::Connect::Refused(e) => return Err(client::Error::from(e).into()),
        _ => return Err("expected Welcome".into()),
    };
    if welcome.cluster_protocol_version != PROTOCOL {
        return Err("unsupported cluster protocol version".into());
    }
    let mut subscription = Subscription::open(store, welcome.mode, welcome.head)?;
    store.resume(welcome.opening);
    if store.drop_unreadable_statuses(|v| status::node_status(identity.id, v).is_ok())? {
        log::warn!(
            target: "opendeploy",
            "Dropped a status of the node that an earlier release stored and this release cannot read. The reconciler states the status again."
        );
    }
    use crate::custodian::State;
    store.inventory = None;
    store.sent_version = 0;
    store.waiting.clear();
    (store.node_waits, store.facts_wait, store.retry_at) = (false, false, None);
    let mut state = State::Unassigned;
    let mut changed = false;
    let mut reconcile = false;
    loop {
        // A containers half that started on stored state has no live one.
        changed |= subscription.live && machine.fresh;
        if changed {
            changed = false;
            let projection = &subscription.projection;
            let leaves = desired::self_leaves(projection, identity.id)?;
            let state = SelfState::resolve(&leaves, false)?;
            if machine.told().as_ref() != Some(&state) {
                store.save_self(&leaves)?;
                machine.tell(state.clone()).await?;
            }
            store.activated = true;
            machine.ready(cfg, store).await?;
            if let Some(c) = machine.child.as_mut() {
                c.proxies.want(state.node.proxy().cloned());
                let proxy = c.proxies.desired();
                let desired = desired::build(projection, &welcome.api, store, logs, proxy)?;
                store.snapshot(&desired)?;
                c.send("desired", desired).await?;
                machine.fresh = false;
                for path in projection.leaves.keys() {
                    if let [2, _, 2, id] = path.as_slice() {
                        status::report(client, store, *id).await?;
                    }
                }
            }
            status::settle(store, machine)?;
            status::report(client, store, 0).await?;
            let release = machine.release.borrow().running.clone();
            status::send_facts(client, store, projection, &release).await?;
        }
        let retry_at = store.retry_at;
        tokio::select! {
            biased;
            v = control.next() => match v? {
                msg::Connect::Resets(items) => {
                    if let Some(c) = machine.child.as_ref() {
                        let resets = items.into_iter().map(|r| json!({
                            "Repo": r.repo, "Time": r.requested_at, "Version": r.version,
                        })).collect();
                        c.send("resets", Value::Array(resets)).await?;
                    }
                }
                msg::Connect::Evicted(_) => return evict(cfg, store, machine).await,
                msg::Connect::Closed(_) => return Err("primary closed the session".into()),
                message => {
                    let was_live = subscription.live;
                    let changes = receive(cfg, store, &custody, &mut subscription, message)?;
                    if !was_live && subscription.live {
                        custody
                            .history
                            .set((store.node, subscription.verifier.clone()))
                            .map_err(|_| "duplicate custody subscription")?;
                        if store.authority.is_some() {
                            subscription.check_member(identity, store.signer())?;
                        }
                        log::info!(target: "opendeploy", "Following node {} at block {}", identity.id, subscription.projection.block_seq);
                    }
                    changed = changes.desired;
                    reconcile |= changes.custody && cfg.primary.is_none();
                }
            },
            // Drain queued commits before joining. Confirmation publishes a
            // new pair on this exchange before the join receipt arrives.
            _ = async {
                if !reconcile {
                    match state {
                        State::Missing { retry_at, .. } => tokio::time::sleep_until(retry_at).await,
                        _ => pending().await,
                    }
                }
            } => {
                reconcile = false;
                let next = custody.reconcile(client, store, &state).await?;
                let release = machine.release.borrow().running.clone();
                status::send_facts(client, store, &subscription.projection, &release).await?;
                if next == State::Ready && state != State::Ready {
                    log::info!(target: "opendeploy", "Custody ready on node {}", store.node);
                }
                state = next;
            }
            Some((call, response)) = rewraps.recv(), if subscription.live => {
                let _ = response.send(match custody.rewrap(store, &call) {
                    Ok(write) => msg::RewrapCustody::Write(write),
                    Err(declined) => msg::RewrapCustody::Declined(declined),
                });
            }
            // Ahead of the events of the machine, so that a run of statuses
            // cannot keep the ones that wait from their turn.
            _ = async {
                match retry_at {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => pending().await,
                }
            } => {
                let release = machine.release.borrow().running.clone();
                status::retry(client, store, &subscription.projection, &release).await?;
            }
            event = machine.next(), if subscription.live => {
                let release = machine.release.borrow().running.clone();
                let frame = match event? {
                    Event::Restart => return Ok(()),
                    Event::Release => {
                        status::settle(store, machine)?;
                        status::report(client, store, 0).await?;
                        status::send_facts(client, store, &subscription.projection, &release).await?;
                        continue;
                    }
                    Event::Containers(frame) if frame.kind == "proxy" => {
                        changed = true;
                        continue;
                    }
                    Event::Containers(frame) if frame.id != 0 => {
                        let remote = crate::pipe::Remote {
                            member: member.clone(),
                            custody: custody.clone(),
                            observed_block: subscription.projection.block_seq,
                            node: store.node,
                            signer: store.signer().clone(),
                            control: store.control()?.state.clone(),
                        };
                        machine.child.as_ref().unwrap().request(frame, Some(remote));
                        continue;
                    }
                    Event::Host(frame) | Event::Containers(frame) => frame,
                };
                let action = status::ingest(store, machine, frame, logs).await?;
                changed |= machine.ready(cfg, store).await?;
                status::send(client, store, action, &subscription.projection, &release).await?;
            }
        }
    }
}

#[tokio::test]
async fn an_evicted_node_deletes_its_seed_and_enrols_again_with_new_keys() -> Result<()> {
    use worker_store::series::MATERIAL;
    let dir = tempfile::tempdir()?;
    let mut cfg = crate::tests::config(&dir);
    cfg.observe_only = true;
    let member = cfg.data.join("member");
    let seed = cfg.data.join(auth::node::Seed::FILE);
    enrollment::initialize_identity(&cfg.data)?;
    enrollment::configure_trust(&cfg.data, None, Some(&hex::encode([4; 32])), None, false)?;
    std::fs::write(member.join("node.id"), "2")?;
    let mut store = Store::open(&cfg, 2)?;
    let before = store.seed.signing_key();
    store.db.put(MATERIAL, 1u64.to_be_bytes(), vec![1])?;
    let mut machine = Machine::start(&cfg, &store.seed)?;
    evict(&cfg, &mut store, &mut machine).await?;
    assert!(!seed.exists());
    assert!(store.db.keys(MATERIAL, &[])?.is_empty());
    let left: Vec<_> = std::fs::read_dir(&member)?
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["evicted"]);
    assert!(enrollment::initialize_identity(&cfg.data).is_err());
    assert!(!seed.exists());

    std::fs::remove_file(member.join("evicted"))?;
    enrollment::initialize_identity(&cfg.data)?;
    assert_ne!(application::local::seed(&cfg.data)?.signing_key(), before);
    Ok(())
}
