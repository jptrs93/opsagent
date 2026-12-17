//! One process is the node for its entire lifetime. It hosts the feed of
//! the cluster or subscribes to it, and its agent follows what the feed
//! states of the node either way.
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
    Install(install::Install),
    /// Run the node as it was installed.
    Run {
        #[arg(long, default_value = DATA)]
        data: PathBuf,
        /// Check historical primary control signatures (required, warn or disabled).
        #[arg(long, value_parser = primary::parse_verification, default_value = "required")]
        control_verification: primary::ControlVerification,
        /// Connect the agent without reconciling the machine.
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

/// Where the node reads the state of the cluster from. What the node runs
/// beyond that follows from its own entity in that state.
#[derive(Serialize, Deserialize)]
#[serde(tag = "feed", rename_all = "snake_case")]
enum Feed {
    /// The node hosts the feed: the engine with the cluster and the public
    /// listener.
    Host { options: Box<primary::Options> },
    /// The node subscribes to the feed of the cluster.
    Subscribe {
        cluster: String,
        release_url: String,
        underlay_address: Option<IpAddr>,
        web_ca: Option<PathBuf>,
    },
}

impl Feed {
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
            Self::Host { options } => options.releases.clone().map(Source::Directory),
            Self::Subscribe {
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
    Feed::Host {
        options: Box::new(options),
    }
    .save(&data)
}

fn sibling() -> Result<PathBuf> {
    Ok(env::current_exe()?.with_file_name("opendeploy-reconciler"))
}

async fn run(
    data: PathBuf,
    observe_only: bool,
    control_verification: primary::ControlVerification,
) -> Result<()> {
    let feed = Feed::load(&data)?;
    let releases = feed.source();
    let reconciler = sibling()?;
    match feed {
        // The agent of the hosting node reads the feed over the cluster
        // listener of its own process.
        Feed::Host { mut options } => {
            options.data = data.clone();
            options.control_verification = control_verification;
            let underlay_address = Some(options.underlay_address);
            let web_ca = options.web_ca.clone();
            primary::run(*options, move |endpoint, signer| {
                agent(worker::Config {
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
                })
            })
            .await
        }
        Feed::Subscribe {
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
            agent(worker::Config {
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
            })
            .await
        }
    }
}

async fn agent(cfg: worker::Config) -> Result<()> {
    let mut term = signal(SignalKind::terminate())?;
    tokio::select! {
        _ = term.recv() => Ok(()),
        result = tokio::signal::ctrl_c() => Ok(result?),
        result = worker::run(cfg) => result.map_err(anyhow::Error::from_boxed),
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let action = Cli::parse().action;
    match &action {
        Action::Run { data, .. } | Action::Worker { data_dir: data, .. } => {
            worker::system::start(data)?
        }
        _ => {}
    }
    match action {
        Action::Install(cmd) => install::install(cmd).await,
        Action::Run {
            data,
            observe_only,
            control_verification,
        } => {
            let evicted = data.join("member/evicted");
            let result = run(data, observe_only, control_verification).await;
            if evicted.exists() {
                if let Err(error) = &result {
                    eprintln!("Error: {error:#}");
                }
                std::process::exit(install::EVICTED);
            }
            result
        }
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
            agent(worker::Config {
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
            })
            .await
        }
    }
}
