//! Linux host installation. Only this command provisions systemd and containerd.
use crate::{DATA, Roles, VERSION, initialize};
use anyhow::{Context, Result, ensure};
use application::local::persist;
use installer::{BASE, Source};
use std::{
    env, fs,
    net::IpAddr,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Command,
};

const UNIT: &str = "opendeploy-node.service";
const CONFIG: &str = "/etc/opendeploy";

#[derive(clap::Subcommand)]
pub(super) enum Install {
    /// Install a bundled primary and, by default, a local worker.
    Primary(primary::Options),
    /// Install a worker from a primary's release directory.
    Worker {
        #[arg(long, default_value = DATA)]
        data: PathBuf,
        #[arg(long)]
        cluster_addr: String,
        #[arg(long)]
        invite: Option<String>,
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
}

pub(super) async fn upgrade(cmd: Upgrade) -> Result<()> {
    let source = Roles::load(&cmd.data)?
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

fn service(data: &Path, worker: bool) -> Result<String> {
    let data = data.to_str().context("invalid data path")?;
    ensure!(
        data.starts_with('/')
            && data
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._/-".contains(&c)),
        "use an absolute data directory without spaces"
    );
    let runtime = if worker {
        " opendeploy-containerd.service"
    } else {
        ""
    };
    let condition = if worker {
        format!("ConditionPathExists=!{data}/member/evicted")
    } else {
        String::new()
    };
    Ok(format!(
        "[Unit]
Description=OpenDeploy node
{condition}
Wants=network-online.target{runtime}
After=network-online.target{runtime}

[Service]
EnvironmentFile=-{CONFIG}/node.env
ExecStart={BASE}/current/opendeploy-node run --data {data}
Restart=always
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

pub(super) async fn install(cmd: Install) -> Result<()> {
    let base = Path::new(BASE);
    let bundle = env::current_exe()?.parent().unwrap().to_owned();
    let (data, worker) = match &cmd {
        Install::Primary(opts) => (opts.data.clone(), opts.local_worker),
        Install::Worker { data, .. } => (data.clone(), true),
    };
    let unit = service(&data, worker)?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&data)?;
    fs::create_dir_all(CONFIG)?;
    let (prepared, roles) = match cmd {
        Install::Primary(mut opts) => {
            let web = opts.web.unwrap_or_else(|| bundle.join("web"));
            ensure!(
                web.join("index.html").is_file(),
                "missing frontend in {}",
                web.display()
            );
            let releases = opts.releases.unwrap_or_else(|| bundle.join("releases"));
            let prepared = Source::Directory(releases.clone())
                .prepare(base, VERSION, None)
                .await?;
            copy_tree(&web, &base.join("web"))?;
            copy_tree(&releases, &base.join("releases"))?;
            opts.web = Some(base.join("web"));
            opts.releases = Some(base.join("releases"));
            opts.cluster.get_or_insert_with(|| "0.0.0.0:9443".into());
            (
                prepared,
                Roles::Primary {
                    options: Box::new(opts),
                },
            )
        }
        Install::Worker {
            data,
            cluster_addr,
            invite,
            underlay_address,
            web_ca,
            release_url,
            version,
        } => {
            let invite = invite.or_else(|| env::var("OPENDEPLOY_NODE_INVITE").ok());
            ensure!(
                invite.is_some() || data.join("member/node.id").is_file(),
                "provide a node invite"
            );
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
            let roles = Roles::Worker {
                cluster: cluster_addr,
                release_url: url,
                underlay_address,
                web_ca,
            };
            let prepared = roles
                .source()
                .unwrap()
                .prepare(base, &version, None)
                .await?;
            if let Some(link) = invite {
                let member = data.join("member");
                fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(&member)?;
                persist(&member.join("invite"), link.as_bytes())?;
            }
            (prepared, roles)
        }
    };
    if Command::new("systemctl")
        .args(["is-active", "--quiet", UNIT])
        .status()?
        .success()
    {
        systemctl(&["stop", UNIT])?;
    }
    if worker {
        let mut provision = Command::new(prepared.reconciler());
        provision
            .arg("provision")
            .env_remove("OPENDEPLOY_NODE_INVITE")
            .env("OPENDEPLOY_DATA_DIR", &data);
        if matches!(&roles, Roles::Primary { .. }) && bundle.join("runtime").is_dir() {
            provision.env("OPENDEPLOY_RUNTIME_DIR", bundle.join("runtime"));
        }
        checked(&mut provision)?;
    }
    match roles {
        Roles::Primary { options } => initialize(*options)?,
        _ => roles.save(&data)?,
    }
    prepared.activate()?;
    fs::write(Path::new("/etc/systemd/system").join(UNIT), unit)?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", UNIT])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_unit_starts_the_configured_roles() -> Result<()> {
        for worker in [true, false] {
            let unit = service(Path::new("/srv/cluster"), worker)?;
            assert_eq!(unit.matches("ExecStart=").count(), 1);
            assert!(unit.contains("current/opendeploy-node run --data /srv/cluster"));
            assert!(unit.contains("Restart=always"));
            assert_eq!(unit.contains("opendeploy-containerd.service"), worker);
            assert_eq!(
                unit.contains("ConditionPathExists=!/srv/cluster/member/evicted"),
                worker
            );
        }
        assert!(service(Path::new("relative"), true).is_err());
        assert!(service(Path::new("/srv/data\nRestart=no"), true).is_err());
        Ok(())
    }
}
