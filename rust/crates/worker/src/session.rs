use crate::{
    Config, PROTOCOL, Result, VERSION, desired,
    enrollment::{self, Identity},
    now,
    pipe::{Child, Frame},
    status,
    store::Store,
};
use client::{http2::Member, msg, payload as p};
use datamodel::{block::AuthorKind, operations::Mutation};
use serde_json::{Value, json};
use std::{future::pending, time::Duration};

pub(crate) fn write(node: u64, change: Mutation) -> p::AuthoredWrite {
    p::AuthoredWrite {
        author_kind: AuthorKind::Node,
        author: node,
        session: None,
        author_time: now(),
        mutations: vec![change.into()],
        signature: None,
    }
}

pub(crate) async fn connect(
    cfg: &Config,
    identity: &Identity,
    store: &mut Store,
    child: &mut Option<Child>,
    logs: &worker_logs::Store,
) -> Result<()> {
    let queries = logs.clone();
    let connection = client::http2::connect(
        &cfg.cluster,
        "primary",
        enrollment::tls(cfg)?,
        move |request| {
            let logs = queries.clone();
            tokio::spawn(async move {
                if let Err(e) = logs.respond(request).await {
                    eprintln!("Worker query failed: {e}")
                }
            });
        },
    )
    .await;
    let (member, driver) = match connection {
        Ok(pair) => pair,
        Err(err) if client::http2::is_evicted(&err) => return evict(cfg, store, child).await,
        Err(err) => return Err(err.into()),
    };
    let run = session(cfg, identity, member.clone(), store, child, logs);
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
        result=renew,if !cfg.primary => result,
        ()=archive=>unreachable!(),
    }
}

async fn evict(cfg: &Config, store: &mut Store, child: &mut Option<Child>) -> Result<()> {
    let dir = cfg.data.join("member");
    application::local::persist(&dir.join("evicted"), b"evicted\n")?;
    let teardown = match child {
        Some(c) => c.evict().await,
        None => Ok(()),
    };
    store.evict()?;
    for name in ["ca.pem", "cert.pem", "key.pem", "node.id", "inputs.key"] {
        let path = dir.join(name);
        if path.try_exists()? {
            std::fs::remove_file(path)?;
        }
    }
    teardown
}

pub(crate) async fn next(child: &mut Option<Child>) -> Result<Option<Frame>> {
    match child {
        Some(c) => c.next().await,
        None => pending().await,
    }
}

async fn session(
    cfg: &Config,
    identity: &Identity,
    member: Member,
    store: &mut Store,
    child: &mut Option<Child>,
    logs: &worker_logs::Store,
) -> Result<()> {
    let client = &member.client;
    let mut control = client.connect(p::NodeHello {
        software_version: VERSION.into(),
        cluster_protocol_version: PROTOCOL,
    })?;
    let welcome = match control.next().await? {
        msg::Connect::Welcome(w) => w,
        msg::Connect::Refused(e) => return Err(client::Error::from(e).into()),
        _ => return Err("expected Welcome".into()),
    };
    if welcome.cluster_protocol_version != PROTOCOL {
        return Err("unsupported cluster protocol version".into());
    }
    store.resume(welcome.opening)?;
    let mut live = client.follow_node_state().await?;
    println!(
        "Following node {} at block {}",
        identity.id, live.projection.block_seq
    );
    let mut changed = true;
    let mut first = true;
    let release = enrollment::release()?;
    loop {
        if changed {
            changed = false;
            let projection = &live.projection;
            if let Some(c) = child.as_mut() {
                let state = desired::build(projection, &welcome.api, store, logs)?;
                store.snapshot(&state)?;
                store.activated = true;
                c.send("desired", state).await?;
                c.upgrade.want(
                    desired::self_node(projection, identity.id)?.node.software,
                    release.sha256,
                    c.reconciler_hash,
                );
                for path in projection.leaves.keys() {
                    if let [3, _, 4, id] = path.as_slice() {
                        status::flush(client, store, *id).await?;
                    }
                }
                status::flush(client, store, 0).await?;
                if first {
                    status::send_facts(client, store, projection, &release).await?;
                    first = false;
                }
            }
        }
        tokio::select! {
            biased;
            v=control.next()=>match v?{
                msg::Connect::Resets(items)=>{
                    if let Some(c)=child.as_ref(){
                        let resets=items.into_iter().map(|r|json!({"Repo":r.repo,"Time":r.requested_at})).collect();
                        c.send("resets",Value::Array(resets)).await?;
                    }
                }
                msg::Connect::Evicted(_)=>return evict(cfg,store,child).await,
                msg::Connect::Closed(_)=>return Err("primary closed the session".into()),
                _=>return Err("unexpected member control message".into()),
            },
            update=live.advance_entries()=>{
                changed=update?.ok_or("projection ended")? != 0;
            },
            frame=next(child)=>{
                let Some(frame)=frame? else {return Ok(())};
                if frame.id!=0 {
                    child.as_ref().unwrap().request(frame,Some(member.clone()),store.node);
                }else{
                    let action=status::ingest(store,frame,logs).await?;
                    status::send(client,store,action,&live.projection,&release).await?;
                }
            }
        }
    }
}
