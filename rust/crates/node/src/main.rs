//! One process owns the configured node roles for its entire lifetime.
mod install;
mod restore;

use anyhow::{Context, Result};
use application::local::persist;
use clap::{Parser, Subcommand};
use installer::Source;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    net::IpAddr,
    path::{Path, PathBuf},
};
use tokio::signal::unix::{SignalKind, signal};

const VERSION: &str = match option_env!("OPENDEPLOY_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};
const DATA: &str = "/var/lib/opendeploy";

#[derive(Parser)]
#[command(name = "opendeploy-node", version = VERSION)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Prepare a node and enable the systemd service.
    #[command(subcommand)]
    Install(install::Install),
    /// Run all roles saved during installation.
    Run {
        #[arg(long, default_value = DATA)]
        data: PathBuf,
        /// Connect the worker without starting the container reconciler.
        #[arg(long)]
        observe_only: bool,
    },
    /// Initialize primary state and configuration without installing systemd.
    Init(primary::Options),
    /// Run a standalone worker in the foreground without installing systemd.
    Worker {
        #[arg(long, default_value = DATA)]
        data_dir: PathBuf,
        #[arg(long)]
        cluster_addr: String,
        #[arg(long)]
        invite: Option<String>,
        #[arg(long)]
        observe_only: bool,
        #[arg(long)]
        enroll_only: bool,
        #[arg(long)]
        reconciler: Option<PathBuf>,
    },
    /// Stage a release using the installed source and restart the node.
    Upgrade(install::Upgrade),
    /// Replay physical backups into a new data directory.
    Restore(restore::Restore),
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
enum Roles {
    Primary {
        options: Box<primary::Options>,
    },
    Worker {
        cluster: String,
        release_url: String,
        underlay_address: Option<IpAddr>,
        web_ca: Option<PathBuf>,
    },
}

impl Roles {
    fn load(data: &Path) -> Result<Self> {
        Ok(serde_json::from_slice(
            &fs::read(data.join("run.json"))
                .context("missing run.json, install or initialize the node first")?,
        )?)
    }

    fn save(&self, data: &Path) -> Result<()> {
        persist(&data.join("run.json"), &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    fn source(&self) -> Option<Source> {
        match self {
            Self::Primary { options } => options.releases.clone().map(Source::Directory),
            Self::Worker {
                release_url,
                web_ca,
                ..
            } => Some(Source::Server {
                url: release_url.clone(),
                ca: web_ca.clone(),
            }),
        }
    }
}

fn initialize(mut options: primary::Options) -> Result<()> {
    // Systemd starts with a different working directory from the installer.
    for path in [
        &mut options.web,
        &mut options.releases,
        &mut options.cert,
        &mut options.key,
        &mut options.web_ca,
        &mut options.backup_directory,
    ]
    .into_iter()
    .flatten()
    {
        *path = std::path::absolute(&*path)?;
    }
    primary::initialize(&options)?;
    let data = options.data.clone();
    Roles::Primary {
        options: Box::new(options),
    }
    .save(&data)
}

fn sibling() -> Result<PathBuf> {
    Ok(env::current_exe()?.with_file_name("opendeploy-reconciler"))
}

async fn run(data: PathBuf, observe_only: bool) -> Result<()> {
    let roles = Roles::load(&data)?;
    let releases = roles.source();
    let reconciler = sibling()?;
    match roles {
        Roles::Primary { mut options } => {
            options.data = data.clone();
            let worker = options.local_worker;
            let underlay_address = Some(options.underlay_address);
            let web_ca = options.web_ca.clone();
            primary::run(*options, move |endpoint, signer| {
                supervise(worker.then(|| worker::Config {
                    data,
                    cluster: endpoint.to_string(),
                    primary: Some(std::sync::Arc::new(signer)),
                    invite: None,
                    reconciler,
                    enroll_only: false,
                    observe_only,
                    underlay_address,
                    web_ca,
                    releases,
                }))
            })
            .await
        }
        Roles::Worker {
            cluster,
            underlay_address,
            web_ca,
            ..
        } => {
            let path = data.join("member/invite");
            let invite = if path.try_exists()? {
                Some(fs::read_to_string(path)?)
            } else {
                None
            };
            supervise(Some(worker::Config {
                data,
                cluster,
                primary: None,
                invite,
                reconciler,
                enroll_only: false,
                observe_only,
                underlay_address,
                web_ca,
                releases,
            }))
            .await
        }
    }
}

async fn supervise(worker: Option<worker::Config>) -> Result<()> {
    let mut term = signal(SignalKind::terminate())?;
    let role = async {
        match worker {
            Some(cfg) => worker::run(cfg).await.map_err(anyhow::Error::from_boxed),
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = term.recv() => Ok(()),
        result = tokio::signal::ctrl_c() => Ok(result?),
        result = role => result,
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().action {
        Action::Install(cmd) => install::install(cmd).await,
        Action::Run { data, observe_only } => run(data, observe_only).await,
        Action::Init(options) => initialize(options),
        Action::Upgrade(cmd) => install::upgrade(cmd).await,
        Action::Restore(args) => restore::run(args),
        Action::Worker {
            data_dir,
            cluster_addr,
            invite,
            observe_only,
            enroll_only,
            reconciler,
        } => {
            supervise(Some(worker::Config {
                data: data_dir,
                cluster: cluster_addr,
                primary: None,
                observe_only,
                enroll_only,
                invite: invite.or_else(|| env::var("OPENDEPLOY_NODE_INVITE").ok()),
                reconciler: reconciler.unwrap_or(sibling()?),
                underlay_address: env::var("OPENDEPLOY_UNDERLAY_ADDRESS")
                    .ok()
                    .map(|s| s.parse())
                    .transpose()?,
                web_ca: env::var_os("OPENDEPLOY_WEB_CA").map(PathBuf::from),
                releases: None,
            }))
            .await
        }
    }
}
