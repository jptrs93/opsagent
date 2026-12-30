//! Linux host installation. Only this command provisions systemd. The node
//! installs what its capabilities run on once it is told them.
use crate::{DATA, Feed, VERSION, initialize};
use anyhow::{Context, Result, ensure};
use application::local::persist;
use installer::{BASE, External, Source};
use std::{
    env, fs,
    net::IpAddr,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Command,
};

const UNIT: &str = "opendeploy-node.service";
const GO_UNIT: &str = "opendeploy.service";
const CONFIG: &str = "/etc/opendeploy";

#[derive(clap::Args)]
pub(super) struct Install {
    /// The time of this install, in milliseconds since the Unix epoch. The
    /// node keeps the install until the cluster states a release at a later
    /// time. Defaults to now.
    #[arg(long, global = true)]
    external_time: Option<i64>,
    #[command(subcommand)]
    node: Node,
}

#[derive(clap::Subcommand)]
enum Node {
    /// Install a bundled primary whose node, by default, runs containers.
    Primary {
        #[command(flatten)]
        options: Box<primary::Options>,
        /// The directory the migration of a Go primary made. Its files move
        /// into the data directory, which is the one of the Go primary.
        #[arg(long)]
        migrated: Option<PathBuf>,
    },
    /// Install a worker from a primary's release directory.
    Worker {
        #[arg(long, default_value = DATA)]
        data: PathBuf,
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
        underlay_address: Option<IpAddr>,
        #[arg(long)]
        web_ca: Option<PathBuf>,
        #[arg(long)]
        release_url: Option<String>,
        #[arg(long, default_value = VERSION)]
        version: String,
    },
}

#[derive(clap::Args)]
pub(super) struct Upgrade {
    #[arg(long, default_value = DATA)]
    data: PathBuf,
    #[arg(long)]
    version: String,
    #[arg(long, requires = "reconciler_sha256")]
    sha256: Option<String>,
    #[arg(long, requires = "sha256")]
    reconciler_sha256: Option<String>,
    /// The time of this install, in milliseconds since the Unix epoch.
    /// Defaults to now.
    #[arg(long)]
    external_time: Option<i64>,
}

// The node states the time of an install made on the machine, and keeps the
// install until the cluster states a release at a later time.
fn external(data: &Path, version: &str, time: Option<i64>) -> Result<()> {
    let time = match time {
        Some(time) => time,
        None => std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as i64,
    };
    External {
        version: version.into(),
        time,
    }
    .write(data)?;
    println!("Installed release {version} with the external time {time}");
    Ok(())
}

pub(super) async fn upgrade(cmd: Upgrade) -> Result<()> {
    let source = Feed::load(&cmd.data)?
        .source()
        .context("no release source")?;
    let hashes = if let Some(hash) = cmd.sha256 {
        let mut hashes = [[0; 32]; 2];
        hex::decode_to_slice(hash, &mut hashes[0])?;
        hex::decode_to_slice(cmd.reconciler_sha256.unwrap(), &mut hashes[1])?;
        Some(hashes)
    } else {
        None
    };
    source
        .prepare(Path::new(BASE), &cmd.version, hashes)
        .await?
        .activate()?;
    external(&cmd.data, &cmd.version, cmd.external_time)?;
    systemctl(&["restart", UNIT])
}

fn checked(cmd: &mut Command) -> Result<()> {
    let status = cmd.status()?;
    ensure!(
        status.success(),
        "{:?} exited with {status}",
        cmd.get_program()
    );
    Ok(())
}

fn systemctl(args: &[&str]) -> Result<()> {
    checked(Command::new("systemctl").args(args))
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    if from == to {
        return Ok(());
    }
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &dest)?;
        } else if entry.file_type()?.is_file() {
            fs::copy(entry.path(), dest)?;
        }
    }
    Ok(())
}

/// The exit status of a node that was evicted. systemd tests the condition
/// of the unit at a start it was asked for and not at a restart of its own,
/// so the unit names the status as one it does not restart after.
pub(crate) const EVICTED: i32 = 3;

fn service(data: &Path) -> Result<String> {
    let data = data.to_str().context("invalid data path")?;
    ensure!(
        data.starts_with('/')
            && data
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._/-".contains(&c)),
        "use an absolute data directory without spaces"
    );
    Ok(format!(
        "[Unit]
Description=OpenDeploy node
ConditionPathExists=!{data}/member/evicted
Wants=network-online.target
After=network-online.target

[Service]
EnvironmentFile=-{CONFIG}/node.env
ExecStart={BASE}/current/opendeploy-node run --data {data}
Restart=always
RestartPreventExitStatus={EVICTED}
RestartSec=2
KillMode=control-group
OOMScoreAdjust=-999
LimitNOFILE=1048576
Delegate=yes

[Install]
WantedBy=multi-user.target
"
    ))
}

/// Moves what the migration of a Go primary made into the data directory of
/// that primary. The machine keys makes the primary, so it moves last, and a
/// run that stopped part way is run again.
fn adopt(migrated: &Path, data: &Path) -> Result<()> {
    ensure!(
        !data.join("node.keys").try_exists()?,
        "the data directory holds a primary already"
    );
    let mut names = fs::read_dir(migrated)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<std::io::Result<Vec<_>>>()?;
    names.sort_by_key(|name| name == "node.keys");
    for name in names {
        fs::rename(migrated.join(&name), data.join(&name))
            .with_context(|| format!("moving {} into the data directory", name.display()))?;
    }
    fs::File::open(data)?.sync_all()?;
    fs::remove_dir(migrated)?;
    Ok(())
}

pub(super) async fn install(cmd: Install) -> Result<()> {
    let base = Path::new(BASE);
    let bundle = env::current_exe()?.parent().unwrap().to_owned();
    let Install {
        external_time,
        node: cmd,
    } = cmd;
    let data = match &cmd {
        Node::Primary { options, .. } => options.data.clone(),
        Node::Worker { data, .. } => data.clone(),
    };
    let unit = service(&data)?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&data)?;
    fs::create_dir_all(CONFIG)?;
    let mut adopted = None;
    let (prepared, feed, version) = match cmd {
        Node::Primary { options, migrated } => {
            let mut opts = *options;
            adopted = migrated;
            let releases = opts.releases.unwrap_or_else(|| bundle.join("releases"));
            let prepared = Source::Directory(releases.clone())
                .prepare(base, VERSION, None)
                .await?;
            copy_tree(&releases, &base.join("releases"))?;
            opts.releases = Some(base.join("releases"));
            opts.cluster.get_or_insert_with(|| "0.0.0.0:9443".into());
            (
                prepared,
                Feed::Host {
                    options: Box::new(opts),
                },
                VERSION.to_owned(),
            )
        }
        Node::Worker {
            data,
            cluster_addr,
            invite,
            principal,
            control,
            recovery_endpoint,
            trusted_genesis,
            trusted_checkpoint,
            verify_history,
            distributor_listen,
            underlay_address,
            web_ca,
            release_url,
            version,
        } => {
            let invite = invite.or_else(|| env::var("OPENDEPLOY_NODE_INVITE").ok());
            let verify_history = verify_history || principal.is_some();
            if principal.is_some() && invite.is_some() {
                anyhow::bail!("a standalone participant does not use an invitation");
            }
            // The worker of a Go node is the member already.
            if invite.is_none() && principal.is_none() {
                worker_migration::adopt_identity(&data).map_err(anyhow::Error::from_boxed)?;
            }
            ensure!(
                principal.is_some() || invite.is_some() || data.join("member/node.id").is_file(),
                "provide a node invite"
            );
            worker::initialize_identity(&data).map_err(anyhow::Error::from_boxed)?;
            worker::configure_trust(
                &data,
                invite.as_deref(),
                trusted_genesis.as_deref(),
                trusted_checkpoint.as_deref(),
                verify_history,
            )
            .map_err(anyhow::Error::from_boxed)?;
            if let Some(id) = principal {
                worker::configure_principal(&data, id).map_err(anyhow::Error::from_boxed)?;
            }
            if let Some(address) = distributor_listen {
                application::local::persist(
                    &data.join("distributor-listen"),
                    address.to_string().as_bytes(),
                )?;
            }
            if let Some(file) = control {
                let _lock = crate::supervisor::lock(&data)?;
                crate::import_control(&data, &file)?;
            }
            let url = match release_url {
                Some(url) => url,
                None => {
                    let link =
                        url::Url::parse(invite.as_deref().context("provide --release-url")?)?;
                    link.join("/releases")?.to_string()
                }
            };
            let web_ca = if let Some(path) = web_ca {
                let dest = Path::new(CONFIG).join("web-ca.pem");
                persist(&dest, &fs::read(path)?)?;
                Some(dest)
            } else {
                None
            };
            let feed = Feed::Subscribe {
                cluster: cluster_addr,
                release_url: url,
                recovery_endpoint,
                underlay_address,
                web_ca,
            };
            let prepared = feed.source().unwrap().prepare(base, &version, None).await?;
            if let Some(link) = invite {
                let member = data.join("member");
                persist(&member.join("invite"), link.as_bytes())?;
            }
            (prepared, feed, version)
        }
    };
    if Command::new("systemctl")
        .args(["is-active", "--quiet", UNIT])
        .status()?
        .success()
    {
        systemctl(&["stop", UNIT])?;
    }
    // The node takes over the containers, volumes and logs of a Go node.
    if Path::new("/etc/systemd/system").join(GO_UNIT).exists() {
        systemctl(&["disable", "--now", GO_UNIT])?;
    }
    // The archives of the container runtime, for a node that installs it
    // without reaching the network.
    let runtime = env::var_os("OPENDEPLOY_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| bundle.join("runtime"));
    if runtime.is_dir() {
        copy_tree(&runtime, &base.join("runtime"))?;
    }
    if let Some(migrated) = adopted {
        adopt(&migrated, &data)?;
    }
    match feed {
        Feed::Host { options } => initialize(*options)?,
        _ => feed.save(&data)?,
    }
    prepared.activate()?;
    external(&data, &version, external_time)?;
    fs::write(Path::new("/etc/systemd/system").join(UNIT), unit)?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", UNIT])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_unit_starts_any_node() -> Result<()> {
        let unit = service(Path::new("/srv/cluster"))?;
        assert_eq!(unit.matches("ExecStart=").count(), 1);
        assert!(unit.contains("current/opendeploy-node run --data /srv/cluster"));
        assert!(unit.contains("Restart=always"));
        assert!(unit.contains("ConditionPathExists=!/srv/cluster/member/evicted"));
        assert!(unit.contains("RestartPreventExitStatus=3\n"));
        assert!(service(Path::new("relative")).is_err());
        assert!(service(Path::new("/srv/data\nRestart=no")).is_err());
        Ok(())
    }
}
