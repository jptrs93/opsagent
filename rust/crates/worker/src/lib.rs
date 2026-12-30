//! The agent of a node owns membership, the projection and what the node
//! runs on its machine: its release, the host half of the Go reconciler and,
//! with the containers capability, the containers half.
mod connector;
pub use connector::advertise;
mod custodian;
mod desired;
mod distribution;
mod enrollment;
mod full;
pub use enrollment::{configure_principal, configure_trust, initialize_identity};
pub use worker_logs::system;
mod machine;
mod normal;
mod pipe;
mod proxy;
mod recovery;
pub use recovery::parse_recovery_endpoint;
mod release;
mod session;
pub mod standby;
mod state;
mod status;
mod store;
pub use store::import_control;
mod subscription;

use std::{
    fs,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const PROTOCOL: u32 = datamodel::CLUSTER_PROTOCOL_VERSION;
const VERSION: &str = match option_env!("OPENDEPLOY_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

fn running_version() -> datamodel::entities::core::SoftwareVersion {
    let version = normal::software_version(VERSION).expect("a release states its version");
    datamodel::entities::core::SoftwareVersion(version)
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

#[derive(Debug)]
pub struct Config {
    pub data: PathBuf,
    pub cluster: String,
    pub primary: Option<std::sync::Arc<auth::authority::NodeSigner>>,
    pub invite: Option<String>,
    pub reconciler: PathBuf,
    pub enroll_only: bool,
    pub observe_only: bool,
    pub underlay_address: Option<std::net::IpAddr>,
    pub web_ca: Option<PathBuf>,
    pub recovery_endpoint: Option<String>,
    pub releases: Option<installer::Source>,
}

/// What the store of a node takes of the messages that follow the welcome of
/// a session, after it drops what it cannot read. A test of another crate
/// calls this.
#[doc(hidden)]
pub fn receive(
    cfg: &Config,
    node: u64,
    mode: client::payload::SubscriptionMode,
    head: u64,
    messages: Vec<client::msg::ClusterSubscribe>,
) -> Result<()> {
    let mut store = store::Store::open(cfg, node)?;
    store.drop_unreadable()?;
    let mut subscription = subscription::Subscription::open(&store, mode, head)?;
    for message in messages {
        subscription.receive(&mut store, message)?;
    }
    Ok(())
}

pub async fn run(mut cfg: Config) -> Result<()> {
    if cfg.primary.is_none() {
        if !cfg.data.join("principal.id").try_exists()?
            && let Some(node) = worker_migration::adopt_identity(&cfg.data)?
        {
            log::info!(target: "opendeploy", "Adopted the identity of the Go worker of node {node}");
        }
        initialize_identity(&cfg.data)?;
    } else if cfg.data.join("member/evicted").exists() {
        return Err("this node was evicted, reinstall to create a new identity".into());
    }
    let member = enrollment::acquire(&cfg).await?;
    if engine::hosting::standalone(member.id) {
        cfg.observe_only = true;
    } else {
        system::set_node(member.id)?;
    }
    cfg.invite = None;
    let invite = cfg.data.join("member/invite");
    if invite.try_exists()? {
        fs::remove_file(invite)?;
    }
    if cfg.enroll_only {
        return Ok(());
    }
    let worker = !engine::hosting::standalone(member.id);
    if worker
        && let imported = worker_migration::import(&cfg.data, member.id)?
        && imported != worker_migration::Imported::default()
    {
        log::info!(
            target: "opendeploy",
            "Imported {} instance statuses, {} log files and {} log markers of the Go worker",
            imported.statuses, imported.log_files, imported.log_markers
        );
    }
    let mut store = store::Store::open(&cfg, member.id)?;
    if store.drop_unreadable()? {
        log::warn!(
            target: "opendeploy",
            "Dropped what the node stored of the state of the primary, which this release cannot read. The node loads it again from the primary."
        );
    }
    let mut machine = machine::Machine::start(&cfg, &store.machine_keys)?;
    let logs = worker
        .then(|| worker_logs::Store::new(&cfg.data, member.id, store.db.clone()))
        .transpose()?;
    let mut recovery = recovery::Recovery::new();
    let sessions = async {
        let boot = tokio::time::Instant::now() + Duration::from_secs(15);
        loop {
            let result = session::connect(
                &cfg,
                &member,
                &mut store,
                &mut machine,
                logs.as_ref(),
                &mut recovery,
            )
            .await;
            match result {
                Ok(()) => return Ok(()),
                Err(error) if error.is::<session::VerificationRequired>() => {
                    log::warn!(target: "opendeploy", "Waiting for sufficient verification: {error}");
                }
                Err(error) => log::warn!(target: "opendeploy", "Node disconnected: {error}"),
            }
            machine.disconnected().await?;
            let reconnect = tokio::time::sleep(Duration::from_secs(2));
            let Some(logs) = &logs else {
                reconnect.await;
                continue;
            };
            tokio::pin!(reconnect);
            loop {
                tokio::select! {
                    () = &mut reconnect => break,
                    // A node the feed has not reached acts on what it stored.
                    () = tokio::time::sleep_until(boot), if !store.activated => {
                        store.activated = true;
                        if let Some(leaves) = store.stored_self()? {
                            machine.tell(state::SelfState::resolve(&leaves, true)?).await?;
                        }
                    }
                    event = machine.next() => {
                        let frame = match event? {
                            machine::Event::Restart => return Ok(()),
                            machine::Event::Release => {
                                status::settle(&mut store, &machine)?;
                                continue;
                            }
                            // The next session states a proxy fetched meanwhile.
                            machine::Event::Containers(f) if f.kind == "proxy" => continue,
                            machine::Event::Containers(f) if f.id != 0 => {
                                machine.child.as_ref().unwrap().request(f, None);
                                continue;
                            }
                            machine::Event::Host(f) | machine::Event::Containers(f) => f,
                        };
                        status::ingest(&mut store, &mut machine, frame, logs).await?;
                    }
                }
                if store.activated && store.may_resume() && machine.ready(&cfg, &store).await? {
                    let child = machine.child.as_ref().unwrap();
                    if let Some(snapshot) = store.stored(child.proxies.desired())? {
                        child.send("desired", snapshot).await?;
                    }
                }
            }
        }
    };
    let Some(logs) = &logs else {
        return sessions.await;
    };
    tokio::select! {
        ()=logs.maintain()=>unreachable!(),
        result=sessions=>result,
    }
}

#[cfg(test)]
mod tests;
