//! The systemd service owns membership, the projection and the Go child.
mod desired;
mod enrollment;
mod pipe;
mod session;
mod status;
mod store;
mod upgrade;

use std::{
    env, fs,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::signal::unix::{SignalKind, signal};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const PROTOCOL: u32 = 21;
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

struct Config {
    data: PathBuf,
    cluster: String,
    primary: bool,
    invite: Option<String>,
    reconciler: PathBuf,
    enroll_only: bool,
    observe_only: bool,
}

impl Config {
    fn parse() -> Result<Self> {
        let sibling = env::current_exe()?.with_file_name("opendeploy-reconciler");
        let mut cfg = Self {
            data: env::var_os("OPENDEPLOY_DATA_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| "/var/lib/opendeploy".into()),
            cluster: env::var("OPENDEPLOY_PRIMARY_CLUSTER_ADDR").unwrap_or_default(),
            invite: env::var("OPENDEPLOY_NODE_INVITE").ok(),
            reconciler: env::var_os("OPENDEPLOY_RECONCILER")
                .map(PathBuf::from)
                .unwrap_or(sibling),
            primary: false,
            enroll_only: false,
            observe_only: false,
        };
        let mut args = env::args().skip(1);
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| format!("missing argument for {arg}"))
            };
            match arg.as_str() {
                "--primary-local" => cfg.primary = true,
                "--observe-only" => cfg.observe_only = true,
                "--enroll-only" => cfg.enroll_only = true,
                "--data-dir" => cfg.data = value()?.into(),
                "--cluster-addr" => cfg.cluster = value()?,
                "--invite" => cfg.invite = Some(value()?),
                "--reconciler" => cfg.reconciler = value()?.into(),
                "--version" => {
                    println!("opendeploy-worker {VERSION}");
                    std::process::exit(0)
                }
                _ => return Err(format!("unknown option {arg}").into()),
            }
        }
        if cfg.cluster.is_empty() {
            return Err("missing --cluster-addr or OPENDEPLOY_PRIMARY_CLUSTER_ADDR".into());
        }
        Ok(cfg)
    }
}

#[tokio::main(worker_threads = 2)]
async fn main() -> Result<()> {
    let cfg = Config::parse()?;
    fs::create_dir_all(cfg.data.join("member"))?;
    if cfg.data.join("member/evicted").exists() {
        return Err("this node was evicted, reinstall to create a new identity".into());
    }
    let mut terminate = signal(SignalKind::terminate())?;
    tokio::select! {
        _ = terminate.recv() => Ok(()),
        _ = tokio::signal::ctrl_c() => Ok(()),
        result = run(cfg) => result,
    }
}

async fn run(cfg: Config) -> Result<()> {
    let member = enrollment::acquire(&cfg).await?;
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
                    let f=frame?;
                    if f.id!=0{child.as_ref().unwrap().request(f,None,store.node)}
                    else {status::ingest(&mut store,f,&logs).await?;}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
