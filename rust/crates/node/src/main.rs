//! One process is the node for its entire lifetime. It hosts the feed of
//! the cluster or subscribes to it, and its agent follows what the feed
//! states of the node either way.
mod config;
mod handover;
mod install;
mod restore;
mod root;
mod supervisor;

use anyhow::Result;
use clap::{Parser, Subcommand};
use config::Feed;
use supervisor::agent;

use std::{env, path::PathBuf};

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
    /// Verify and import a control sequence on a stopped member.
    ImportControl {
        #[arg(long,default_value=DATA)]
        data: PathBuf,
        #[arg(long)]
        file: PathBuf,
    },
    /// Run the node as it was installed.
    Run {
        #[arg(long, default_value = DATA)]
        data: PathBuf,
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
        /// Follow the cluster as a standalone control principal with a pinned genesis.
        #[arg(long, conflicts_with = "invite")]
        principal: Option<u32>,
        /// Bootstrap a standalone participant from a signed control export.
        #[arg(long, requires = "principal")]
        control: Option<PathBuf>,
        /// Public wss://host/tunnel for control recovery, overriding the saved endpoint.
        #[arg(long, value_parser = worker::parse_recovery_endpoint)]
        recovery_endpoint: Option<String>,
        /// Pin the cluster's genesis digest (64 hex digits) for enrolment.
        #[arg(long)]
        trusted_genesis: Option<String>,
        /// Pin a control checkpoint as SEQ:HEX, the sequence number of a
        /// decision and the 64 hex digits of its checkpoint digest. The
        /// node then verifies control from the checkpoint in place of
        /// genesis.
        #[arg(long)]
        trusted_checkpoint: Option<String>,
        /// Require entity replay even if the cluster permits a supplied projection.
        #[arg(long)]
        verify_history: bool,
        /// Save the local projection listener address for an appointed distributor.
        #[arg(long)]
        distributor_listen: Option<std::net::SocketAddr>,
        #[arg(long)]
        observe_only: bool,
        #[arg(long)]
        enroll_only: bool,
        #[arg(long)]
        reconciler: Option<PathBuf>,
    },
    /// Make and use the root keys of a cluster from a trusted device.
    #[command(subcommand)]
    Root(root::Action),
    /// Move leadership between two stopped nodes.
    Handover(handover::Command),
    /// Stage a release using the installed source and restart the node.
    Upgrade(install::Upgrade),
    /// Replay physical backups into a new data directory.
    Restore(restore::Restore),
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
        &mut options.root_bundle,
    ]
    .into_iter()
    .flatten()
    {
        *path = std::path::absolute(&*path)?;
    }
    primary::initialize(&options, || match &options.root_bundle {
        Some(path) => root::bundle(path),
        None => root::generate(),
    })?;
    let data = options.data.clone();
    Feed::Host {
        options: Box::new(options),
    }
    .save(&data)
}

fn sibling() -> Result<PathBuf> {
    Ok(env::current_exe()?.with_file_name("opendeploy-reconciler"))
}

fn import_control(data: &std::path::Path, file: &std::path::Path) -> Result<()> {
    let seq = worker::import_control(data, root::control_file(file)?)
        .map_err(anyhow::Error::from_boxed)?;
    println!("Verified control through {seq}");
    Ok(())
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
        Action::ImportControl { data, file } => {
            let _lock = supervisor::lock(&data)?;
            import_control(&data, &file)?;
            Ok(())
        }
        Action::Install(cmd) => install::install(cmd).await,
        Action::Run { data, observe_only } => {
            let evicted = data.join("member/evicted");
            let result = supervisor::run(data, observe_only).await;
            if evicted.exists() {
                if let Err(error) = &result {
                    eprintln!("Error: {error:#}");
                }
                std::process::exit(install::EVICTED);
            }
            result
        }
        Action::Handover(cmd) => handover::run(cmd),
        Action::Init(options) => initialize(options),
        Action::Root(cmd) => root::run(cmd).await,
        Action::Upgrade(cmd) => install::upgrade(cmd).await,
        Action::Restore(args) => restore::run(args),
        Action::Worker {
            data_dir,
            cluster_addr,
            invite,
            principal,
            control,
            recovery_endpoint,
            trusted_genesis,
            trusted_checkpoint,
            verify_history,
            distributor_listen,
            observe_only,
            enroll_only,
            reconciler,
        } => {
            let invite = invite.or_else(|| env::var("OPENDEPLOY_NODE_INVITE").ok());
            let verify_history = verify_history || principal.is_some();
            if principal.is_some() && invite.is_some() {
                anyhow::bail!("a standalone participant does not use an invitation");
            }
            let pinned = trusted_genesis.is_some() || trusted_checkpoint.is_some();
            if invite.is_some() || pinned || verify_history {
                worker::initialize_identity(&data_dir).map_err(anyhow::Error::from_boxed)?;
                worker::configure_trust(
                    &data_dir,
                    invite.as_deref(),
                    trusted_genesis.as_deref(),
                    trusted_checkpoint.as_deref(),
                    verify_history,
                )
                .map_err(anyhow::Error::from_boxed)?;
                if let Some(id) = principal {
                    worker::configure_principal(&data_dir, id)
                        .map_err(anyhow::Error::from_boxed)?;
                }
            }
            let _lock = supervisor::lock(&data_dir)?;
            if let Some(address) = distributor_listen {
                application::local::persist(
                    &data_dir.join("distributor-listen"),
                    address.to_string().as_bytes(),
                )?;
            }
            if let Some(file) = control {
                import_control(&data_dir, &file)?;
            }
            agent(worker::Config {
                data: data_dir,
                cluster: cluster_addr,
                primary: None,
                observe_only,
                enroll_only,
                invite,
                recovery_endpoint,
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

#[test]
fn the_arguments_of_every_command_are_consistent() {
    use clap::CommandFactory;
    Cli::command().debug_assert();
}

#[test]
fn worker_enrolment_accepts_a_genesis_pin_with_or_without_replay() {
    use clap::CommandFactory;
    let digest = "ab".repeat(32);
    let checkpoint = format!("7:{}", "cd".repeat(32));
    for prefix in [vec!["worker"], vec!["install", "worker"]] {
        let args = ["opendeploy-node"]
            .into_iter()
            .chain(prefix)
            .chain([
                "--cluster-addr",
                "host:9443",
                "--invite",
                "https://host/node-invite/#copy",
                "--trusted-genesis",
                digest.as_str(),
                "--trusted-checkpoint",
                checkpoint.as_str(),
                "--recovery-endpoint",
                "wss://public.example/tunnel",
            ])
            .collect::<Vec<_>>();
        let mut invalid = args.clone();
        *invalid.last_mut().unwrap() = "wss://public.example/tunnel#invite";
        assert!(Cli::command().try_get_matches_from(invalid).is_err());
        for replay in [false, true] {
            let matches = Cli::command()
                .try_get_matches_from(
                    args.iter()
                        .copied()
                        .chain(replay.then_some("--verify-history")),
                )
                .unwrap();
            let worker = matches
                .subcommand_matches("install")
                .unwrap_or(&matches)
                .subcommand_matches("worker")
                .unwrap();
            assert_eq!(worker.get_one::<String>("trusted_genesis"), Some(&digest));
            assert_eq!(
                worker.get_one::<String>("trusted_checkpoint"),
                Some(&checkpoint)
            );
            assert_eq!(worker.get_flag("verify_history"), replay);
            assert_eq!(
                worker.get_one::<String>("recovery_endpoint").unwrap(),
                "wss://public.example/tunnel"
            );
        }
    }
}
