//! The agent of a node owns membership, the projection and what the node
//! runs on its machine: its release, the host half of the Go reconciler and,
//! with the containers capability, the containers half.
mod custodian;
mod desired;
mod enrollment;
pub use enrollment::initialize_identity;
pub use worker_logs::system;
mod machine;
mod pipe;
mod proxy;
mod release;
mod session;
mod state;
mod status;
mod store;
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
    pub releases: Option<installer::Source>,
}

pub async fn run(mut cfg: Config) -> Result<()> {
    if cfg.primary.is_none() {
        if let Some(node) = worker_migration::adopt_identity(&cfg.data)? {
            log::info!(target: "opendeploy", "Adopted the identity of the Go worker of node {node}");
        }
        initialize_identity(&cfg.data)?;
    } else if cfg.data.join("member/evicted").exists() {
        return Err("this node was evicted, reinstall to create a new identity".into());
    }
    let member = enrollment::acquire(&cfg).await?;
    system::set_node(member.id)?;
    cfg.invite = None;
    let invite = cfg.data.join("member/invite");
    if invite.try_exists()? {
        fs::remove_file(invite)?;
    }
    if cfg.enroll_only {
        return Ok(());
    }
    let imported = worker_migration::import(&cfg.data, member.id)?;
    if imported != worker_migration::Imported::default() {
        log::info!(
            target: "opendeploy",
            "Imported {} instance statuses, {} log files and {} log markers of the Go worker",
            imported.statuses, imported.log_files, imported.log_markers
        );
    }
    let mut store = store::Store::open(&cfg, member.id)?;
    let mut machine = machine::Machine::start(&cfg, &member.identifier)?;
    let logs = worker_logs::Store::new(&cfg.data, member.id, store.db.clone())?;
    let sessions = async {
        let boot = tokio::time::Instant::now() + Duration::from_secs(15);
        loop {
            let result = session::connect(&cfg, &member, &mut store, &mut machine, &logs).await;
            match result {
                Ok(()) => return Ok(()),
                Err(error) => log::warn!(target: "opendeploy", "Node disconnected: {error}"),
            }
            machine.disconnected().await?;
            let reconnect = tokio::time::sleep(Duration::from_secs(2));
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
                                status::settle(&store, &machine)?;
                                continue;
                            }
                            // The next session states a proxy fetched meanwhile.
                            machine::Event::Containers(f) if f.kind == "proxy" => continue,
                            machine::Event::Containers(f) if f.id != 0 => {
                                machine.child.as_ref().unwrap().request(f, None, store.node, None);
                                continue;
                            }
                            machine::Event::Host(f) | machine::Event::Containers(f) => f,
                        };
                        status::ingest(&mut store, &mut machine, frame, &logs).await?;
                    }
                }
                if store.activated && machine.ready(&cfg, &store).await? {
                    let child = machine.child.as_ref().unwrap();
                    if let Some(snapshot) = store.stored(child.proxies.desired())? {
                        child.send("desired", snapshot).await?;
                    }
                }
            }
        }
    };
    tokio::select! {
        ()=logs.maintain()=>unreachable!(),
        result=sessions=>result,
    }
}

#[cfg(test)]
mod tests;
