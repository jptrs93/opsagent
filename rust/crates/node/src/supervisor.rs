//! A running agent can change subscriptions on reconnect. Starting or
//! retiring a writer is a separate, offline operation.
use crate::{Feed, sibling};
use anyhow::{Context, Result, bail, ensure};
use auth::node::MachineKeys;
use control::Leadership;
use runtime::replication::open_engine;
use std::{
    fs,
    path::{Path, PathBuf},
};
use tokio::signal::unix::{SignalKind, signal};

pub(super) fn lock(data: &Path) -> Result<fs::File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(data.join("node.lock"))?;
    file.try_lock()
        .context("stop the node before changing its local state")?;
    Ok(file)
}

pub(super) fn identity(data: &Path) -> Result<(u64, MachineKeys)> {
    let node = if data.join("principal.id").exists() {
        engine::hosting::principal_route(
            fs::read_to_string(data.join("principal.id"))?
                .trim()
                .parse()?,
        )
    } else {
        fs::read_to_string(data.join("member/node.id"))?
            .trim()
            .parse()?
    };
    let machine_keys =
        MachineKeys::read(&data.join(MachineKeys::FILE)).context("invalid machine keys")?;
    Ok((node, machine_keys))
}

/// The local history can still name this machine after retirement. A
/// subscriber additionally needs the admission saved by local promotion.
fn writer(data: &Path, feed: &Feed) -> Result<bool> {
    let installed = matches!(feed, Feed::Host { .. });
    let permit = data.join("member/promoted");
    // On a fresh installation primary::run performs the only recovery.
    // A node with a handover history may now need its upstream instead.
    if !data.join("member/upstream").try_exists()? && !permit.try_exists()? {
        return Ok(installed);
    }
    let log = blocklog::Log::open(data, 128 << 20)?;
    let reader = log.reader();
    let [id] = reader.tenants()[..] else {
        bail!("primary log is empty or contains multiple tenants");
    };
    let mut engine = open_engine(data, id)?;
    engine.recover_controlled(&reader, id)?;
    let state = &engine.control().context("missing control history")?.state;
    let epoch = control::leadership_epoch(state);
    let (node, machine_keys) = identity(data)?;
    let roles = control::responsibilities_by_key(state, &machine_keys.principal_key());
    if roles.leadership != Leadership::Leader || reader.fenced(&id, epoch.into())? {
        return Ok(false);
    }
    ensure!(
        engine.leader_route() == node,
        "local node is not the bound leader"
    );
    Ok(true)
}

pub(super) async fn run(data: PathBuf, observe_only: bool) -> Result<()> {
    let _lock = lock(&data)?;
    let feed = Feed::load(&data)?;
    let host = writer(&data, &feed)?;
    let releases = feed.source();
    let (options, cluster, recovery_endpoint, underlay_address, web_ca) = match feed {
        Feed::Host { options } => {
            let addr = Some(options.underlay_address);
            let ca = options.web_ca.clone();
            (Some(options), None, None, addr, ca)
        }
        Feed::Subscribe {
            cluster,
            recovery_endpoint,
            underlay_address,
            web_ca,
            ..
        } => (
            None,
            Some(cluster),
            recovery_endpoint,
            underlay_address,
            web_ca,
        ),
    };
    let mut cfg = worker::Config {
        data: data.clone(),
        cluster: String::new(),
        primary: None,
        invite: None,
        recovery_endpoint,
        reconciler: sibling()?,
        enroll_only: false,
        observe_only,
        underlay_address,
        web_ca,
        releases,
    };
    if host {
        let mut options = match options {
            Some(options) => *options,
            None => serde_json::from_slice(
                &fs::read(data.join("host.json")).context("missing promoted host settings")?,
            )?,
        };
        cfg.web_ca = options.web_ca.clone();
        cfg.underlay_address = Some(options.underlay_address);
        options.data = data;
        cfg.recovery_endpoint = None;
        return primary::run(options, move |endpoint, signer| {
            cfg.cluster = endpoint.to_string();
            cfg.primary = Some(std::sync::Arc::new(signer));
            agent(cfg)
        })
        .await;
    }
    let upstream = data.join("member/upstream");
    cfg.cluster = if upstream.try_exists()? {
        fs::read_to_string(upstream)?
    } else {
        cluster.context("no upstream configured for the former host")?
    };
    let invite = data.join("member/invite");
    if invite.try_exists()? {
        cfg.invite = Some(fs::read_to_string(invite)?);
    }
    agent(cfg).await
}

pub(super) async fn agent(cfg: worker::Config) -> Result<()> {
    let mut term = signal(SignalKind::terminate())?;
    tokio::select! {
        _ = term.recv() => Ok(()),
        result = tokio::signal::ctrl_c() => Ok(result?),
        result = worker::run(cfg) => result.map_err(anyhow::Error::from_boxed),
    }
}
