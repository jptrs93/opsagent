use crate::{
    Config, Result, VERSION, desired,
    distribution::{self, Feed, Server},
    enrollment::Identity,
    full::Replica,
    machine::{Event, Machine},
    now,
    state::SelfState,
    status,
    store::Store,
    subscription::{Changes, Subscription},
};
use client::{http2::Member, msg, payload as p};
use datamodel::{block::AuthorKind, control::VerificationLevel, operations::Mutation};
use serde_json::{Value, json};
use std::future::pending;

// The primary refuses a signed write that states a time after its own, and
// the clocks of two machines differ. A node states a time just before now.
const CLOCK_ALLOWANCE: i64 = 2_000;

pub(crate) fn author_time() -> i64 {
    now() - CLOCK_ALLOWANCE
}

pub(crate) fn write(node: u64, operation_id: u32, change: Mutation) -> p::ProposedWrite {
    p::ProposedWrite {
        signing_context_hint: None,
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
    logs: Option<&worker_logs::Store>,
    recovery: &mut crate::recovery::Recovery,
) -> Result<()> {
    let replica = Replica::recover(cfg, store)?;
    let custody = crate::custodian::Custodian::default();
    let holder = custody.clone();
    let queries = logs.cloned();
    // A rewrap reads the store, which only the session loop holds.
    let (rewraps, asked) = tokio::sync::mpsc::unbounded_channel();
    let connection = crate::connector::connect(
        cfg,
        &identity.key,
        store,
        recovery,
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
            let Some(logs) = queries.clone() else { return };
            tokio::spawn(async move {
                if let Err(e) = logs.respond(request).await {
                    log::warn!(target: "opendeploy", "Worker query failed: {e}")
                }
            });
        },
    )
    .await;
    let crate::connector::Connection { member, driver, .. } = match connection {
        Ok(pair) => pair,
        Err(err)
            if err
                .downcast_ref::<std::io::Error>()
                .is_some_and(client::http2::is_evicted) =>
        {
            return evict(cfg, store, machine).await;
        }
        Err(err) => return Err(err),
    };
    let run = session(
        cfg,
        identity,
        store,
        machine,
        logs,
        Session {
            member: member.clone(),
            custody,
            rewraps: asked,
            replica,
        },
    );
    let archive = async {
        if let Some(logs) = logs {
            logs.archive(&member.client).await
        } else {
            pending().await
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

        ()=archive=>unreachable!(),
    }
}

/// The leader states an eviction and signs no proof of it. The engine
/// evicts no node whose principal has an appointment, so a node whose own
/// verified state appoints it deletes nothing.
pub(crate) async fn evict(cfg: &Config, store: &mut Store, machine: &mut Machine) -> Result<()> {
    if engine::hosting::standalone(store.node) {
        return Err("a standalone principal cannot be evicted as a worker".into());
    }
    if let Ok(position) = store.control()
        && let state = &position.state
        && let Some(principal) =
            control::principal_by_key(state, &store.machine_keys.principal_key())
        && control::has_participant_role(state, principal.id)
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
    std::fs::remove_file(cfg.data.join(auth::node::MachineKeys::FILE))?;
    teardown
}

type Rewraps = tokio::sync::mpsc::UnboundedReceiver<(
    Box<p::RewrapRequest>,
    client::cluster::Responder<msg::RewrapCustody>,
)>;

#[derive(Debug)]
pub(crate) struct VerificationRequired(pub(crate) String);

impl std::fmt::Display for VerificationRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for VerificationRequired {}

pub(crate) fn check_minimum(cfg: &Config, store: &Store, mode: p::SubscriptionMode) -> Result<()> {
    if cfg.primary.is_some() {
        return Ok(());
    }
    use p::SubscriptionMode::*;
    let roles = store.responsibilities().ok_or("missing control history")?;
    if engine::hosting::standalone(store.node) {
        return match mode {
            Full if roles.leadership == control::Leadership::Standby => Ok(()),
            Entities if roles.distributor => Ok(()),
            Core if roles.custodian && !roles.distributor => Ok(()),
            _ => Err("stream disagrees with the verified principal roles".into()),
        };
    }
    match mode {
        Full | Entities => Ok(()),
        Projection if roles.worker_minimum == VerificationLevel::Projection && !store.entities => {
            Ok(())
        }
        Projection => Err(VerificationRequired(
            "worker requires Entities for its current policy or custody entitlement".into(),
        )
        .into()),
        Core => Err("a worker requires a projection or scoped entities".into()),
    }
}

/// Takes one message of the stream. Each position of the control state
/// that the store reaches limits the custody of this node and the level it
/// may follow at, before the node acts on it.
pub(crate) fn receive(
    cfg: &Config,
    store: &mut Store,
    custody: &crate::custodian::Custodian,
    subscription: &mut Subscription,
    message: impl Into<crate::subscription::Delivery>,
) -> Result<Changes> {
    let was_live = subscription.live;
    let before = store.control().ok().map(|position| position.control_seq);
    let changes = subscription.receive(store, message)?;
    if !was_live && subscription.live {
        store.prepare_signer()?;
    }
    if subscription.live && (!was_live || before != Some(store.control()?.control_seq)) {
        if cfg.primary.is_none() {
            custody.withdraw(store)?;
        }
        let role = store
            .responsibilities()
            .ok_or("missing control history")?
            .leadership;
        if cfg.primary.is_none()
            && role == control::Leadership::Neither
            && cfg.data.join("writer.lock").try_exists()?
        {
            // Replica material lives separately from the agent's entitlement.
            // On a verified departure, keep the log for possible reappointment.
            let directory = cfg.data.join("custody");
            if directory.try_exists()? {
                std::fs::remove_dir_all(directory)?;
            }
        }
        let standby = role == control::Leadership::Standby;
        if standby != (subscription.mode == p::SubscriptionMode::Full) {
            return Err("stream disagrees with the verified standby appointment".into());
        }
        check_minimum(cfg, store, subscription.mode)?;
        if was_live
            && !engine::hosting::standalone(store.node)
            && store.superseded(Some(subscription.block_seq))?
        {
            return Err("superseded projection requires a fresh snapshot".into());
        }
    }
    Ok(changes)
}

struct Session {
    member: Member,
    custody: crate::custodian::Custodian,
    rewraps: Rewraps,
    replica: Option<Replica>,
}

async fn session(
    cfg: &Config,
    identity: &Identity,
    store: &mut Store,
    machine: &mut Machine,
    logs: Option<&worker_logs::Store>,
    Session {
        member,
        custody,
        mut rewraps,
        mut replica,
    }: Session,
) -> Result<()> {
    let client = &member.client;
    let participant = if engine::hosting::standalone(identity.id) {
        format!("principal {}", identity.id as u32)
    } else {
        format!("node {}", identity.id)
    };
    let supplier = distribution::select(cfg, store)?;
    let mut control = client.subscribe(p::SubscriptionRequest {
        delegated: supplier.is_some(),
        software_version: VERSION.into(),
        core_through: store.core_subscription_cursor()?,
        full_through: replica.as_ref().and_then(Replica::through),
        entities: store.entities && !engine::hosting::standalone(store.node),
        checkpoint: store.trust.checkpoint.clone(),
    })?;
    let welcome = match control.next().await? {
        msg::ClusterSubscribe::Rebase(sequence) => {
            store.rebase(&sequence)?;
            return Err(
                "the leader does not hold the history of this worker, which loads it again".into(),
            );
        }
        msg::ClusterSubscribe::Welcome(w) => w,
        msg::ClusterSubscribe::Refused(e) => return Err(client::Error::from(e).into()),
        _ => return Err("expected Welcome".into()),
    };
    if welcome.mode == p::SubscriptionMode::Full {
        if replica.is_none() {
            replica = Some(Replica::open(cfg, store)?);
        }
    } else {
        replica = None;
    }
    let mut subscription = Subscription::open(store, welcome.mode, welcome.head)?;
    if supplier.is_some() && welcome.mode != p::SubscriptionMode::Projection {
        return Err("unexpected mode for a delegated worker".into());
    }
    let mut feed = supplier
        .map(|s| Feed::open(s, &identity.key, welcome.head))
        .transpose()?;
    subscription.delegated = feed.is_some();
    let mut server = None;
    let distributor = store.responsibilities().is_some_and(|r| r.distributor);
    store.resume(welcome.opening);
    if store.drop_unreadable_statuses(|v| status::node_status(identity.id, v).is_ok())? {
        log::warn!(
            target: "opendeploy",
            "Dropped a status of the node that an earlier release stored and this release cannot read. The reconciler states the status again."
        );
    }
    use crate::custodian::State;
    store.sent_inventory = None;
    store.inventory = None;
    store.replica_inventory = None;
    store.sent_version = 0;
    store.waiting.clear();
    (store.node_waits, store.facts_wait, store.retry_at) = (false, false, None);
    let mut state = State::Unassigned;
    let mut changed = false;
    let mut reconcile = false;
    loop {
        // A containers half that started on stored state has no live one.
        changed |= subscription.live && machine.fresh && !engine::hosting::standalone(store.node);
        if changed && let Some(logs) = logs {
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
            v = distribution::next(&mut control, &mut feed) => match v? {
                msg::ClusterSubscribe::Connectivity(routes) => store.remember_routes(&routes)?,
                msg::ClusterSubscribe::Resets(items) => {
                    if let Some(c) = machine.child.as_ref() {
                        let resets = items.into_iter().map(|r| json!({
                            "Repo": r.repo, "Time": r.requested_at, "Version": r.version,
                        })).collect();
                        c.send("resets", Value::Array(resets)).await?;
                    }
                }
                msg::ClusterSubscribe::Evicted(_) => return evict(cfg, store, machine).await,
                msg::ClusterSubscribe::Closed(_) => return Err("primary closed the session".into()),
                message => {
                    let message = if let Some(full) = replica.take() {
                        let (full, local) = full.receive(store, &mut subscription, message).await?;
                        replica = Some(full);
                        let Some(local) = local else { continue };
                        local
                    } else { message.into() };
                    let was_live = subscription.live;
                    let before = store.control()?.control_head;
                    let changes = receive(cfg, store, &custody, &mut subscription, message)?;
                    if subscription.live && before != store.control()?.control_head &&
                        (distributor || store.responsibilities().unwrap().distributor) {
                        return Err("distributor control changed, reopening verified subscriptions".into());
                    }
                    if !was_live && subscription.live {
                        if subscription.mode != p::SubscriptionMode::Projection {
                            subscription.check_member(identity, store.signer())?;
                            custody.history
                                .set((store.node, subscription.verifier.clone()))
                                .map_err(|_| "duplicate custody subscription")?;
                        }
                        if !engine::hosting::standalone(store.node) {
                            let rebuild = store.superseded(Some(subscription.block_seq))?;
                            if rebuild {
                                log::warn!(target: "opendeploy", "A handover superseded the local projection. Reconciling from fresh observations.");
                                machine.rebase(cfg, store).await?;
                            }
                            store.accept_view(subscription.block_seq, rebuild)?;
                        }
                        server = Server::start(cfg,&identity.key,store,&subscription,replica.as_ref()).await?;
                        log::info!(target: "opendeploy", "Following {} at block {} via {:?}", participant, subscription.block_seq, subscription.mode);
                    } else if was_live && !engine::hosting::standalone(store.node) {
                        store.accept_view(subscription.block_seq, false)?;
                    }
                    if was_live && let Some(server) = &mut server {
                        server.publish(&identity.key, &subscription,replica.as_ref(),Some(&changes))?;
                    }
                    changed = changes.desired;
                    reconcile |= changes.custody && cfg.primary.is_none();
                }
            },
            ready = Server::accept(&mut server) => {
                ready?;
                server.as_mut().unwrap().publish(&identity.key,&subscription,replica.as_ref(),None)?;
            }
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
                if let Some(replica) = &mut replica {
                    replica.reconcile(client, store).await?;
                }
                let next = custody.reconcile(client, store, &state).await?;
                let release = machine.release.borrow().running.clone();
                status::send_facts(client, store, &subscription.projection, &release).await?;
                if next == State::Ready && state != State::Ready {
                    log::info!(target: "opendeploy", "Custody ready on {}", participant);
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
            event = machine.next(), if subscription.live && logs.is_some() => {
                let logs = logs.expect("worker event");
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
                            source: crate::desired::source_for(&subscription.projection,store,&frame),
                            member: member.clone(),
                            custody: custody.clone(),
                            control_head: store.control()?.control_head,
                            observed_block: subscription.block_seq,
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
async fn an_evicted_node_deletes_its_key_file_and_enrols_again_with_new_keys() -> Result<()> {
    use crate::enrollment;
    use worker_store::series::MATERIAL;
    let dir = tempfile::tempdir()?;
    let mut cfg = crate::tests::config(&dir);
    cfg.observe_only = true;
    let member = cfg.data.join("member");
    let key_file = cfg.data.join(auth::node::MachineKeys::FILE);
    enrollment::initialize_identity(&cfg.data)?;
    enrollment::configure_trust(&cfg.data, None, Some(&hex::encode([4; 32])), None, false)?;
    std::fs::write(member.join("node.id"), "2")?;
    let mut store = Store::open(&cfg, 2)?;
    let before = store.machine_keys.signing_key();
    store.db.put(MATERIAL, 1u64.to_be_bytes(), vec![1])?;
    let mut machine = Machine::start(&cfg, &store.machine_keys)?;
    evict(&cfg, &mut store, &mut machine).await?;
    assert!(!key_file.exists());
    assert!(store.db.keys(MATERIAL, &[])?.is_empty());
    let left: Vec<_> = std::fs::read_dir(&member)?
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["evicted"]);
    assert!(enrollment::initialize_identity(&cfg.data).is_err());
    assert!(!key_file.exists());

    std::fs::remove_file(member.join("evicted"))?;
    enrollment::initialize_identity(&cfg.data)?;
    assert_ne!(
        application::local::machine_keys(&cfg.data)?.signing_key(),
        before
    );
    Ok(())
}
