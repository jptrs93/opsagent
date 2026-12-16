//! The worker role owns membership, the projection and the Go child.
mod custodian;
mod desired;
mod enrollment;
pub use enrollment::initialize_identity;
mod pipe;
mod session;
mod status;
mod store;
mod subscription;
mod upgrade;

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
        initialize_identity(&cfg.data)?;
    } else if cfg.data.join("member/evicted").exists() {
        return Err("this node was evicted, reinstall to create a new identity".into());
    }
    let member = enrollment::acquire(&cfg).await?;
    cfg.invite = None;
    let invite = cfg.data.join("member/invite");
    if invite.try_exists()? {
        fs::remove_file(invite)?;
    }
    if cfg.enroll_only {
        return Ok(());
    }
    let mut store = store::Store::open(&cfg, member.id)?;
    let mut child = if cfg.observe_only {
        None
    } else {
        let reconciler = pipe::Child::start(&cfg, &member.identifier)?;
        reconciler.send("inputs", store.inputs()?).await?;
        Some(reconciler)
    };
    let logs = worker_logs::Store::open(&cfg.data, member.id)?;
    let boot = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let result = session::connect(&cfg, &member, &mut store, &mut child, &logs).await;
        match result {
            Ok(()) => return Ok(()),
            Err(error) => eprintln!("Worker disconnected: {error}"),
        }
        if let Some(child) = &mut child {
            child.disconnected().await?;
        }
        let reconnect = tokio::time::sleep(Duration::from_secs(2));
        tokio::pin!(reconnect);
        loop {
            tokio::select! {
                ()=&mut reconnect=>break,
                ()=tokio::time::sleep_until(boot), if !store.activated && child.is_some()=>{
                    store.activated=true;
                    if let Some(snapshot)=store.stored()? {
                        child.as_ref().unwrap().send("desired",snapshot).await?;
                    }
                }
                frame=session::next(&mut child)=>{
                    let Some(f)=frame? else { return Ok(()) };
                    if f.id!=0{child.as_ref().unwrap().request(f,None,store.node,None)}
                    else {status::ingest(&mut store,f,&logs).await?;}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
