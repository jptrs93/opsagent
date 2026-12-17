use crate::{
    Config, PROTOCOL, Result, VERSION, desired,
    enrollment::{self, Identity},
    machine::{Event, Machine},
    now,
    state::SelfState,
    status,
    store::Store,
    subscription::Subscription,
};
use client::{http2::Member, msg, payload as p};
use datamodel::{block::AuthorKind, operations::Mutation};
use serde_json::{Value, json};
use std::{future::pending, time::Duration};

// The primary refuses a signed write that states a time after its own, and
// the clocks of two machines differ. A node states a time just before now.
const CLOCK_ALLOWANCE: i64 = 2_000;

pub(crate) fn write(node: u64, change: Mutation) -> p::AuthoredWrite {
    p::AuthoredWrite {
        author_kind: AuthorKind::Node,
        author: node,
        session: None,
        author_time: now() - CLOCK_ALLOWANCE,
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
) -> Result<()> {
    let custody = crate::custodian::Custodian::default();
    let holder = custody.clone();
    let queries = logs.clone();
    let connection = client::http2::connect(
        &cfg.cluster,
        "primary",
        enrollment::tls(cfg)?,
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
        Err(err) => return Err(err.into()),
    };
    let run = session(cfg, identity, member.clone(), store, machine, logs, custody);
    let archive = logs.archive(&member.client);
    let renew = async {
        loop {
            tokio::time::sleep(Duration::from_secs(24 * 60 * 60)).await;
            let v = member.renew_certificate().await?;
            enrollment::update(
                cfg,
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

async fn evict(cfg: &Config, store: &mut Store, machine: &mut Machine) -> Result<()> {
    let dir = cfg.data.join("member");
    application::local::persist(&dir.join("evicted"), b"evicted\n")?;
    let held = match store.kept_self()? {
        Some(leaves) => SelfState::resolve(&leaves, true)?.containers(),
        None => false,
    };
    let teardown = machine.evict(cfg, store, held).await;
    store.evict()?;
    for name in [
        "ca.pem",
        "cert.pem",
        "key.pem",
        "signing.key",
        "authority",
        "node.id",
        "inputs.key",
        "custody.key",
    ] {
        let path = dir.join(name);
        if path.try_exists()? {
            std::fs::remove_file(path)?;
        }
    }
    teardown
}

async fn session(
    cfg: &Config,
    identity: &Identity,
    member: Member,
    store: &mut Store,
    machine: &mut Machine,
    logs: &worker_logs::Store,
    custody: crate::custodian::Custodian,
) -> Result<()> {
    let client = &member.client;
    let mut control = client.connect(p::NodeHello {
        software_version: VERSION.into(),
        cluster_protocol_version: PROTOCOL,
        redacted_through: store.redacted_cursor()?,
        full_through: None,
        entities: store.entities,
    })?;
    let welcome = match control.next().await? {
        msg::Connect::Rebase(_) => return Err("worker history needs a verified rebuild".into()),
        msg::Connect::Welcome(w) => w,
        msg::Connect::Refused(e) => return Err(client::Error::from(e).into()),
        _ => return Err("expected Welcome".into()),
    };
    if welcome.cluster_protocol_version != PROTOCOL {
        return Err("unsupported cluster protocol version".into());
    }
    let mut subscription = Subscription::open(store, welcome.mode, welcome.head)?;
    store.resume(welcome.opening);
    use crate::custodian::State;
    store.inventory = None;
    store.sent_version = 0;
    let mut state = State::Unassigned;
    let mut changed = false;
    let mut reconcile = false;
    let mut instance_signer = None;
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
                        status::flush(client, store, *id).await?;
                    }
                }
            }
            status::settle(store, machine)?;
            status::flush(client, store, 0).await?;
            let release = machine.release.borrow().running.clone();
            status::send_facts(client, store, projection, &release).await?;
        }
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
                    let changes = subscription.receive(store, message)?;
                    if !was_live && subscription.live {
                        if let Some(signer) = &store.signer {
                            subscription.check_member(identity, signer)?;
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
            event = machine.next(), if subscription.live => {
                let release = machine.release.borrow().running.clone();
                let frame = match event? {
                    Event::Restart => return Ok(()),
                    Event::Release => {
                        status::settle(store, machine)?;
                        status::flush(client, store, 0).await?;
                        status::send_facts(client, store, &subscription.projection, &release).await?;
                        continue;
                    }
                    Event::Containers(frame) if frame.kind == "proxy" => {
                        changed = true;
                        continue;
                    }
                    Event::Containers(frame) if frame.id != 0 => {
                        let remote = (member.clone(), custody.clone());
                        let child = machine.child.as_ref().unwrap();
                        let signer = if frame.kind == "instance_session" {
                            if instance_signer.is_none() {
                                instance_signer = Some(store.instance_signer(cfg)?);
                            }
                            instance_signer.clone()
                        } else {
                            store.signer.clone()
                        };
                        child.request(frame, Some(remote), store.node, signer);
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
